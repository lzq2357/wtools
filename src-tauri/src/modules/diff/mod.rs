//! 文本对比：左右两段内容逐行比对
//!
//! 原本是 JSON 工具里的一个页签，拆出来单独成一个功能——要对比的多半不是 JSON：
//! 日志、SQL、配置、接口返回的报文都常要比一比。
//!
//! 两侧**都能解析成 JSON 时自动切到 JSON 模式**：先各自格式化成统一缩进再比，
//! 并按键路径列出差异（键顺序不影响结果）；否则就是普通的逐行文本对比。
//! 计算全在前端（大文本不经过 IPC），Rust 只负责开窗口、把要比的内容递进去。

use super::{CommandDef, Module};
use serde::Serialize;
use tauri::AppHandle;

pub struct TextDiff;

const ID: &str = "diff";

/// 窗口刚创建时前端还没开始监听事件，参数先交给 `window` 暂存，由前端加载完主动来取
#[derive(Debug, Clone, Serialize)]
pub struct Pending {
    /// 左侧内容
    left: Option<String>,
    /// 右侧内容（从剪贴板历史挑两条对比时才有）
    right: Option<String>,
}

pub fn open(app: &AppHandle, left: Option<String>, right: Option<String>) -> Result<(), String> {
    crate::window::open_with(app, &crate::window::DIFF, Pending { left, right })
}

impl Module for TextDiff {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "文本对比"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![CommandDef {
            key: "open",
            title: "文本对比",
            subtitle: "左右两段文本比差异；是 JSON 会自动格式化后再比",
            icon: "🔀",
            keywords: &["diff", "compare", "对比", "duibi", "比较", "bijiao", "文本", "json"],
            view: None,
            hidden: false,
        }]
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "open" => open(app, None, None),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

pub mod commands {
    use super::*;

    /// 从剪贴板历史等地方打开文本对比并载入内容
    #[tauri::command]
    pub fn diff_open(left: Option<String>, right: Option<String>, app: AppHandle) -> Result<(), String> {
        crate::window::hide_launcher(&app);
        open(&app, left, right)
    }
}
