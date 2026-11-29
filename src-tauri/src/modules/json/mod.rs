//! JSON 工具：格式化 / 转义
//!
//! 对比不在这儿——它拆成了独立的「文本对比」（`modules::diff`），要比的多半不是 JSON。
//! 计算全部在前端完成（大文本不经过 IPC），Rust 只负责打开窗口、传递要打开的内容。
//! 窗口按需创建、关闭即销毁，不占常驻内存。

use super::{CommandDef, Module};
use serde::Serialize;
use tauri::AppHandle;

/// 要载入的内容。窗口刚创建时前端还没开始监听事件，参数先交给 `window` 暂存，
/// 由前端加载完主动来取
#[derive(Debug, Clone, Serialize)]
pub struct Pending {
    text: Option<String>,
}

pub fn open(app: &AppHandle, text: Option<String>) -> Result<(), String> {
    crate::window::open_with(app, &crate::window::JSON, Pending { text })
}

pub struct JsonModule;

impl Module for JsonModule {
    fn id(&self) -> &'static str {
        "json"
    }
    fn name(&self) -> &'static str {
        "JSON"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![CommandDef {
            key: "format",
            title: "JSON 格式化",
            subtitle: "格式化 / 压缩 / 转义，自动读取剪贴板",
            icon: "🧾",
            keywords: &["json", "format", "geshihua", "转义", "escape", "压缩"],
            view: None,
            hidden: false,
        }]
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "format" => open(app, None),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

pub mod commands {
    use super::*;
    use crate::modules::clipboard::pasteboard::{self, Content};

    /// 从剪贴板历史等地方打开 JSON 工具并载入文本
    #[tauri::command]
    pub fn json_open(text: Option<String>, app: AppHandle) -> Result<(), String> {
        crate::window::hide_launcher(&app);
        open(&app, text)
    }

    /// 当前剪贴板里的文本（用于打开时自动载入）
    #[tauri::command]
    pub fn json_clipboard_text() -> Option<String> {
        match pasteboard::read()? {
            Content::Text(s) => Some(s),
            _ => None,
        }
    }
}
