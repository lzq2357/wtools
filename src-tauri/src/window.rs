//! 窗口管理：搜索框常驻预热（只隐藏不销毁），设置等工具窗口按需创建、关闭即销毁
//!
//! 窗口的尺寸只在这里定义一处。以前搜索框的宽度在 `tauri.conf.json`、本文件、
//! 前端 `win.ts` 各写了一份，高度又在前端和这里各写一份，靠注释提醒「需保持一致」；
//! 现在前端启动时用 [`commands::launcher_metrics`] 来取，改一个地方就够了。

use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

pub const LAUNCHER: &str = "launcher";
pub const SEARCH_VIEW: &str = "search";

/// 一个工具窗口的全部规格。
///
/// 以前这些参数散在各模块的 `open()` 调用里（`open_tool(app, "json", "json.html", …)`），
/// 加一个窗口要在模块、`vite.config.ts`、权限文件之间来回对齐；集中成常量之后，
/// 「有哪些工具窗口」在 [`TOOL_WINDOWS`] 一眼看全。
pub struct ToolWindow {
    pub label: &'static str,
    pub url: &'static str,
    pub title: &'static str,
    /// 首次打开时的大小（逻辑像素），之后以用户调过的为准
    pub size: (f64, f64),
    pub min_size: (f64, f64),
    /// 能不能同时开好几扇。只给「手上同时有几份内容要看」的编辑类窗口开：
    /// 设置、服务控制台这类多开只会两扇窗各改各的
    pub multi: bool,
}

pub const SETTINGS: ToolWindow = ToolWindow {
    label: "settings",
    url: "settings.html",
    title: "wtools 设置",
    size: (800.0, 580.0),
    min_size: (640.0, 420.0),
    multi: false,
};

pub const JSON: ToolWindow = ToolWindow {
    label: "json",
    url: "json.html",
    title: "JSON 工具",
    size: (1100.0, 720.0),
    min_size: (720.0, 480.0),
    multi: true,
};

pub const DIFF: ToolWindow = ToolWindow {
    label: "diff",
    url: "diff.html",
    title: "文本对比",
    size: (1100.0, 720.0),
    min_size: (720.0, 480.0),
    multi: true,
};

pub const TOOLBOX: ToolWindow = ToolWindow {
    label: "toolbox",
    url: "toolbox.html",
    title: "开发工具箱",
    size: (760.0, 560.0),
    min_size: (560.0, 420.0),
    multi: true,
};

pub const QR: ToolWindow = ToolWindow {
    label: "qr",
    url: "qr.html",
    title: "二维码",
    size: (520.0, 620.0),
    min_size: (420.0, 480.0),
    // 手上同时有两个码要对着看（测试环境一个、线上一个）是常事
    multi: true,
};

pub const SERVICES: ToolWindow = ToolWindow {
    label: "services",
    url: "services.html",
    title: "服务控制台",
    size: (560.0, 480.0),
    min_size: (420.0, 320.0),
    multi: false,
};

pub const UNSIGN: ToolWindow = ToolWindow {
    label: "unsign",
    url: "unsign.html",
    title: "绕过应用签名",
    size: (560.0, 560.0),
    min_size: (420.0, 360.0),
    multi: false,
};

/// 所有会记住大小和位置的窗口
pub const TOOL_WINDOWS: [&ToolWindow; 7] = [&SETTINGS, &JSON, &DIFF, &TOOLBOX, &QR, &SERVICES, &UNSIGN];

/// 搜索视图的逻辑宽度
pub const SEARCH_WIDTH: f64 = 760.0;
/// 剪贴板 / 收藏视图的逻辑宽度。双栏时代要 1080，现在是单栏，
/// 比搜索框宽一点能多放下几个字就够了——面板占半个屏幕反而碍事
pub const CLIPBOARD_WIDTH: f64 = 880.0;
/// 剪贴板视图想要的逻辑高度；屏幕装不下时按屏幕来，见 [`launcher_max_height`]
pub const LAUNCHER_MAX_HEIGHT: f64 = 560.0;
/// 与屏幕边缘保持的最小距离
const SCREEN_MARGIN: f64 = 24.0;

/// 搜索框顶端落在屏幕高度的几分之几处。
///
/// 原来是 1/4，看着却像居中：窗口是向下长的，列表一展开就占到下半屏，
/// 整体重心正好落在屏幕正中。视觉上「偏上」才站得住，和 Spotlight 的位置接近。
/// 2560×1600 那块屏上，1/4 是顶端 200pt，1/6 是 133pt
const TOP_RATIO: f64 = 1.0 / 6.0;

/// 呼出搜索框的那一刻，前台是哪个应用（bundle id）。
///
/// 「人现在在访达里」这类判断要的是**呼出之前**的前台应用。搜索框是非激活面板、
/// 理论上不会抢走这个身份，但与其依赖这一点，不如在显示之前就把它记下来——
/// 这样不管面板怎么实现，拿到的都是用户真正待着的那个应用。
static FRONT_AT_SHOW: Mutex<Option<String>> = Mutex::new(None);

/// 呼出时前台应用的 bundle id
pub fn front_app_at_show() -> Option<String> {
    FRONT_AT_SHOW.lock().unwrap().clone()
}

/// 每次隐藏 / 呼出都加一；隐藏时起的「保留现场」计时器靠它判断自己过没过期
static HIDE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 搜索框在这块屏幕上能用到的最大高度。
///
/// 屏幕不够高时按屏幕来：以前前端写死 780，矮屏（逻辑高度不足 828）上底部那条
/// 状态栏会被顶出屏幕，窗口又不可调整大小，用户没法把它弄回来。
pub fn launcher_max_height(app: &AppHandle, win: Option<&WebviewWindow>) -> f64 {
    let monitor = match win {
        Some(w) => cursor_monitor(app, w),
        None => app
            .cursor_position()
            .ok()
            .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
            .or_else(|| app.primary_monitor().ok().flatten()),
    };
    let Some(m) = monitor else { return LAUNCHER_MAX_HEIGHT };
    let usable = m.size().height as f64 / m.scale_factor() - SCREEN_MARGIN * 2.0;
    LAUNCHER_MAX_HEIGHT.min(usable.max(320.0))
}

fn launcher(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LAUNCHER)
}

/// 启动时调用：调整 macOS 窗口行为
pub fn setup_launcher(app: &AppHandle) {
    let Some(win) = launcher(app) else {
        crate::log!("[window] 未找到 launcher 窗口");
        return;
    };
    #[cfg(target_os = "macos")]
    {
        // 非激活面板，浮在普通窗口和全屏应用之上（与窗口切换器同一层级）
        crate::panel::adopt(&win);
        if let Some(ns) = crate::mac::ns_window(&win) {
            ns.setLevel(101); // NSPopUpMenuWindowLevel
        }
        watch_space_change(app);
        watch_resign_key(app, &win);
    }
    let _ = win;
}

/// 面板一失去键盘焦点就立刻收起。
///
/// Tauri 的 `Focused(false)` 事件要绕一圈事件循环才到，切应用时慢半拍——
/// 于是搜索框会在新应用上面「闪一下」再消失。直接听 AppKit 的通知就没有这个延迟。
#[cfg(target_os = "macos")]
fn watch_resign_key(app: &AppHandle, win: &WebviewWindow) {
    use objc2_app_kit::NSWindowDidResignKeyNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use std::ptr::NonNull;

    let Some(ns) = crate::mac::ns_window(win) else { return };
    let handle = app.clone();
    let block = block2::RcBlock::new(move |_: NonNull<NSNotification>| hide_launcher(&handle));
    let token = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSWindowDidResignKeyNotification),
            Some(ns),
            None,
            &block,
        )
    };
    // 与应用同生命周期
    std::mem::forget(token);
}

/// 切换桌面 / 进出全屏时立刻收起搜索框。
///
/// 平时切桌面它会因为失焦自己收起；这里是兜底——刚呼出的那一小会儿它还
/// 「每个桌面都在」（见 `panel::summon`），不收的话会跟到新桌面上闪一下。
#[cfg(target_os = "macos")]
fn watch_space_change(app: &AppHandle) {
    use objc2_app_kit::{NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification};
    use objc2_foundation::NSNotification;
    use std::ptr::NonNull;

    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let block = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
            hide_launcher(&handle);
        });
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceActiveSpaceDidChangeNotification),
                None,
                None,
                &block,
            )
        };
        // 与应用同生命周期
        std::mem::forget(token);
    });
}

/// 快捷键触发。`view` 是搜索，或者收藏 / 剪贴板——后两个有自己的面板（见 clip_panel），
/// 不占搜索框这一块，所以开着它们也不耽误呼出搜索框
pub fn toggle_launcher(app: &AppHandle, view: &str) {
    if let Some(label) = crate::clip_panel::label_of(view) {
        crate::clip_panel::toggle(app, label);
        return;
    }
    match launcher(app) {
        Some(w) if w.is_visible().unwrap_or(false) => hide_launcher(app),
        Some(_) => show_launcher(app, view),
        None => {}
    }
}

pub fn show_launcher(app: &AppHandle, view: &str) {
    // 要的是收藏 / 剪贴板：开它们自己的面板。多半是在搜索框里选的，搜索框这就可以收了
    if let Some(label) = crate::clip_panel::label_of(view) {
        hide_launcher(app);
        crate::clip_panel::show(app, label);
        return;
    }
    let Some(win) = launcher(app) else { return };
    // 在把面板亮出来之前记下现在是谁在前台（见 FRONT_AT_SHOW）
    *FRONT_AT_SHOW.lock().unwrap() = crate::modules::clipboard::pasteboard::frontmost_app().1;
    // 取消还没到点的「清空现场」——这次呼出就是在保留时间之内
    HIDE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if !win.is_visible().unwrap_or(false) {
        place_panel(app, &win, SEARCH_WIDTH, 0.0);
    }
    let _ = win.emit_to(LAUNCHER, "launcher:show", ());
    let w = win.clone();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let _ = w.show();
        #[cfg(target_os = "macos")]
        crate::panel::summon(&handle, &w, crate::panel::Stay::Here);
        // 非 macOS 上仍然走常规的聚焦
        #[cfg(not(target_os = "macos"))]
        let _ = w.set_focus();
        let _ = &handle;
    });
}

/// 收起搜索框。已经收着就什么都不做（失焦、切桌面、Esc 都会喊到这里，常常是重复的）。
///
/// 搜索框是非激活面板，呼出时从没抢走过「当前应用」的身份，所以**不需要**再把焦点还回去：
/// 焦点本来就还在你刚才用的那个应用上，order out 之后它的窗口自然重新成为 key。
///
/// 这里尤其不能 `app.hide()`：隐藏整个应用会让下次呼出必须先 unhide，
/// 而 unhide 会恢复所有窗口并激活应用，又把你从全屏应用拽回桌面。
pub fn hide_launcher(app: &AppHandle) {
    let Some(win) = launcher(app) else { return };
    if !win.is_visible().unwrap_or(false) {
        return;
    }
    let _ = win.hide();
    schedule_reset(app);
}

/// 隐藏之后保留现场一小会儿：这段时间内再呼出，还是上次那个视图、那段查询、那批结果；
/// 超时才通知前端清空。
///
/// 计时放在 Rust 这边而不是前端：窗口隐藏时 WKWebView 会压制后台计时器，
/// 前端的 setTimeout 可能拖到下次显示才触发——那就正好在你眼前闪一下旧内容。
fn schedule_reset(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    let seconds = app.state::<crate::config::ConfigStore>().get().launcher_resume_seconds;
    let generation = HIDE_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    if seconds == 0 {
        emit_reset(app);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(seconds as u64));
        // 这期间又呼出过（或者又隐藏了一次）就不归这次管了
        if HIDE_SEQ.load(Ordering::SeqCst) == generation {
            emit_reset(&app);
        }
    });
}

fn emit_reset(app: &AppHandle) {
    if let Some(win) = launcher(app) {
        let _ = win.emit_to(LAUNCHER, "launcher:reset", ());
    }
}

/// 把一块面板摆到鼠标所在屏幕的水平居中、偏上处（见 [`TOP_RATIO`]）；
/// 屏幕较矮时再上移，保证最大高度也能完整显示。搜索框和收藏 / 剪贴板面板都用它。
/// `nudge`（逻辑像素）往右下错开一点，用于第二块面板不正好盖住第一块
pub(crate) fn place_panel(app: &AppHandle, win: &WebviewWindow, width: f64, nudge: f64) {
    let Some(m) = cursor_monitor(app, win) else { return };
    let scale = m.scale_factor();
    let (mp, ms) = (m.position(), m.size());
    let w = (width * scale) as i32;
    let max_height = (launcher_max_height(app, Some(win)) * scale) as i32;
    let margin = (SCREEN_MARGIN * scale) as i32;
    let shift = (nudge * scale) as i32;
    let x = mp.x + ((ms.width as i32 - w) / 2).max(0) + shift;
    let y = mp.y + top_offset(ms.height as i32, max_height, margin) + shift;
    let _ = win.set_position(PhysicalPosition::new(x, y));
}

/// 窗口顶端离屏幕顶多远（物理像素）。
///
/// 按 [`TOP_RATIO`] 取，但要保证**展开到最大高度**时底部还在屏幕里——
/// 窗口是向下长的，而搜索框不让调整大小，长出屏幕就再也够不着了。
/// max_height 已经按这块屏幕夹过，所以 `h - max_height - margin` 不会小于 margin，
/// 两道夹取不会互相打架（以前高度写死 780，矮屏上 min 给出负数被 max 顶回 margin）
fn top_offset(screen_h: i32, max_height: i32, margin: i32) -> i32 {
    ((screen_h as f64 * TOP_RATIO) as i32).min(screen_h - max_height - margin).max(margin)
}

fn cursor_monitor(app: &AppHandle, win: &WebviewWindow) -> Option<tauri::Monitor> {
    app.cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| win.current_monitor().ok().flatten())
}

pub fn open_settings(app: &AppHandle) -> Result<(), String> {
    open_tool(app, &SETTINGS)
}

/// 这次打开要不要另开一扇（⌘回车）。只在执行命令的那一小段时间里为真。
///
/// 用一个开关而不是给每个模块的 `open()` 都加参数：从命令到开窗隔着模块 trait，
/// 十几个 `execute` 里只有三个关心这件事
static FRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 在「另开一扇」的意图下跑一段代码
pub fn with_fresh<T>(fresh: bool, run: impl FnOnce() -> T) -> T {
    use std::sync::atomic::Ordering;
    FRESH.store(fresh, Ordering::SeqCst);
    let out = run();
    FRESH.store(false, Ordering::SeqCst);
    out
}

/// 窗口标签 → 它属于哪个工具。第一扇就叫 `json`，另开的叫 `json-2`、`json-3`……
pub fn base_label(label: &str) -> &str {
    match label.rsplit_once('-') {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => label,
    }
}

/// 另开一扇该叫什么：从 2 起第一个没被占用的序号（关掉的序号会被重新用上）
fn fresh_label(spec: &ToolWindow, taken: impl Fn(&str) -> bool) -> String {
    if !taken(spec.label) {
        return spec.label.to_string();
    }
    (2..).map(|n| format!("{}-{n}", spec.label)).find(|l| !taken(l)).unwrap()
}

/// 窗口标题。另开的带上序号（「JSON 工具 2」）——几扇同名的话，
/// 在调度中心和「窗口」菜单里分不清哪扇是哪扇
fn title_of(spec: &ToolWindow, label: &str) -> String {
    match label.strip_prefix(spec.label).and_then(|rest| rest.strip_prefix('-')) {
        Some(n) => format!("{} {n}", spec.title),
        None => spec.title.to_string(),
    }
}

/// 搜索框里哪些命令会打开「能多开」的窗口。前端据此在行尾提示「⌘↩ 新开」。
///
/// 手写清单而不是从模块推：一条命令最后开不开窗、开哪扇，要跑了才知道
/// （编解码的结果条目是复制，静态条目才是开工具箱）。漏写的后果只是少一句提示，
/// ⌘回车照样生效；下面有测试保证清单里的静态命令都真实存在
pub const MULTI_COMMANDS: [&str; 11] = [
    "json:format",
    "diff:open",
    "qr:make-clipboard",
    "codec:base64",
    "codec:url",
    "codec:unicode",
    "codec:uuid",
    "codec:now",
    "rsa:open",
    // 剪贴板建议里的两条（动态条目，不在命令表里）
    "clip:json-format",
    "clip:diff",
];

/// 这次该落到哪扇窗上：要另开就给个新标签；否则用已经开着的那扇
/// （优先第一扇，它关了就用序号最小的），都没有就是第一扇
fn target_label(app: &AppHandle, spec: &ToolWindow) -> String {
    let open = |l: &str| app.get_webview_window(l).is_some();
    if spec.multi && FRESH.load(std::sync::atomic::Ordering::SeqCst) {
        return fresh_label(spec, open);
    }
    if open(spec.label) {
        return spec.label.to_string();
    }
    let mut others: Vec<String> =
        app.webview_windows().into_keys().filter(|l| l != spec.label && base_label(l) == spec.label).collect();
    others.sort_by_key(|l| l.rsplit_once('-').and_then(|(_, n)| n.parse::<u32>().ok()).unwrap_or(0));
    others.into_iter().next().unwrap_or_else(|| spec.label.to_string())
}

/// 打开工具窗口：已存在则唤到前台，否则新建（关闭即销毁，不常驻内存）。
/// 大小和位置用上次关窗时记下的，没记过才用默认值
pub fn open_tool(app: &AppHandle, spec: &ToolWindow) -> Result<(), String> {
    let label = target_label(app, spec);
    open_labeled(app, spec, &label)
}

fn open_labeled(app: &AppHandle, spec: &ToolWindow, label: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.unminimize();
        let _ = w.show();
        return w.set_focus().map_err(|e| e.to_string());
    }
    let saved = app
        .state::<crate::config::ConfigStore>()
        .get()
        .windows
        .get(spec.label)
        .copied();
    let size = saved
        .map(|b| (b.width.max(spec.min_size.0), b.height.max(spec.min_size.1)))
        .unwrap_or(spec.size);
    // 另开的那几扇往右下错开一点，不然正好盖在前一扇上，看着像没开出来
    let nth = app.webview_windows().keys().filter(|l| base_label(l) == spec.label).count() as f64;
    let shift = if label == spec.label { 0.0 } else { 28.0 * nth };
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(spec.url.into()))
        .title(title_of(spec, label))
        .inner_size(size.0, size.1)
        .min_inner_size(spec.min_size.0, spec.min_size.1);
    // 记下的位置只在「还是那块屏、整扇窗放得下」时才用，否则居中
    let at = saved
        .and_then(|b| usable_position(&b, size, &screens(app)))
        .map(|(x, y)| (x + shift, y + shift));
    builder = match at {
        Some((x, y)) => builder.position(x, y),
        None => builder.center(),
    };
    let w = builder.build().map_err(|e| e.to_string())?;
    allow_native_fullscreen(&w);
    w.set_focus().map_err(|e| e.to_string())
}

/// 让标题栏的绿色按钮变回「全屏」。
///
/// 菜单栏应用（不进 Dock）的窗口，系统默认不给全屏资格，绿色按钮退化成「+」缩放。
/// 资格是按窗口算的：明确声明这扇窗是「可以当全屏主窗口的」，按钮就回来了
fn allow_native_fullscreen(win: &WebviewWindow) {
    #[cfg(target_os = "macos")]
    if let Some(ns) = crate::mac::ns_window(win) {
        use objc2_app_kit::NSWindowCollectionBehavior;
        ns.setCollectionBehavior(ns.collectionBehavior() | NSWindowCollectionBehavior::FullScreenPrimary);
    }
    let _ = win;
}

/// 一块屏幕的逻辑矩形：左、上、宽、高
type Screen = (f64, f64, f64, f64);

fn screens(app: &AppHandle) -> Vec<Screen> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let scale = m.scale_factor();
            let (p, s) = (m.position(), m.size());
            (p.x as f64 / scale, p.y as f64 / scale, s.width as f64 / scale, s.height as f64 / scale)
        })
        .collect()
}

/// 记下的位置这次还能不能用。能用就返回它，否则 None（调用方居中）。
///
/// 两个条件都满足才用：
/// 1. 位置所在的那块屏，尺寸和记下时一样——在 1920 宽的外接屏上居中的窗口，
///    回到 1440 宽的内建屏上坐标照搬就是偏在右边，这正是「JSON 工具打开偏右」的来历；
/// 2. 按现在的大小，整扇窗都在那块屏里面，不会有一截伸到屏幕外
fn usable_position(saved: &crate::config::WindowBox, size: (f64, f64), screens: &[Screen]) -> Option<(f64, f64)> {
    let (x, y) = (saved.x?, saved.y?);
    let (sw, sh) = saved.screen?;
    let &(left, top, w, h) = screens.iter().find(|&&(l, t, w, h)| x >= l && x < l + w && y >= t && y < t + h)?;
    let same_screen = (w - sw).abs() < 1.0 && (h - sh).abs() < 1.0;
    let fits = x + size.0 <= left + w && y + size.1 <= top + h;
    (same_screen && fits).then_some((x, y))
}

/// 关窗前把大小和位置记下来。
///
/// 工具窗口是关掉就销毁的（省常驻内存），不记的话用户每次调好的尺寸都白调——
/// JSON 工具每次都回到 1100×720 居中。
pub fn remember_box(win: &tauri::Window) {
    // 只有第一扇管记忆。另开的几扇是错开摆的，它们要是也往同一份里记，
    // 每开关一次，下次打开的位置就往右下挪一格
    let label = win.label();
    if !TOOL_WINDOWS.iter().any(|w| w.label == label) {
        return;
    }
    // 全屏着关的不记：「铺满整块屏幕」不是用户给这扇窗定的尺寸，
    // 记下来的话下次打开就是一扇占满屏的普通窗口
    if win.is_fullscreen().unwrap_or(false) {
        return;
    }
    let Ok(scale) = win.scale_factor() else { return };
    let Ok(size) = win.inner_size() else { return };
    let size = size.to_logical::<f64>(scale);
    let pos = win.outer_position().ok().map(|p| p.to_logical::<f64>(scale));
    let screen = win.current_monitor().ok().flatten().map(|m| {
        let s = m.size().to_logical::<f64>(m.scale_factor());
        (s.width, s.height)
    });
    let geom = crate::config::WindowBox {
        width: size.width,
        height: size.height,
        x: pos.map(|p| p.x),
        y: pos.map(|p| p.y),
        screen,
    };
    let label = label.to_string();
    let _ = app_store(win).update(|c| {
        c.windows.insert(label, geom);
    });
}

fn app_store(win: &tauri::Window) -> tauri::State<'_, crate::config::ConfigStore> {
    win.app_handle().state::<crate::config::ConfigStore>()
}

// ---------------------------------------------------------------- 开窗带参数
//
// 工具窗口是现建的，从「建好窗口」到「前端挂上事件监听」之间有一段空档，
// 这期间发出去的事件没人收得到。所以参数先存在这里，由前端加载完主动来取。
//
// 以前 JSON、工具箱、二维码、截图各自抄了一份这套机制（一个 `static PENDING`、
// 一个 `xxx_take_pending` 命令、一个 `xxx:open` 事件、前端一个 `take()`），
// 四份代码做同一件事。现在只有这一份。

static PENDING: Mutex<Option<BTreeMap<String, serde_json::Value>>> = Mutex::new(None);

/// 窗口已经开着时，用这个事件通知它「又有新的参数了，来取」
pub const OPEN_EVENT: &str = "tool:open";

/// 存一份待取参数（不开窗，截图那种自己管窗口的用）
pub fn set_pending<T: Serialize>(label: &str, payload: T) {
    let Ok(value) = serde_json::to_value(payload) else {
        crate::log!("[window] {label} 的参数无法序列化");
        return;
    };
    PENDING
        .lock()
        .unwrap()
        .get_or_insert_with(BTreeMap::new)
        .insert(label.to_string(), value);
}

/// 丢掉还没被取走的参数（这次开窗作废了）
pub fn clear_pending(label: &str) {
    if let Some(map) = PENDING.lock().unwrap().as_mut() {
        map.remove(label);
    }
}

/// 打开工具窗口并带上参数：窗口已经开着就发事件叫它来取
pub fn open_with<T: Serialize>(app: &AppHandle, spec: &ToolWindow, payload: T) -> Result<(), String> {
    let label = target_label(app, spec);
    set_pending(&label, payload);
    notify_and_open(app, spec, &label)
}

/// 打开工具窗口；已经开着就发一次 `tool:open`，由窗口自己决定要不要刷新
pub fn open_notify(app: &AppHandle, spec: &ToolWindow) -> Result<(), String> {
    let label = target_label(app, spec);
    notify_and_open(app, spec, &label)
}

fn notify_and_open(app: &AppHandle, spec: &ToolWindow, label: &str) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.emit_to(label, OPEN_EVENT, ());
    }
    open_labeled(app, spec, label)
}

/// 切换工具窗口的全屏（⌃⌘F），返回切换后是不是全屏。和点绿色按钮是同一件事
pub fn toggle_fullscreen(win: &WebviewWindow) -> bool {
    let entering = !win.is_fullscreen().unwrap_or(false);
    if let Err(e) = win.set_fullscreen(entering) {
        crate::log!("[window] {} 切换全屏失败: {e}", win.label());
        return !entering;
    }
    entering
}

pub mod commands {
    use super::*;

    /// 工具窗口切全屏（⌃⌘F），返回切换后的状态
    #[tauri::command]
    pub fn toggle_tool_fullscreen(window: WebviewWindow) -> bool {
        toggle_fullscreen(&window)
    }

    /// 这扇窗现在是不是全屏。前端靠它决定 Esc 是退全屏还是关窗——
    /// 全屏可能是点绿色按钮进的，前端自己记不住
    #[tauri::command]
    pub fn is_tool_fullscreen(window: WebviewWindow) -> bool {
        window.is_fullscreen().unwrap_or(false)
    }

    /// 前端加载完 / 收到 `tool:open` 后调用，取走本窗口的开窗参数
    #[tauri::command]
    pub fn take_pending(window: String) -> Option<serde_json::Value> {
        PENDING.lock().unwrap().as_mut()?.remove(&window)
    }

    /// 哪些命令支持 ⌘回车另开一扇（搜索框用来显示提示）
    #[tauri::command]
    pub fn multi_commands() -> Vec<&'static str> {
        MULTI_COMMANDS.to_vec()
    }

    /// 搜索框的尺寸，由 Rust 统一下发（前端不再自己写一份）
    #[derive(Serialize)]
    pub struct Metrics {
        search_width: f64,
        /// 当前这块屏幕上剪贴板视图能用的最大高度
        max_height: f64,
    }

    #[tauri::command]
    pub fn launcher_metrics(app: AppHandle) -> Metrics {
        Metrics {
            search_width: SEARCH_WIDTH,
            max_height: launcher_max_height(&app, launcher(&app).as_ref()),
        }
    }

    /// 关掉某个工具窗口（Esc / ⌘W）。顺手把大小位置记下来——
    /// 前端自己调 `getCurrentWindow().close()` 的话，关闭事件里再读几何已经晚了
    #[tauri::command]
    pub fn close_tool_window(app: AppHandle, label: String) {
        if let Some(w) = app.get_webview_window(&label) {
            remember_box(&w.as_ref().window());
            let _ = w.close();
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    /// 搜索框要落在偏上的位置，而且展开到最大高度时底部不能跑出屏幕
    #[test]
    fn search_box_sits_high_and_still_fits() {
        // 2560×1600 Retina（scale 2）：max_height 560pt → 1120 物理
        let top = top_offset(1600, 1120, 48);
        assert_eq!(top, 266, "顶端该在屏幕高度的 1/6 处");
        assert!(top + 1120 + 48 <= 1600, "展开到最大高度也要留得下");
        // 1366×768，scale 1
        let top = top_offset(768, 560, 24);
        assert_eq!(top, 128);
        assert!(top + 560 + 24 <= 768);
    }

    /// 记下的位置只在同一块屏、且放得下时才用
    #[test]
    fn a_saved_position_is_only_reused_on_the_same_screen() {
        use crate::config::WindowBox;
        let laptop = [(0.0, 0.0, 1440.0, 900.0)];
        let saved = |screen| WindowBox { width: 953.0, height: 773.0, x: Some(403.0), y: Some(57.0), screen };
        let size = (953.0, 773.0);
        // 同一块屏：照用
        assert_eq!(usable_position(&saved(Some((1440.0, 900.0))), size, &laptop), Some((403.0, 57.0)));
        // 在 1920 宽的外接屏上记的，回到内建屏：不用（这就是「偏右」）
        assert_eq!(usable_position(&saved(Some((1920.0, 1080.0))), size, &laptop), None);
        // 旧记录没存屏幕尺寸：不可信，不用
        assert_eq!(usable_position(&saved(None), size, &laptop), None);
        // 同一块屏但窗口伸出去了：不用
        assert_eq!(usable_position(&saved(Some((1440.0, 900.0))), (1100.0, 773.0), &laptop), None);
        // 位置落在一块已经不存在的屏上：不用
        let gone = WindowBox { x: Some(2000.0), ..saved(Some((1440.0, 900.0))) };
        assert_eq!(usable_position(&gone, size, &laptop), None);
    }

    /// 标签和工具名的对应：只有「名字-数字」才算另开的那几扇
    #[test]
    fn extra_windows_map_back_to_their_tool() {
        assert_eq!(base_label("json"), "json");
        assert_eq!(base_label("json-2"), "json");
        assert_eq!(base_label("json-12"), "json");
        // 不是数字结尾的不动，免得哪天有个带横线的窗口名被误拆
        assert_eq!(base_label("pin-a"), "pin-a");
        assert_eq!(base_label("json-"), "json-");
    }

    /// 另开时取第一个空着的序号；第一扇自己没开就直接用它
    #[test]
    fn a_fresh_window_takes_the_first_free_slot() {
        let open = |taken: &'static [&'static str]| move |l: &str| taken.contains(&l);
        assert_eq!(fresh_label(&JSON, open(&[])), "json");
        assert_eq!(fresh_label(&JSON, open(&["json"])), "json-2");
        assert_eq!(fresh_label(&JSON, open(&["json", "json-2"])), "json-3");
        // 中间那扇关了，序号补回来，不会一路涨上去
        assert_eq!(fresh_label(&JSON, open(&["json", "json-3"])), "json-2");
    }

    /// 另开的窗口标题带序号，第一扇不带
    #[test]
    fn extra_windows_are_numbered_in_the_title() {
        assert_eq!(title_of(&JSON, "json"), "JSON 工具");
        assert_eq!(title_of(&JSON, "json-2"), "JSON 工具 2");
        assert_eq!(title_of(&DIFF, "diff-3"), "文本对比 3");
    }

    /// 能多开的是「各自装着一份内容」的窗口。管着同一份东西的（设置、服务……）
    /// 开两扇只会各改各的，不给多开
    #[test]
    fn only_content_windows_can_have_several() {
        let multi: Vec<&str> = TOOL_WINDOWS.iter().filter(|w| w.multi).map(|w| w.label).collect();
        assert_eq!(multi, ["json", "diff", "toolbox", "qr"]);
    }

    /// 屏幕矮到放不下时顶到上边距，而不是把底部甩出屏幕外
    #[test]
    fn short_screen_pins_to_the_top_margin() {
        // 600 高的屏：max_height 已按屏幕夹到 552（见 launcher_max_height）
        let top = top_offset(600, 552, 24);
        assert_eq!(top, 24, "该顶到上边距");
        assert!(top + 552 + 24 <= 600);
        // 比例算出来的位置更靠上时就用它，不会反而把窗口往下推
        assert!(top_offset(600, 552, 24) <= (600.0 * TOP_RATIO) as i32);
    }
}
