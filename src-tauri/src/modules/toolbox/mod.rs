//! 开发工具箱窗口：Base64 / URL / Unicode / UUID / 时间戳 / RSA 解密
//!
//! 和 ztools 的「开发工具箱」一样是一个带页签的**页面**：左边输入、右边列结果、逐条复制。
//! 搜索框里那套 `b64 <文本>` 的即时结果仍然保留（手快的人不用开窗），
//! 两边共用 [`crate::modules::codec::convert`]，不会出现两套口径。
//!
//! 计算在 Rust 侧（逻辑已经有单测），页面只管展示和复制。

use crate::modules::codec::{self, Line};
use crate::modules::rsa;
use serde::Serialize;
use tauri::{AppHandle, Manager};

/// 打开窗口时要切到的页签和要填入的内容（由 `window` 暂存，前端加载完来取）
#[derive(Debug, Clone, Serialize)]
pub struct Pending {
    tab: String,
    text: String,
}

/// 打开工具箱并切到某个页签；`text` 是预填的内容（通常来自剪贴板）
pub fn open(app: &AppHandle, tab: &str, text: String) -> Result<(), String> {
    let pending = Pending { tab: tab.to_string(), text };
    crate::window::open_with(app, &crate::window::TOOLBOX, pending)
}

/// 剪贴板里的文本，用来预填输入框
pub fn clipboard_text() -> String {
    match crate::modules::clipboard::pasteboard::peek() {
        Some(crate::modules::clipboard::pasteboard::Peek::Text(s)) => s,
        _ => String::new(),
    }
}

/// 一条结果，带上「能不能复制」的判断（RSA 失败时给的是提示文字，不该让人去复制）
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub copyable: bool,
}

impl From<Line> for Row {
    fn from(l: Line) -> Self {
        Row { label: l.label, value: l.value, copyable: true }
    }
}

pub mod commands {
    use super::*;

    /// 页签 + 输入 → 结果列表。输入每变一次调一次，内容都很小
    #[tauri::command]
    pub fn toolbox_convert(tab: String, input: String) -> Vec<Row> {
        if tab == "rsa" {
            return rsa_rows(&input);
        }
        if !codec::TABS.contains(&tab.as_str()) {
            crate::log!("[toolbox] 未知页签 {tab}");
            return Vec::new();
        }
        codec::convert(&tab, &input).into_iter().map(Row::from).collect()
    }

    /// RSA 页签：用钥匙串里的私钥逐个尝试解密
    fn rsa_rows(input: &str) -> Vec<Row> {
        let text = input.trim();
        if text.is_empty() {
            return Vec::new();
        }
        match rsa::try_decrypt(text) {
            Some(d) => vec![
                Row { label: "明文".into(), value: d.text, copyable: true },
                Row {
                    label: "用的密钥".into(),
                    value: format!("{}（{}）", d.key_name, d.padding),
                    copyable: false,
                },
            ],
            None => vec![Row {
                label: "没能解开".into(),
                value: "试过所有私钥和两种 padding 都不行。检查密文是否完整，或在设置里添加对应的私钥".into(),
                copyable: false,
            }],
        }
    }

    /// 「粘贴」按钮：把剪贴板里的文本取过来填进输入框
    #[tauri::command]
    pub fn toolbox_clipboard() -> String {
        clipboard_text()
    }

    /// 复制一条结果（同时记进剪贴板历史）
    #[tauri::command]
    pub fn toolbox_copy(text: String, app: AppHandle) -> Result<(), String> {
        let svc = app.state::<std::sync::Arc<crate::modules::clipboard::ClipboardService>>();
        svc.record_text(&app, &text, "开发工具箱");
        svc.deliver(&app, vec![crate::modules::clipboard::pasteboard::Content::Text(text)], false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tab_produces_rows() {
        for tab in codec::TABS {
            let rows = commands::toolbox_convert(tab.into(), "你好 wtools".into());
            assert!(!rows.is_empty(), "页签 {tab} 没有结果");
        }
    }

    #[test]
    fn rsa_tab_explains_failure_instead_of_offering_garbage() {
        let rows = commands::toolbox_convert("rsa".into(), "不是密文".into());
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].copyable, "解不开时不该让人去复制提示文字");
        // 空输入不报错，只是没结果
        assert!(commands::toolbox_convert("rsa".into(), "  ".into()).is_empty());
    }
}
