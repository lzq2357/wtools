//! 菜单栏图标

use tauri::{
    menu::{MenuBuilder, MenuItemBuilder},
    tray::TrayIconBuilder,
    AppHandle,
};

const TRAY_ID: &str = "main";

/// 最近一次点菜单栏图标的时刻（毫秒时间戳）
static LAST_CLICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 菜单栏菜单被拉开时记一笔。
///
/// 点状态栏图标会激活应用，系统随之发出「重新打开」事件（applicationShouldHandleReopen），
/// 而那个事件本来是用来响应「在访达 / 启动台里点 wtools 图标」的。
/// 不区分来源的话，点一下菜单栏图标就会莫名其妙弹出设置窗口。
///
/// 这里不能用 Tauri 的 `on_tray_icon_event`：状态栏项挂了菜单之后，点击被菜单吃掉，
/// 那个回调根本不会触发（上一版就栽在这）。改听 NSMenu 自己的「开始跟踪」通知，
/// 应用里只有托盘菜单是 NSMenu，不会误伤。
pub fn note_click() {
    LAST_CLICK.store(now_ms(), std::sync::atomic::Ordering::Relaxed);
}

/// `since` 之后有没有拉开过菜单栏菜单
pub fn clicked_since(since: u64) -> bool {
    LAST_CLICK.load(std::sync::atomic::Ordering::Relaxed) >= since
}

/// 当前毫秒时间戳
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// 按配置显示 / 隐藏菜单栏图标（设置页即时生效）
pub fn apply(app: &AppHandle, show: bool) -> tauri::Result<()> {
    let exists = app.tray_by_id(TRAY_ID).is_some();
    match (show, exists) {
        (true, false) => setup(app),
        (false, true) => {
            let _ = app.remove_tray_by_id(TRAY_ID);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// 监听「菜单栏菜单被拉开」。只需注册一次，之后托盘重建也不用重来
#[cfg(target_os = "macos")]
pub fn watch_menus(app: &AppHandle) {
    use objc2_app_kit::NSMenuDidBeginTrackingNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use std::ptr::NonNull;

    let _ = app.run_on_main_thread(|| {
        let block = block2::RcBlock::new(|_: NonNull<NSNotification>| note_click());
        let token = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSMenuDidBeginTrackingNotification),
                None,
                None,
                &block,
            )
        };
        // 与应用同生命周期
        std::mem::forget(token);
    });
}

#[cfg(not(target_os = "macos"))]
pub fn watch_menus(_app: &AppHandle) {}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItemBuilder::with_id("show", "打开搜索框").build(app)?;
    let shot = MenuItemBuilder::with_id("shot", "截图").build(app)?;
    let shot_ocr = MenuItemBuilder::with_id("shot_ocr", "截图识别文字").build(app)?;
    let settings = MenuItemBuilder::with_id("settings", "设置…")
        .accelerator("Cmd+,")
        .build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "退出 wtools")
        .accelerator("Cmd+Q")
        .build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&show, &shot, &shot_ocr, &settings])
        .separator()
        .item(&quit)
        .build()?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tauri::include_image!("icons/tray.png"))
        .icon_as_template(true)
        .tooltip("wtools")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => crate::window::show_launcher(app, crate::window::SEARCH_VIEW),
            "shot" | "shot_ocr" => {
                let mode = if event.id().as_ref() == "shot" { "capture" } else { "ocr" };
                // 等菜单收起后再截图，避免把菜单截进去
                let app = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    if let Err(e) = crate::modules::screenshot::start(&app, mode) {
                        crate::log!("[screenshot] {e}");
                    }
                });
            }
            "settings" => {
                let _ = crate::window::open_settings(app);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}
