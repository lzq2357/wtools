//! 收藏、剪贴板历史各自的面板。
//!
//! 它们以前是搜索框里的两个「视图」：同一块面板，呼出搜索框就把收藏顶掉，
//! 开着收藏就没法再搜别的。现在一人一块面板，和搜索框三者互不相干——
//! 收藏开着，照样能呼出搜索框、能再开剪贴板。
//!
//! 和搜索框一样是**非激活面板**：不抢前台应用的身份，所以回车能直接粘到你正在用的
//! 那个应用里。除此之外它的举止就是一扇**普通窗口**：
//! - 不会因为失焦收起：收起它的是「事办完了」——回车粘贴、复制、Esc、快捷键
//! - 不浮在最上层：后开的 JSON 窗口、点到的别的应用，照常盖在它上面
//! - 待在呼出它的那个桌面上，不跟着你切桌面；到了别的桌面想用，按快捷键把它叫过来
//!
//! 窗口不预建（一个常驻的隐藏 webview 要几十 MB），第一次用到才建；
//! 之后只隐藏不销毁：再呼出是瞬间的，编到一半的东西也还在。

use crate::modules::clipboard::{VIEW, VIEW_FAVORITES};
use crate::window;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// 前端据此刷新列表、把焦点放回搜索框
const SHOW_EVENT: &str = "panel:show";

/// 这个视图名对应哪块面板。面板的窗口标签就用视图名本身（`clipboard` / `favorites`）
pub fn label_of(view: &str) -> Option<&'static str> {
    match view {
        v if v == VIEW => Some(VIEW),
        v if v == VIEW_FAVORITES => Some(VIEW_FAVORITES),
        _ => None,
    }
}

pub fn is_panel(label: &str) -> bool {
    label_of(label).is_some()
}

fn title_of(label: &str) -> &'static str {
    if label == VIEW_FAVORITES {
        "收藏"
    } else {
        "剪贴板历史"
    }
}

/// 快捷键。面板就在眼前、正拿着键盘：收起。其余情况都是「把它叫到跟前」——
/// 没开、被别的窗口盖住了、留在另一个桌面上，按一下都是同一个结果：它出现在最前面
pub fn toggle(app: &AppHandle, label: &'static str) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if at_hand(&handle, label) {
            hide(&handle, label);
        } else {
            show(&handle, label);
        }
    });
}

/// 面板就在手边（可见、在当前桌面、拿着键盘）。只能在主线程调
fn at_hand(app: &AppHandle, label: &str) -> bool {
    let Some(win) = app.get_webview_window(label) else { return false };
    #[cfg(target_os = "macos")]
    {
        crate::panel::at_hand(&win)
    }
    #[cfg(not(target_os = "macos"))]
    {
        win.is_visible().unwrap_or(false) && win.is_focused().unwrap_or(false)
    }
}

pub fn show(app: &AppHandle, label: &'static str) {
    let handle = app.clone();
    // 建窗口、碰 NSWindow 都得在主线程
    let _ = app.run_on_main_thread(move || {
        let win = match handle.get_webview_window(label) {
            Some(w) => w,
            None => match create(&handle, label) {
                Ok(w) => w,
                Err(e) => {
                    crate::log!("[panel] 建 {label} 面板失败: {e}");
                    return;
                }
            },
        };
        if !win.is_visible().unwrap_or(false) {
            // 另一块面板已经摆在那儿了就错开一点，不然正好盖在它上面
            let other = if label == VIEW { VIEW_FAVORITES } else { VIEW };
            let overlap = handle.get_webview_window(other).is_some_and(|w| w.is_visible().unwrap_or(false));
            window::place_panel(&handle, &win, window::CLIPBOARD_WIDTH, if overlap { 32.0 } else { 0.0 });
        }
        let _ = win.emit_to(label, SHOW_EVENT, ());
        let _ = win.show();
        // 叫到眼前这个桌面的最前面并拿键盘，不激活应用；之后就留在这个桌面
        #[cfg(target_os = "macos")]
        crate::panel::summon(&handle, &win, crate::panel::Stay::Here);
        #[cfg(not(target_os = "macos"))]
        let _ = win.set_focus();
    });
}

pub fn hide(app: &AppHandle, label: &str) {
    if let Some(win) = app.get_webview_window(label) {
        if win.is_visible().unwrap_or(false) {
            crate::log!("[panel] 收起 {label}");
        }
        let _ = win.hide();
    }
}

/// 正拿着键盘的那块面板（如果有）。粘贴 / 复制完要收起的是它——
/// 从搜索框里粘贴时，开着的收藏面板不该跟着没
pub fn focused(app: &AppHandle) -> Option<&'static str> {
    [VIEW, VIEW_FAVORITES]
        .into_iter()
        .find(|l| app.get_webview_window(l).is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false)))
}

fn create(app: &AppHandle, label: &'static str) -> Result<WebviewWindow, String> {
    use tauri::window::{Effect, EffectState, EffectsBuilder};
    let height = window::launcher_max_height(app, None);
    let win = WebviewWindowBuilder::new(app, label, WebviewUrl::App("clips.html".into()))
        .title(title_of(label))
        .inner_size(window::CLIPBOARD_WIDTH, height)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .accept_first_mouse(true)
        // 和搜索框同一种毛玻璃浮层
        .effects(EffectsBuilder::new().effect(Effect::Popover).state(EffectState::Active).radius(12.0).build())
        .build()
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    {
        crate::panel::adopt(&win);
        if let Some(ns) = crate::mac::ns_window(&win) {
            // 普通窗口的层级：不压在别的窗口上面，谁后来谁在上
            ns.setLevel(0);
        }
    }
    Ok(win)
}
