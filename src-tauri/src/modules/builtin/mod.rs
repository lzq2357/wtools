//! wtools 自身的命令

use super::{CommandDef, Module};
use tauri::AppHandle;

pub struct Builtin;

impl Module for Builtin {
    fn id(&self) -> &'static str {
        "wtools"
    }
    fn name(&self) -> &'static str {
        "wtools"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![
            CommandDef {
                key: "settings",
                title: "wtools 设置",
                subtitle: "快捷键与偏好设置",
                icon: "⚙️",
                keywords: &["settings", "preferences", "快捷键"],
                view: None,
                hidden: false,
            },
            CommandDef {
                key: "log",
                title: "打开 wtools 日志",
                subtitle: "截图卡住、快捷键没反应时，这里能看到每一步的耗时",
                icon: "📋",
                keywords: &["log", "rizhi", "日志", "排查", "debug"],
                view: None,
                hidden: false,
            },
            CommandDef {
                key: "quit",
                title: "退出 wtools",
                subtitle: "",
                icon: "⏻",
                keywords: &["quit", "exit"],
                view: None,
                hidden: false,
            },
        ]
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "settings" => crate::window::open_settings(app),
            // 用「访达里定位」而不是直接打开：日志可能被编辑器以只读方式锁住，
            // 在访达里选中更稳，想用什么看自己挑
            "log" => crate::mac::reveal(crate::log::path()),
            "quit" => {
                app.exit(0);
                Ok(())
            }
            _ => Err(format!("未知命令 {key}")),
        }
    }
}
