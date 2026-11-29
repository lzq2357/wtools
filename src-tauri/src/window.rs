//! 窗口管理：搜索框常驻预热（只隐藏不销毁），设置等工具窗口按需创建、关闭即销毁
//!
//! 窗口的尺寸只在这里定义一处。以前搜索框的宽度在 `tauri.conf.json`、本文件、
//! 前端 `win.ts` 各写了一份，高度又在前端和这里各写一份，靠注释提醒「需保持一致」；
//! 现在前端启动时用 [`commands::launcher_metrics`] 来取，改一个地方就够了。

use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
#[cfg(target_os = "macos")]
use objc2::MainThreadOnly;
#[cfg(target_os = "macos")]
use objc2_app_kit::NSPanel;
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
}

pub const SETTINGS: ToolWindow = ToolWindow {
    label: "settings",
    url: "settings.html",
    title: "wtools 设置",
    size: (800.0, 580.0),
    min_size: (640.0, 420.0),
};

pub const JSON: ToolWindow = ToolWindow {
    label: "json",
    url: "json.html",
    title: "JSON 工具",
    size: (1100.0, 720.0),
    min_size: (720.0, 480.0),
};

pub const TOOLBOX: ToolWindow = ToolWindow {
    label: "toolbox",
    url: "toolbox.html",
    title: "开发工具箱",
    size: (760.0, 560.0),
    min_size: (560.0, 420.0),
};

pub const QR: ToolWindow = ToolWindow {
    label: "qr",
    url: "qr.html",
    title: "二维码",
    size: (520.0, 620.0),
    min_size: (420.0, 480.0),
};

pub const SERVICES: ToolWindow = ToolWindow {
    label: "services",
    url: "services.html",
    title: "服务控制台",
    size: (560.0, 480.0),
    min_size: (420.0, 320.0),
};

pub const UNSIGN: ToolWindow = ToolWindow {
    label: "unsign",
    url: "unsign.html",
    title: "绕过应用签名",
    size: (560.0, 560.0),
    min_size: (420.0, 360.0),
};

/// 所有会记住大小和位置的窗口
pub const TOOL_WINDOWS: [&ToolWindow; 6] = [&SETTINGS, &JSON, &TOOLBOX, &QR, &SERVICES, &UNSIGN];

/// 搜索视图的逻辑宽度
pub const SEARCH_WIDTH: f64 = 760.0;
/// 剪贴板视图的逻辑宽度（要容纳双栏列表）
pub const CLIPBOARD_WIDTH: f64 = 1080.0;
/// 剪贴板视图想要的逻辑高度；屏幕装不下时按屏幕来，见 [`launcher_max_height`]
pub const LAUNCHER_MAX_HEIGHT: f64 = 780.0;
/// 与屏幕边缘保持的最小距离
const SCREEN_MARGIN: f64 = 24.0;

/// 搜索框当前显示的视图
static CURRENT_VIEW: Mutex<String> = Mutex::new(String::new());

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

fn set_current_view(view: &str) {
    *CURRENT_VIEW.lock().unwrap() = view.to_string();
}

fn current_view() -> String {
    CURRENT_VIEW.lock().unwrap().clone()
}

/// 某个视图下搜索框的逻辑宽度
pub fn view_width(view: &str) -> f64 {
    use crate::modules::clipboard::{VIEW, VIEW_FAVORITES};
    if view == VIEW || view == VIEW_FAVORITES {
        CLIPBOARD_WIDTH
    } else {
        SEARCH_WIDTH
    }
}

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
        eprintln!("[window] 未找到 launcher 窗口");
        return;
    };
    #[cfg(target_os = "macos")]
    {
        tune_macos_window(&win);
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
    use objc2_app_kit::{NSWindow, NSWindowDidResignKeyNotification};
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use std::ptr::NonNull;

    let Ok(ptr) = win.ns_window() else { return };
    // SAFETY: setup 在主线程执行，指针由 Tauri 保证有效
    let ns: &NSWindow = unsafe { &*(ptr as *const NSWindow) };
    let handle = app.clone();
    let block = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
        if should_hide_on_blur(&handle) {
            hide_launcher(&handle, false);
        }
    });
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
/// 搜索框的 collectionBehavior 是 CanJoinAllSpaces，会跟着你切到新空间，
/// 然后才因为失焦被隐藏——看起来就是「闪一下再消失」。
/// 听系统的空间切换通知，在切换的同时就收起来，不留这一下闪烁。
#[cfg(target_os = "macos")]
fn watch_space_change(app: &AppHandle) {
    use objc2_app_kit::{NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification};
    use objc2_foundation::NSNotification;
    use std::ptr::NonNull;

    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let block = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
            if !should_hide_on_blur(&handle) {
                return;
            }
            if let Some(w) = launcher(&handle) {
                if w.is_visible().unwrap_or(false) {
                    hide_launcher(&handle, false);
                }
            }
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

objc2::define_class!(
    /// 搜索框所用的面板。
    ///
    /// 关键是 `NonactivatingPanel`：这种面板**不激活所属应用就能成为键盘焦点窗口**，
    /// 于是呼出搜索框时不需要 `NSApp.activate`——而正是 activate 会把你从全屏应用
    /// 拽回 wtools 自己所在的空间（桌面）。不激活，就停在当前空间、盖在全屏应用上面。
    ///
    /// 无边框窗口默认 `canBecomeKeyWindow` 为 false，必须重写，否则输入框收不到按键。
    #[unsafe(super(NSPanel))]
    #[name = "WtoolsLauncherPanel"]
    #[thread_kind = MainThreadOnly]
    struct LauncherPanel;

    impl LauncherPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        /// 不抢「主窗口」身份：主窗口会让系统认为应用被激活了
        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

/// 把搜索框窗口改造成非激活面板，并让它能出现在所有桌面（含全屏应用的空间）
#[cfg(target_os = "macos")]
fn tune_macos_window(win: &WebviewWindow) {
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSWindow, NSWindowStyleMask};
    let Ok(ptr) = win.ns_window() else { return };
    // SAFETY: setup 在主线程执行，指针由 Tauri 保证指向有效的 NSWindow
    let ns: &NSWindow = unsafe { &*(ptr as *const NSWindow) };

    // Tauri 建出来的是 NSWindow，运行时换成我们的 NSPanel 子类。
    // SAFETY: LauncherPanel 继承自 NSPanel、NSPanel 继承自 NSWindow，
    // 没有新增实例变量，内存布局与原对象一致
    unsafe {
        objc2::ffi::object_setClass(
            ptr as *mut AnyObject,
            <LauncherPanel as objc2::ClassType>::class() as *const _ as *mut _,
        );
    }
    ns.setStyleMask(ns.styleMask() | NSWindowStyleMask::NonactivatingPanel);
    // 浮在普通窗口和全屏应用之上（与窗口切换器同一层级）
    ns.setLevel(101); // NSPopUpMenuWindowLevel
    ns.setCollectionBehavior(roaming());
}

/// 「能落到任何空间」：显示的那一刻需要它，面板才能出现在全屏应用所在的空间
#[cfg(target_os = "macos")]
fn roaming() -> objc2_app_kit::NSWindowCollectionBehavior {
    use objc2_app_kit::NSWindowCollectionBehavior as B;
    B::CanJoinAllSpaces | B::FullScreenAuxiliary | B::IgnoresCycle
}

/// 「钉在当前空间」：显示之后立刻切到这个，否则面板会同时存在于每个空间——
/// 切桌面时你到了新桌面就看得见它，然后才被隐藏，那一下闪烁就是这么来的。
/// （空间切换通知是 did，切换**完成后**才发，来不及在你看见之前收起来。）
#[cfg(target_os = "macos")]
fn pinned() -> objc2_app_kit::NSWindowCollectionBehavior {
    use objc2_app_kit::NSWindowCollectionBehavior as B;
    B::FullScreenAuxiliary | B::IgnoresCycle
}

/// 快捷键触发：同一视图已显示则隐藏，否则显示（或切换到）该视图
pub fn toggle_launcher(app: &AppHandle, view: &str) {
    match launcher(app) {
        Some(w) if w.is_visible().unwrap_or(false) && current_view() == view => {
            hide_launcher(app, true)
        }
        Some(_) => show_launcher(app, view),
        None => {}
    }
}

pub fn show_launcher(app: &AppHandle, view: &str) {
    let Some(win) = launcher(app) else { return };
    // 在把面板亮出来之前记下现在是谁在前台（见 FRONT_AT_SHOW）
    *FRONT_AT_SHOW.lock().unwrap() = crate::modules::clipboard::pasteboard::frontmost_app().1;
    // 取消还没到点的「清空现场」——这次呼出就是在保留时间之内
    HIDE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if !win.is_visible().unwrap_or(false) {
        position_on_cursor_monitor(app, &win, view);
    } else if view_width(&current_view()) != view_width(view) {
        // 已经显示着、只是换视图：宽度变了，重新水平居中（纵向位置不动）
        recenter(&win, view);
    }
    set_current_view(view);
    let _ = win.emit_to(LAUNCHER, "launcher:show", view);
    let w = win.clone();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let _ = w.show();
        #[cfg(target_os = "macos")]
        bring_panel_front(&handle, &w);
        // 非 macOS 上仍然走常规的聚焦
        #[cfg(not(target_os = "macos"))]
        let _ = w.set_focus();
    });
}

/// 把搜索框面板拎到当前空间的最前面并接管键盘，**不激活应用**。
///
/// 不能用 `win.set_focus()`：它内部是 `NSApp.activate(ignoringOtherApps:)`，
/// 激活应用会让系统切到 wtools 自己所在的空间——你在全屏应用里按快捷键就被弹回桌面。
/// 非激活面板可以在应用未激活的状态下成为 key window，这正是这类浮层的标准做法。
#[cfg(target_os = "macos")]
fn bring_panel_front(app: &AppHandle, win: &WebviewWindow) {
    use objc2_app_kit::NSWindow;
    let Ok(ptr) = win.ns_window() else { return };
    // SAFETY: 在主线程调用，指针由 Tauri 保证有效
    let ns: &NSWindow = unsafe { &*(ptr as *const NSWindow) };
    // 先放开空间限制，这样在全屏应用里也能落到当前这个空间
    ns.setCollectionBehavior(roaming());
    // orderFrontRegardless：应用未激活时也照样置顶
    ns.orderFrontRegardless();
    ns.makeKeyWindow();
    // 等这一帧落定后再钉住，之后切桌面它就不会跟着跑了
    let w = win.clone();
    let _ = app.run_on_main_thread(move || {
        if let Ok(ptr) = w.ns_window() {
            // SAFETY: 同上
            let ns: &NSWindow = unsafe { &*(ptr as *const NSWindow) };
            ns.setCollectionBehavior(pinned());
        }
    });
}

/// 失焦 / 切换空间时该不该收起搜索框。
///
/// 开了「进入功能后不自动收起」且当前在功能视图里（剪贴板等）就留着——
/// 边看剪贴板边切到别的应用操作是很自然的用法。
/// 纯搜索框不受影响：一失焦就收起，那是启动器该有的样子。
fn should_hide_on_blur(app: &AppHandle) -> bool {
    if current_view() == SEARCH_VIEW {
        return true;
    }
    !app.state::<crate::config::ConfigStore>().get().keep_open_in_view
}

/// 失焦时收起（尊重「进入功能后不自动收起」的设置）
pub fn hide_on_blur(app: &AppHandle) {
    if should_hide_on_blur(app) {
        hide_launcher(app, false);
    }
}

/// 收起搜索框。
///
/// 搜索框是非激活面板，呼出时从没抢走过「当前应用」的身份，所以**不需要**再把焦点还回去：
/// 焦点本来就还在你刚才用的那个应用上，order out 之后它的窗口自然重新成为 key。
///
/// 这里尤其不能 `app.hide()`：隐藏整个应用会让下次呼出必须先 unhide，
/// 而 unhide 会恢复所有窗口并激活应用，又把你从全屏应用拽回桌面。
pub fn hide_launcher(app: &AppHandle, _restore_focus: bool) {
    let Some(win) = launcher(app) else { return };
    let _ = win.hide();
    let _ = win.emit_to(LAUNCHER, "launcher:hide", ());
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

/// 没有其他可见窗口时隐藏整个应用，系统会把焦点还给之前的应用。
///
/// 截图遮罩这类**普通窗口**会激活应用，用完必须这样把焦点还回去。
/// 搜索框不走这里——它是非激活面板，从没抢走过焦点（见 [`hide_launcher`]）。
pub fn yield_focus(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let others_visible = app
            .webview_windows()
            .values()
            .any(|w| w.label() != LAUNCHER && w.is_visible().unwrap_or(false));
        if !others_visible {
            let _ = app.hide();
        }
    }
    let _ = app;
}

/// 显示在鼠标所在屏幕的水平居中、上方 1/4 处；屏幕较矮时上移，保证最大高度也能完整显示
fn position_on_cursor_monitor(app: &AppHandle, win: &WebviewWindow, view: &str) {
    let monitor = cursor_monitor(app, win);
    let Some(m) = monitor else { return };
    let scale = m.scale_factor();
    let (mp, ms) = (m.position(), m.size());
    let width = (view_width(view) * scale) as i32;
    let max_height = (launcher_max_height(app, Some(win)) * scale) as i32;
    let margin = (SCREEN_MARGIN * scale) as i32;
    let x = mp.x + ((ms.width as i32 - width) / 2).max(0);
    // max_height 已经按这块屏幕夹过，所以 `h - max_height - margin` 不会小于 margin，
    // 下面这两道夹取不会互相打架（以前高度写死 780，矮屏上 min 给出负数被 max 顶回
    // margin，窗口底部就露在屏幕外了，而搜索框还不让调整大小）
    let top = (ms.height as i32 / 4)
        .min(ms.height as i32 - max_height - margin)
        .max(margin);
    let y = mp.y + top;
    let _ = win.set_position(PhysicalPosition::new(x, y));
}

/// 只按新视图的宽度重新水平居中，纵向位置保持不变。
/// 用窗口当前所在的屏幕（而不是鼠标所在屏幕）：切视图时鼠标可能已经移到别的屏幕了
fn recenter(win: &WebviewWindow, view: &str) {
    let Some(m) = win.current_monitor().ok().flatten() else { return };
    let Ok(pos) = win.outer_position() else { return };
    let scale = m.scale_factor();
    let (mp, ms) = (m.position(), m.size());
    let width = (view_width(view) * scale) as i32;
    let x = mp.x + ((ms.width as i32 - width) / 2).max(0);
    let _ = win.set_position(PhysicalPosition::new(x, pos.y));
}

fn cursor_monitor(app: &AppHandle, win: &WebviewWindow) -> Option<tauri::Monitor> {
    app.cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| win.current_monitor().ok().flatten())
}

/// 前端在视图间切换时调用：记录视图，宽度变了就重新水平居中
pub fn switch_view(app: &AppHandle, view: &str) {
    if view_width(&current_view()) != view_width(view) {
        if let Some(win) = launcher(app) {
            if win.is_visible().unwrap_or(false) {
                recenter(&win, view);
            }
        }
    }
    set_current_view(view);
}

pub fn open_settings(app: &AppHandle) -> Result<(), String> {
    open_tool(app, &SETTINGS)
}

/// 打开工具窗口：已存在则唤到前台，否则新建（关闭即销毁，不常驻内存）。
/// 大小和位置用上次关窗时记下的，没记过才用默认值
pub fn open_tool(app: &AppHandle, spec: &ToolWindow) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(w) = app.get_webview_window(spec.label) {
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
    let mut builder = WebviewWindowBuilder::new(app, spec.label, WebviewUrl::App(spec.url.into()))
        .title(spec.title)
        .inner_size(size.0, size.1)
        .min_inner_size(spec.min_size.0, spec.min_size.1);
    // 记下的位置可能属于一块已经拔掉的外接屏，落在屏幕外就当没记过
    builder = match saved.and_then(|b| Some((b.x?, b.y?))).filter(|&(x, y)| on_some_screen(app, x, y)) {
        Some((x, y)) => builder.position(x, y),
        None => builder.center(),
    };
    let w = builder.build().map_err(|e| e.to_string())?;
    w.set_focus().map_err(|e| e.to_string())
}

/// 这个逻辑坐标点是不是落在某块屏幕上（留出一点余量，标题栏还抓得到就算）
fn on_some_screen(app: &AppHandle, x: f64, y: f64) -> bool {
    let Ok(monitors) = app.available_monitors() else { return false };
    monitors.iter().any(|m| {
        let scale = m.scale_factor();
        let (p, s) = (m.position(), m.size());
        let (left, top) = (p.x as f64 / scale, p.y as f64 / scale);
        let (right, bottom) = (left + s.width as f64 / scale, top + s.height as f64 / scale);
        x >= left - 8.0 && x < right - 80.0 && y >= top - 8.0 && y < bottom - 40.0
    })
}

/// 关窗前把大小和位置记下来。
///
/// 工具窗口是关掉就销毁的（省常驻内存），不记的话用户每次调好的尺寸都白调——
/// JSON 工具每次都回到 1100×720 居中。
pub fn remember_box(win: &tauri::Window) {
    let label = win.label();
    if !TOOL_WINDOWS.iter().any(|w| w.label == label) {
        return;
    }
    let Ok(scale) = win.scale_factor() else { return };
    let Ok(size) = win.inner_size() else { return };
    let size = size.to_logical::<f64>(scale);
    let pos = win.outer_position().ok().map(|p| p.to_logical::<f64>(scale));
    let geom = crate::config::WindowBox {
        width: size.width,
        height: size.height,
        x: pos.map(|p| p.x),
        y: pos.map(|p| p.y),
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
        eprintln!("[window] {label} 的参数无法序列化");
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
    set_pending(spec.label, payload);
    open_notify(app, spec)
}

/// 打开工具窗口；已经开着就发一次 `tool:open`，由窗口自己决定要不要刷新
pub fn open_notify(app: &AppHandle, spec: &ToolWindow) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(spec.label) {
        let _ = w.emit_to(spec.label, OPEN_EVENT, ());
    }
    open_tool(app, spec)
}

pub mod commands {
    use super::*;

    /// 前端加载完 / 收到 `tool:open` 后调用，取走本窗口的开窗参数
    #[tauri::command]
    pub fn take_pending(window: String) -> Option<serde_json::Value> {
        PENDING.lock().unwrap().as_mut()?.remove(&window)
    }

    /// 搜索框的尺寸，由 Rust 统一下发（前端不再自己写一份）
    #[derive(Serialize)]
    pub struct Metrics {
        search_width: f64,
        clipboard_width: f64,
        /// 当前这块屏幕上剪贴板视图能用的最大高度
        max_height: f64,
    }

    #[tauri::command]
    pub fn launcher_metrics(app: AppHandle) -> Metrics {
        Metrics {
            search_width: SEARCH_WIDTH,
            clipboard_width: CLIPBOARD_WIDTH,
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

    /// 前端在视图间切换时同步给 Rust（快捷键切换/隐藏的判断依赖它；视图宽度不同时重新居中）
    #[tauri::command]
    pub fn set_launcher_view(view: String, app: AppHandle) {
        switch_view(&app, &view);
    }

}
