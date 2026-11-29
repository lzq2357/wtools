mod actions;
mod autostart;
mod clip_panel;
mod commands;
mod config;
mod enhance;
mod hotkey;
mod icons;
#[macro_use]
mod log;
mod mac;
mod matcher;
mod ocr;
#[cfg(target_os = "macos")]
mod panel;
mod modules;
mod tray;
mod usage;
mod window;

use tauri::{Manager, RunEvent, WindowEvent};

/// 命令行子命令：`wtools --ocr <图片路径>` 输出识别结果 JSON。
/// 返回 true 表示已作为子命令处理完毕，调用方应直接退出。
pub fn run_cli() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some(ocr::CLI_FLAG) {
        let code = match args.get(2).ok_or_else(|| "缺少图片路径".to_string()).and_then(|p| ocr::cli(p)) {
            Ok(json) => {
                println!("{json}");
                0
            }
            Err(e) => {
                crate::log!("{e}");
                1
            }
        };
        std::process::exit(code);
    }
    false
}

pub fn run() {
    // 异步命令只负责把耗时工作交给阻塞线程池，2 个工作线程足够（默认按 CPU 核数开）
    if let Ok(rt) = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        tauri::async_runtime::set(rt.handle().clone());
        std::mem::forget(rt);
    }
    let app = tauri::Builder::default()
        // 重复启动时唤起已有实例的设置窗口
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            let _ = window::open_settings(app);
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(hotkey::on_shortcut)
                .build(),
        )
        .register_asynchronous_uri_scheme_protocol(icons::SCHEME, icons::handle)
        .register_asynchronous_uri_scheme_protocol(
            modules::clipboard::SCHEME,
            modules::clipboard::handle_protocol,
        )
        .invoke_handler(tauri::generate_handler![
            commands::search,
            commands::fuzzy_filter,
            commands::execute,
            commands::hide_launcher,
            commands::open_settings,
            commands::list_hotkeys,
            commands::log_path,
            commands::log_reveal,
            commands::search_commands,
            commands::search_apps,
            commands::set_hotkey,
            commands::suspend_hotkeys,
            commands::general_get,
            commands::general_set,
            commands::launcher_items,
            window::commands::take_pending,
            window::commands::launcher_metrics,
            window::commands::close_tool_window,
            window::commands::toggle_tool_fullscreen,
            window::commands::multi_commands,
            window::commands::is_tool_fullscreen,
            autostart::autostart_status,
            autostart::autostart_set,
            autostart::autostart_open_settings,
            enhance::commands::enhance_get,
            enhance::commands::enhance_set,
            enhance::commands::enhance_quit_original,
            enhance::commands::enhance_retry,
            enhance::commands::enhance_import,
            enhance::commands::enhance_running_apps,
            enhance::commands::enhance_open_accessibility,
            modules::clipboard::commands::clipboard_list,
            modules::clipboard::commands::clipboard_detail,
            modules::clipboard::commands::clipboard_paste,
            modules::clipboard::commands::clipboard_paste_text,
            modules::clipboard::commands::clipboard_delete,
            modules::clipboard::commands::clipboard_favorite,
            modules::clipboard::commands::clipboard_set_tags,
            modules::web::web_get_settings,
            modules::web::web_set_settings,
            modules::clipboard::commands::favorites_save,
            modules::clipboard::commands::favorites_placeholders,
            modules::clipboard::commands::clipboard_clear,
            modules::clipboard::commands::clipboard_ocr,
            modules::clipboard::commands::clipboard_reveal,
            modules::clipboard::commands::clipboard_run_action,
            modules::clipboard::commands::clipboard_test_action,
            modules::clipboard::commands::clipboard_get_settings,
            modules::clipboard::commands::clipboard_set_settings,
            modules::clipboard::commands::clipboard_tag_counts,
            modules::clipboard::commands::clipboard_rename_tag,
            modules::clipboard::commands::favorites_get_settings,
            modules::clipboard::commands::favorites_set_settings,
            modules::clipboard::commands::clipboard_choose_dir,
            modules::clipboard::commands::clipboard_set_dir,
            modules::clipboard::commands::clipboard_bulk_favorite,
            modules::json::commands::json_open,
            modules::diff::commands::diff_open,
            modules::json::commands::json_clipboard_text,
            modules::unsign::commands::unsign_apps,
            modules::unsign::commands::unsign_fix,
            modules::services::commands::services_list,
            modules::services::commands::services_op,
            modules::services::commands::services_call,
            modules::services::commands::services_host,
            modules::services::commands::services_set_host,
            modules::services::commands::services_choose_host,
            modules::toolbox::commands::toolbox_convert,
            modules::toolbox::commands::toolbox_copy,
            modules::toolbox::commands::toolbox_clipboard,
            modules::qr::commands::qr_copy_png,
            modules::qr::commands::qr_svg,
            modules::qr::commands::qr_decode_clipboard,
            modules::qr::commands::qr_decode_file,
            modules::rsa::commands::rsa_keys,
            modules::rsa::commands::rsa_add_key,
            modules::rsa::commands::rsa_delete_key,
            modules::rsa::commands::rsa_check_key,
            modules::rsa::commands::rsa_import_path,
            modules::rsa::commands::rsa_key_file,
            modules::rsa::commands::rsa_import_file,
            modules::rsa::commands::rsa_choose_import_file,
            modules::suggest::commands::clipboard_suggest,
            modules::suggest::commands::clipboard_drop_payload,
            modules::bookmarks::commands::bookmarks_folders,
            modules::bookmarks::commands::bookmarks_set_blacklist,
            modules::bookmarks::commands::bookmarks_set_limit,
            modules::bookmarks::commands::bookmarks_limit,
            modules::bookmarks::commands::bookmarks_count,
            modules::screenshot::commands::shot_image,
            modules::screenshot::commands::shot_show,
            modules::screenshot::commands::shot_cancel,
            modules::screenshot::commands::shot_touch,
            modules::screenshot::commands::shot_pin,
            modules::screenshot::commands::pin_image,
            modules::screenshot::commands::pin_copy,
            modules::screenshot::commands::shot_copy,
            modules::screenshot::commands::shot_save,
            modules::screenshot::commands::shot_ocr,
            modules::screenshot::commands::shot_text,
        ])
        .setup(|app| {
            // 只在菜单栏显示，不占 Dock
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            let paths = app.path();
            if let Ok(dir) = paths.app_cache_dir() {
                icons::init(dir);
            }
            if let Ok(dir) = paths.app_config_dir() {
                // 日志要尽早开：下面这些初始化本身就可能出问题
                log::init(&dir);
                modules::rsa::store::init(dir);
            }
            let data_dir = paths
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("wtools"));
            let usage_file = data_dir.join("usage.json");
            app.manage(config::ConfigStore::load(&handle));
            let clipboard = modules::clipboard::ClipboardService::open(
                data_dir.join("clipboard"),
                app.state::<config::ConfigStore>().get().clipboard.data_dir.clone(),
            )?;
            modules::clipboard::register(&clipboard);
            clipboard.start_watcher(handle.clone());
            app.manage(clipboard);
            app.manage(modules::Registry::new(modules::all(), usage::Usage::load(usage_file)));
            app.manage(hotkey::HotkeyState::default());

            window::setup_launcher(&handle);
            modules::finder::service::setup(&handle);
            tray::watch_menus(&handle);
            if app.state::<config::ConfigStore>().get().tray_icon {
                tray::setup(&handle)?;
            }
            hotkey::apply_all(&handle);
            enhance::init(&handle);
            Ok(())
        })
        .on_window_event(|win, event| {
            // 搜索框失焦即隐藏。macOS 上主要由 window.rs 的 resign key 通知负责（更及时），
            // 这里作为兜底，也覆盖非 macOS 平台
            if win.label() == window::LAUNCHER {
                if let WindowEvent::Focused(false) = event {
                    window::hide_launcher(win.app_handle());
                }
                return;
            }
            // 工具窗口关掉就销毁，走之前把大小和位置记下来，下次按原样打开
            if let WindowEvent::CloseRequested { .. } = event {
                window::remember_box(win);
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building wtools");

    app.run(|app, event| match event {
        // 关闭最后一个可见窗口时不退出，常驻菜单栏；只有显式 app.exit() 才退出
        RunEvent::ExitRequested { api, code, .. } if code.is_none() => api.prevent_exit(),
        // 已在运行时再次点击应用图标（访达 / 启动台 / 程序坞）：系统不会启动新进程，只发送「重新打开」事件。
        // 打开设置窗口——菜单栏图标被隐藏时，这是唯一能把它调回来的入口。
        //
        // 点菜单栏图标也会触发同一个事件，那种情况下不该弹设置窗口。可是**顺序是反的**：
        // 点状态栏时先激活应用（这个事件立刻就到），菜单之后才展开。
        // 所以不能当场判断「刚才是不是点了菜单栏」，得等一下看菜单有没有跟着拉开。
        // 这点延迟对真正的「点程序图标」无感。
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let app = app.clone();
            let at = tray::now_ms();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(250));
                if tray::clicked_since(at) {
                    return; // 菜单跟着开了，说明这次是点的菜单栏
                }
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    let _ = window::open_settings(&handle);
                });
            });
        }
        _ => {}
    });
}
