//! 截图：框选区域 → 标注 → 复制 / 保存；或框选后直接识别文字
//!
//! 流程：
//! 1. 快捷键触发 → 后台线程截取鼠标所在显示器、读取窗口位置（窗口吸附用）
//! 2. 主线程把遮罩窗口铺满该显示器，通知前端；前端取走原始像素画到画布上，再请求显示窗口
//! 3. 用户框选、标注；前端合成 PNG 交回 Rust 写入剪贴板或保存
//!
//! 遮罩窗口第一次使用时创建，之后只隐藏不销毁（再次截图无需重新加载页面）；
//! 截图像素在结束后立即释放。

pub mod capture;
pub mod pin;
mod state;

use crate::window;
use capture::{Capture, Display, WinRect};
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::{CommandDef, Module};

pub const WINDOW: &str = "shot";

/// 交给前端的截图信息
#[derive(Debug, Clone, Serialize)]
pub struct StartInfo {
    seq: u64,
    /// "capture" 截图标注；"ocr" 框选后直接识别文字
    mode: String,
    /// 像素尺寸
    width: usize,
    height: usize,
    /// 逻辑尺寸（点）
    lw: f64,
    lh: f64,
    scale: f64,
    /// 这块显示器在全局坐标里的左上角（逻辑像素）。贴图要靠它把选区换算成屏幕位置
    ox: f64,
    oy: f64,
    windows: Vec<WinRect>,
}

/// 这一轮走到哪了。只有这一个量，见 [`state`]
static STATE: Mutex<state::Machine<Capture>> = Mutex::new(state::Machine::new());

const PRIVACY_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";

pub fn start(app: &AppHandle, mode: &str) -> Result<(), String> {
    crate::log!("[screenshot] 触发 mode={mode}");
    if !capture::has_permission() {
        crate::log!("[screenshot] 没有屏幕录制权限，去系统设置");
        capture::request_permission();
        let _ = std::process::Command::new("open").arg(PRIVACY_URL).spawn();
        return Err("截图需要「屏幕录制」权限：请在 系统设置 → 隐私与安全性 → 屏幕与系统录音 中允许 wtools，然后重启 wtools".into());
    }
    if let Err(busy) = STATE.lock().unwrap().begin() {
        // 「按了快捷键没反应」就是走到了这里。看门狗 5 秒会兜底，
        // 所以日志里连着出现这行才算真卡住
        match busy {
            state::Busy::Capturing { age } => {
                crate::log!("[screenshot] 上一次触发还在截屏（已过 {age:?}），这次忽略")
            }
            state::Busy::Live { seq, ready, age } => {
                crate::log!("[screenshot] 上一轮（第 {seq} 次，画好={ready}，已过 {age:?}）还没结束，这次忽略")
            }
        }
        return Ok(());
    }
    let launcher_visible = app
        .get_webview_window(window::LAUNCHER)
        .is_some_and(|w| w.is_visible().unwrap_or(false));
    if launcher_visible {
        window::hide_launcher(app);
    }
    let app = app.clone();
    let mode = mode.to_string();
    std::thread::spawn(move || {
        // 等搜索框从屏幕上消失，避免被截进去
        if launcher_visible {
            std::thread::sleep(Duration::from_millis(120));
        }
        match grab(&mode) {
            Ok((display, seq)) => {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Err(e) = present(&handle, &display, seq) {
                        crate::log!("[screenshot] 第 {seq} 次：盖遮罩失败 {e}");
                        reset();
                    }
                });
            }
            Err(e) => {
                crate::log!("[screenshot] 截屏失败: {e}");
                reset();
            }
        }
    });
    Ok(())
}

/// 截屏并记录本次会话
fn grab(mode: &str) -> Result<(Display, u64), String> {
    let started = std::time::Instant::now();
    let display = capture::display_under_cursor();
    let found = started.elapsed();
    let windows = capture::windows_on(&display);
    let listed = started.elapsed();
    let cap = Capture::display(&display)?;
    let grabbed = started.elapsed();
    let b = display.bounds.size;
    // 下面两个都会被移进 StartInfo / 会话，日志要的几个数先取出来
    let (w, h, n) = (cap.width, cap.height, windows.len());
    // 截屏期间这一轮已经被收掉（比如权限弹窗把流程打断）就不往下走了
    let seq = STATE.lock().unwrap().captured(cap).ok_or("截完时这一轮已经结束")?;
    let info = StartInfo {
        seq,
        mode: mode.to_string(),
        width: w,
        height: h,
        lw: b.width,
        lh: b.height,
        scale: w as f64 / b.width,
        ox: display.bounds.origin.x,
        oy: display.bounds.origin.y,
        windows,
    };
    // 遮罩窗口是自己管的（首次创建、之后只隐藏），但待取参数走统一那套
    crate::window::set_pending(WINDOW, info);
    // 截屏本身的耗时值得记一笔：闲置久了系统会把截屏子系统收走，
    // 第一次重新唤起要 300ms 上下，之后稳定在 20ms 左右。
    // 分三段是为了看清慢在哪：找屏 / 枚举窗口 / 真正取像素
    crate::log!(
        "[screenshot] 第 {seq} 次：截屏 {grabbed:?}（找屏 {found:?}，{n} 个窗口 {:?}，取像素 {:?}）\
         {w}×{h} @{:.1}x",
        listed - found,
        grabbed - listed,
        w as f64 / b.width
    );
    Ok((display, seq))
}

/// 遮罩盖上之后，等前端把图画出来的最长时间。超时就认为这一轮废了：
/// 把遮罩撤掉、把「截图进行中」的标记清掉，否则快捷键会从此失灵
const READY_TIMEOUT: Duration = Duration::from_secs(5);

/// 遮罩盖上之后，这么久没有任何鼠标键盘动静就撤掉
const IDLE_TIMEOUT: Duration = Duration::from_secs(15);

/// 主线程：遮罩**立刻盖上**，再通知前端去取图。
///
/// 以前是等前端把 20MB 像素取回去、画完、再调 `shot_show` 才显示窗口。
/// 那中间是几百毫秒的「什么都没发生」：你以为快捷键没生效，又去点了别的东西，
/// 等画完了遮罩才糊上来（切了桌面的话，就是「切回来才看见截图」）。
/// 现在窗口是透明的，盖上的瞬间屏幕看着没变，但已经接管了键鼠——
/// 误点不会落到下面的应用上，Esc 立刻能退出；图画好了再铺上去，视觉上无缝
fn present(app: &AppHandle, display: &Display, seq: u64) -> Result<(), String> {
    let t = std::time::Instant::now();
    let (win, fresh) = match app.get_webview_window(WINDOW) {
        Some(w) => (w, false),
        // 首次截图要现场建 webview，几百毫秒都花在这儿
        None => (create_window(app)?, true),
    };
    let built = t.elapsed();
    // 整个应用隐藏着的时候（比如在设置窗口里按过 ⌘H），窗口怎么 orderFront 都不上屏，
    // 得先取消隐藏。用「不激活」的那个版本：普通的取消隐藏会顺带激活应用，
    // 一激活系统就可能切到 wtools 别的窗口所在的桌面（见 `take_keyboard`）
    #[cfg(target_os = "macos")]
    let before = app_state();
    #[cfg(target_os = "macos")]
    crate::panel::unhide_app_quietly();
    #[cfg(target_os = "macos")]
    cover_display(&win, display);
    win.show().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    take_keyboard(&win);
    #[cfg(not(target_os = "macos"))]
    let _ = win.set_focus();
    win.emit_to(WINDOW, "shot:start", ()).map_err(|e| e.to_string())?;
    crate::log!(
        "[screenshot] 第 {seq} 次：遮罩已盖上（{}窗口 {built:?}，共 {:?}），等前端取图",
        if fresh { "新建" } else { "复用" },
        t.elapsed()
    );
    #[cfg(target_os = "macos")]
    {
        crate::log!("[screenshot] 第 {seq} 次：盖之前 {before}；盖之后 {}，{}", app_state(), window_state(&win));
        // 过一会儿再看一眼：真上屏了没有，日志里要能直接读出来
        let w = win.clone();
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            let _ = handle.run_on_main_thread(move || {
                crate::log!("[screenshot] 第 {seq} 次：400ms 后 {}，{}", app_state(), window_state(&w));
                // 还是没落到当前空间：收起来重新摆一次。这一轮已经结束了就不管
                if STATE.lock().unwrap().session(seq).is_some() && !crate::panel::on_active_space(&w) {
                    let _ = w.hide();
                    let _ = w.show();
                    take_keyboard(&w);
                    crate::log!("[screenshot] 第 {seq} 次：不在当前空间，重摆了一次 → {}", window_state(&w));
                }
            });
        });
    }
    watch_ready(app, seq);
    Ok(())
}

/// 盯着这一轮：到点还没「画好」就收摊。
///
/// 前端取图失败、或者窗口没加载起来时，原来会留下 BUSY=true，
/// 之后按多少次快捷键都没反应——只能重启 wtools
fn watch_ready(app: &AppHandle, seq: u64) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(READY_TIMEOUT);
        if STATE.lock().unwrap().stuck(seq) {
            crate::log!("[screenshot] 第 {seq} 次：{READY_TIMEOUT:?} 内没把图画出来，撤掉遮罩");
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || finish(&handle));
            return;
        }
        // 第二道：图画出来了，但遮罩上一直没有任何鼠标键盘动静。
        // 遮罩是全屏的，真在屏上的话鼠标动一下就会碰到；一直碰不到，多半是它没上屏
        // （按了没反应、切走才弹出的那种）。这时 Esc 和右键都够不着它，只能这边收
        std::thread::sleep(IDLE_TIMEOUT - READY_TIMEOUT);
        if STATE.lock().unwrap().untouched(seq) {
            crate::log!("[screenshot] 第 {seq} 次：盖上 {IDLE_TIMEOUT:?} 没有任何鼠标键盘动静，多半没上屏，撤掉遮罩");
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || finish(&handle));
        }
    });
}

/// 遮罩窗口**不预建**：一个常驻的隐藏 webview 要 35~40MB，
/// 对菜单栏小工具来说不值得。首次截图现场建，之后留着复用（只隐藏不销毁）。
///
/// 冷启动那一次的代价也不再是「屏幕上什么都没有」了：窗口建出来的那一刻
/// 就透明地盖上去（见 `present`），只是画面定格得晚几百毫秒
fn create_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    let win = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("shot.html".into()))
        .title("wtools 截图")
        .decorations(false)
        .resizable(false)
        .visible(false)
        .skip_taskbar(true)
        // 透明：图还没画上去之前先把遮罩盖上，屏幕看着没变，但键鼠已经归我们了
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .accept_first_mouse(true)
        .build()
        .map_err(|e| e.to_string())?;
    // 非激活面板：不激活 wtools 就能接管键盘，不会因此被系统带去别的桌面
    #[cfg(target_os = "macos")]
    crate::panel::adopt(&win);
    #[cfg(target_os = "macos")]
    if let Some(ns) = crate::mac::ns_window(&win) {
        use objc2_app_kit::NSWindowAnimationBehavior;
        // 盖住菜单栏和 Dock。出现在哪些桌面由每次 `take_keyboard` 时定
        ns.setLevel(1000);
        ns.setAnimationBehavior(NSWindowAnimationBehavior::None);
        ns.setHasShadow(false);
        ns.setMovable(false);
    }
    Ok(win)
}

/// 应用此刻是不是隐藏着、是不是前台（排查「遮罩不上屏」用）。只能在主线程调
#[cfg(target_os = "macos")]
fn app_state() -> String {
    use objc2_app_kit::NSApplication;
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else { return "不在主线程".into() };
    let ns = NSApplication::sharedApplication(mtm);
    format!("应用 隐藏={} 激活={}", ns.isHidden(), ns.isActive())
}

/// 遮罩窗口在 AppKit 眼里的状态。
///
/// 不记 occlusionState：实测窗口明明在屏上（WindowServer 报 on-screen）它也报「被遮挡」，
/// 应用没激活时这个值不可信，写进日志只会误导
#[cfg(target_os = "macos")]
fn window_state(win: &WebviewWindow) -> String {
    let Some(ns) = crate::mac::ns_window(win) else { return "窗口 拿不到".into() };
    format!("窗口 可见={} 当前空间={} 是key={}", ns.isVisible(), ns.isOnActiveSpace(), ns.isKeyWindow())
}

/// 把遮罩摆到最前并接管键盘，**不激活应用**（做法见 `panel::summon`）。
///
/// 以前这里用的是 `set_focus()`，它会激活 wtools。只要 wtools 在别的桌面还开着一个窗口
/// （设置、JSON 格式化……），系统的「切换到应用时去它窗口所在的空间」就会把人带走：
/// 在 A 应用里按截图，屏幕自己滑到另一个桌面，遮罩跟过去了，上面定格的却还是 A 的画面。
#[cfg(target_os = "macos")]
fn take_keyboard(win: &WebviewWindow) {
    crate::panel::summon(win.app_handle(), win, crate::panel::Stay::Everywhere);
}

/// 窗口铺满指定显示器（AppKit 坐标原点在主屏左下角）
#[cfg(target_os = "macos")]
fn cover_display(win: &WebviewWindow, d: &Display) {
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    let Some(ns) = crate::mac::ns_window(win) else { return };
    let b = d.bounds;
    let y = capture::main_display_height() - b.origin.y - b.size.height;
    ns.setFrame_display(
        NSRect::new(NSPoint::new(b.origin.x, y), NSSize::new(b.size.width, b.size.height)),
        false,
    );
}

/// 回到空闲。所有收尾路径都走这里
fn reset() {
    match STATE.lock().unwrap().end() {
        // 序号 0：还没截到图就收了（截屏失败），这一轮没有编号
        Some((0, took)) => crate::log!("[screenshot] 没截到图就结束了，用了 {took:?}"),
        Some((seq, took)) => crate::log!("[screenshot] 第 {seq} 次：结束，全程 {took:?}"),
        None => {}
    }
    crate::window::clear_pending(WINDOW);
}

/// 结束截图：隐藏遮罩、释放截图。
///
/// 遮罩从没激活过 wtools，原来那个应用一直是前台：遮罩一收，键盘自己就回到它手里，
/// 不用再隐藏应用或点名把焦点还回去
fn finish(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(WINDOW) {
        let _ = w.hide();
    }
    reset();
}

fn save_dir() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    // 跟随系统截图的保存位置
    let custom = std::process::Command::new("defaults")
        .args(["read", "com.apple.screencapture", "location"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().replacen('~', &home, 1))
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_dir());
    custom.unwrap_or_else(|| std::path::Path::new(&home).join("Desktop"))
}

fn timestamp() -> String {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!(
            "{}-{:02}-{:02} {:02}.{:02}.{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

pub struct ScreenshotModule;

impl Module for ScreenshotModule {
    fn id(&self) -> &'static str {
        "screenshot"
    }
    fn name(&self) -> &'static str {
        "截图"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![
            CommandDef {
                key: "capture",
                title: "截图",
                subtitle: "框选区域或窗口，标注后复制或保存",
                icon: "✂️",
                keywords: &["screenshot", "jietu", "截屏", "capture", "snip"],
                view: None,
                hidden: false,
            },
            CommandDef {
                key: "ocr",
                title: "截图识别文字",
                subtitle: "框选区域，识别其中的文字（OCR）",
                icon: "🔤",
                keywords: &["ocr", "shibie", "文字识别", "jietu", "截图"],
                view: None,
                hidden: false,
            },
        ]
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "capture" | "ocr" => start(app, key),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

pub mod commands {
    use super::*;
    use crate::modules::clipboard::{pasteboard, ClipboardService};
    use std::sync::Arc;
    use tauri::ipc::{InvokeBody, Request, Response};

    fn body(request: &Request<'_>) -> Result<Vec<u8>, String> {
        match request.body() {
            InvokeBody::Raw(bytes) if !bytes.is_empty() => Ok(bytes.clone()),
            _ => Err("没有收到图片数据".into()),
        }
    }

    /// 截图的 RGBA 像素（原始字节，前端直接放进 ImageData，省去编解码）
    #[tauri::command]
    pub async fn shot_image(seq: u64) -> Result<Response, String> {
        tauri::async_runtime::spawn_blocking(move || {
            let t = std::time::Instant::now();
            let guard = STATE.lock().unwrap();
            let Some(s) = guard.session(seq) else {
                // 前端拿着过期的 seq 来要图：这一轮已经被看门狗收掉了
                crate::log!("[screenshot] 第 {seq} 次：前端来取图但会话已失效");
                return Err("截图已失效".into());
            };
            let rgba = s.capture.rgba()?;
            // 20MB 级别的字节数组要过一次 IPC，这段慢就是「遮罩盖上了但画面迟迟不出来」
            crate::log!("[screenshot] 第 {seq} 次：取像素 {:.1}MB 用了 {:?}", rgba.len() as f64 / 1e6, t.elapsed());
            Ok(Response::new(rgba))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// 前端把图画好了。遮罩在 `present` 里就已经盖上，这里只是确认这一轮活着
    /// （看门狗据此判断要不要收摊）、顺手把窗口再焦点一次
    #[tauri::command]
    pub fn shot_show(app: AppHandle) -> Result<(), String> {
        if let Some((seq, took)) = STATE.lock().unwrap().mark_ready() {
            crate::log!("[screenshot] 第 {seq} 次：按下到画面出来共 {took:?}");
        }
        let w = app.get_webview_window(WINDOW).ok_or("截图窗口不存在")?;
        if !w.is_visible().unwrap_or(false) {
            w.show().map_err(|e| e.to_string())?;
        }
        #[cfg(target_os = "macos")]
        take_keyboard(&w);
        #[cfg(not(target_os = "macos"))]
        w.set_focus().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 遮罩上有了鼠标或键盘动静（前端每轮只报第一次）
    #[tauri::command]
    pub fn shot_touch() {
        if STATE.lock().unwrap().touch() {
            crate::log!("[screenshot] 遮罩上有动静了（确实上屏了）");
        }
    }

    #[tauri::command]
    pub fn shot_cancel(app: AppHandle) {
        finish(&app);
    }

    /// 复制合成好的 PNG（请求体为图片字节）。不标记为「自己写入」，会照常进入剪贴板历史。
    #[tauri::command]
    pub fn shot_copy(request: Request<'_>, app: AppHandle) -> Result<(), String> {
        let png = body(&request)?;
        finish(&app);
        pasteboard::write(&pasteboard::Content::Image { png, width: 0, height: 0 }).map(|_| ())
    }

    /// 把合成好的 PNG 钉在屏幕上。`x, y, w, h` 是选区的屏幕位置（逻辑像素，全局坐标）
    #[tauri::command]
    pub fn shot_pin(request: Request<'_>, app: AppHandle) -> Result<(), String> {
        let png = body(&request)?;
        let num = |k: &str| -> Result<f64, String> {
            request
                .headers()
                .get(k)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("缺少 {k}"))
        };
        let (x, y, w, h) = (num("x")?, num("y")?, num("w")?, num("h")?);
        // 先钉再收遮罩：收尾时要看到「有贴图开着」，才不会把整个应用连贴图一起隐藏
        let pinned = pin::open(&app, png, x, y, w, h);
        finish(&app);
        pinned.map(|_| ())
    }

    /// 贴图窗口取自己的图（原始 PNG 字节）
    #[tauri::command]
    pub fn pin_image(window: tauri::WebviewWindow) -> Result<Response, String> {
        pin::image(window.label()).map(Response::new).ok_or_else(|| "这张贴图已经没了".into())
    }

    /// 把贴图复制到剪贴板（照常进剪贴板历史）
    #[tauri::command]
    pub fn pin_copy(window: tauri::WebviewWindow) -> Result<(), String> {
        let png = pin::image(window.label()).ok_or("这张贴图已经没了")?;
        pasteboard::write(&pasteboard::Content::Image { png, width: 0, height: 0 }).map(|_| ())
    }

    /// 保存合成好的 PNG：先关闭遮罩，再弹出保存对话框。返回保存路径，取消时返回 None。
    #[tauri::command]
    pub async fn shot_save(request: Request<'_>, app: AppHandle) -> Result<Option<String>, String> {
        let png = body(&request)?;
        finish(&app);
        tauri::async_runtime::spawn_blocking(move || {
            let dir = save_dir();
            let name = format!("截图 {}.png", timestamp());
            let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                r#"POSIX path of (choose file name with prompt "保存截图" default name "{}" default location (POSIX file "{}"))"#,
                esc(&name),
                esc(&dir.to_string_lossy())
            );
            let out = std::process::Command::new("osascript")
                .args(["-e", &script])
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Ok(None); // 用户取消
            }
            let mut path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !path.to_lowercase().ends_with(".png") {
                path.push_str(".png");
            }
            std::fs::write(&path, png).map_err(|e| format!("保存失败: {e}"))?;
            Ok(Some(path))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// 识别选区内的文字（像素坐标）
    #[tauri::command]
    pub async fn shot_ocr(seq: u64, x: f64, y: f64, w: f64, h: f64) -> Result<crate::ocr::OcrResult, String> {
        tauri::async_runtime::spawn_blocking(move || {
            let t = std::time::Instant::now();
            crate::log!("[ocr] 第 {seq} 次：识别选区 {w:.0}×{h:.0}");
            let png = {
                let guard = STATE.lock().unwrap();
                let s = guard.session(seq).ok_or("截图已失效")?;
                s.capture.crop_png(x, y, w, h)?
            };
            let cropped = t.elapsed();
            let path = std::env::temp_dir().join(format!("wtools-shot-ocr-{}-{seq}.png", std::process::id()));
            std::fs::write(&path, png).map_err(|e| e.to_string())?;
            let result = crate::ocr::recognize_file(&path);
            let _ = std::fs::remove_file(&path);
            match &result {
                // Vision 第一次调用要加载模型，比之后慢一个量级，分段才看得出来
                Ok(r) => crate::log!(
                    "[ocr] 第 {seq} 次：识别出 {} 行，裁图 {cropped:?}，共 {:?}",
                    r.lines.len(),
                    t.elapsed()
                ),
                Err(e) => crate::log!("[ocr] 第 {seq} 次：识别失败（{:?}）{e}", t.elapsed()),
            }
            result
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// 复制或粘贴文字（识别结果、颜色值），同时结束截图；文字会记入剪贴板历史
    #[tauri::command]
    pub fn shot_text(
        text: String,
        paste: bool,
        app: AppHandle,
        svc: tauri::State<'_, Arc<ClipboardService>>,
    ) -> Result<(), String> {
        finish(&app);
        svc.record_text(&app, &text, "截图");
        svc.deliver(&app, vec![pasteboard::Content::Text(text)], paste)
    }
}
