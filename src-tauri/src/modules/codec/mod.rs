//! 编解码工具箱：Base64 / URL / Unicode / UUID / 时间戳
//!
//! 不开独立窗口：结果直接作为搜索结果出现，回车复制。两种用法——
//! - **自动识别**：输入（或剪贴板里）是 Base64 串、含 `%XX`、含 `\uXXXX`、时间戳或日期，
//!   直接给出解码 / 转换结果
//! - **前缀命令**：`b64 文本`、`url 文本`、`uni 文本`、`uuid [个数]`、`ts [时间]`
//!   走编码方向，避免每敲一个词都蹦出一堆编码结果
//!
//! 逻辑自 ztools「开发工具箱」(`dev-toolbox/codec.js`、`time.js`) 迁移。

use crate::config::AppConfig;
use super::{CommandDef, Item, Module};
use crate::matcher::{FuzzyMatcher, Query};
use crate::modules::clipboard::pasteboard::Content;
use crate::modules::clipboard::ClipboardService;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

pub struct Codec;

const ID: &str = "codec";

/// 识别到的转换结果排在普通搜索结果前面（略低于内容识别建议）
const SCORE: u32 = 9_500;

/// 单行结果最多显示的字符数
const MAX_SHOW: usize = 120;

/// 一条可复制的结果
#[derive(Debug, Clone, serde::Serialize)]
pub struct Line {
    pub label: String,
    pub value: String,
}

fn line(label: impl Into<String>, value: impl Into<String>) -> Line {
    Line { label: label.into(), value: value.into() }
}

/// 上一次搜索算出的结果，执行时按 key 取值复制。
///
/// key 由标签派生（`codec:copy-base64-解码`），对同一种转换是稳定的。
/// 以前用的是下标（`copy-0`）：同一个 ID 这次指 Base64 解码、下次指时间戳，
/// 而执行过的 ID 会被记进 usage.json 加权排序——等于给「第一条」这个位置
/// 不断加分，和用户到底常用哪种转换没有关系
static RESULTS: Mutex<Vec<(String, Line)>> = Mutex::new(Vec::new());

/// 标签 → 命令 key：小写、非字母数字换成连字符（中文原样保留，ID 不参与解析）
fn slug(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

pub(crate) mod text;
mod time;

// 对外：二维码、RSA 等模块会直接用这些
pub use text::{b64_decode, b64_encode};
use text::{
    b64_decode_text, has_percent_escape, has_unicode_escape, looks_binary_b64,
    maybe_base64, unicode_escape, unicode_unescape, url_decode, url_encode, uuid_lines,
};
use time::{format_time, now_ms, parse_time};

// ---------------------------------------------------------------- 结果组装


/// 带前缀的显式命令
/// 工具箱的页签 ID，和前端 `src/toolbox` 里的一一对应
pub const TABS: [&str; 5] = ["base64", "url", "unicode", "uuid", "time"];

/// 某个页签对内容做转换。搜索框里的 `b64 <文本>` 和工具箱页面共用这一套。
pub fn convert(tab: &str, input: &str) -> Vec<Line> {
    let text = input.trim();
    match tab {
        "base64" => {
            let mut out = vec![line("Base64 编码", b64_encode(text.as_bytes()))];
            if let Some(t) = b64_decode_text(text) {
                out.insert(0, line("Base64 解码", t));
            }
            out
        }
        "url" => {
            let mut out = Vec::new();
            if let Some(t) = url_decode(text).filter(|t| t != text) {
                out.push(line("URL 解码", t));
            }
            out.push(line("URL 编码（encodeURIComponent）", url_encode(text, false)));
            out.push(line("URL 编码（保留 :/?&=）", url_encode(text, true)));
            out
        }
        "unicode" => {
            let mut out = Vec::new();
            if has_unicode_escape(text) {
                out.push(line("Unicode 解码", unicode_unescape(text)));
            }
            out.push(line("Unicode 转义（\\uXXXX）", unicode_escape(text)));
            out
        }
        "uuid" => uuid_lines(text),
        "time" => {
            let ms = if text.is_empty() { now_ms() } else { parse_time(text).map(|t| t.0).unwrap_or(0) };
            if ms == 0 && !text.is_empty() {
                return vec![line("无法识别", format!("「{text}」不是时间戳也不是日期"))];
            }
            format_time(ms)
        }
        _ => Vec::new(),
    }
}

/// 搜索框里的前缀命令：`b64 <文本>`、`uuid 5`、`ts 2024-03-01`……
fn prefixed(query: &str) -> Option<Vec<Line>> {
    let (head, rest) = match query.split_once(char::is_whitespace) {
        Some((h, r)) => (h, r.trim()),
        None => (query, ""),
    };
    let tab = match head.to_lowercase().as_str() {
        "b64" | "base64" => "base64",
        "url" | "urlencode" | "urldecode" => "url",
        "uni" | "unicode" => "unicode",
        "uuid" | "guid" => "uuid",
        "ts" | "time" | "now" | "时间戳" => "time",
        _ => return None,
    };
    // 这三个必须带内容，不然只是在搜工具名，该让静态命令露出来
    if rest.is_empty() && matches!(tab, "base64" | "url" | "unicode") {
        return None;
    }
    Some(convert(tab, rest))
}

/// 不带前缀时的自动识别（只做解码方向，避免每个词都蹦出编码结果）
pub fn auto_detect(text: &str) -> Vec<Line> {
    let t = text.trim();
    if t.is_empty() {
        return Vec::new();
    }
    if has_unicode_escape(t) {
        return vec![line("Unicode 解码", unicode_unescape(t))];
    }
    if has_percent_escape(t) {
        if let Some(d) = url_decode(t).filter(|d| d != t) {
            return vec![line("URL 解码", d)];
        }
    }
    // 纯数字或日期形状：时间戳 / 日期互转
    let timeish = t.bytes().all(|c| c.is_ascii_digit())
        || (t.len() >= 8 && t.starts_with(|c: char| c.is_ascii_digit()) && t.contains(['-', '/', '年']));
    if timeish {
        if let Some((ms, unit)) = parse_time(t) {
            let mut out = format_time(ms);
            // 输入是时间戳就先给日期，输入是日期就先给毫秒时间戳
            if t.bytes().all(|c| c.is_ascii_digit()) && unit.ends_with("时间戳") {
                out.swap(0, 1);
            }
            out[0].label = format!("{}（识别为{unit}）", out[0].label);
            return out;
        }
    }
    if maybe_base64(t) {
        if let Some(d) = b64_decode_text(t) {
            if !d.is_empty() {
                return vec![line("Base64 解码", d)];
            }
        } else if looks_binary_b64(t) {
            return vec![line("Base64 解码", "解码结果不是文本，可能是密文或二进制数据")];
        }
    }
    Vec::new()
}

/// 结果显示成一行（控制字符压成空格、过长截断）
pub fn single_line(s: &str) -> String {
    let flat: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if flat.chars().count() > MAX_SHOW {
        flat.chars().take(MAX_SHOW).collect::<String>() + "…"
    } else {
        flat
    }
}

/// 供剪贴板建议复用：识别一段文本能转换出什么（结果同样记在 RESULTS 里，回车即复制）
pub fn detect_items(text: &str) -> Vec<Item> {
    let lines = auto_detect(text);
    if lines.is_empty() {
        return Vec::new();
    }
    items_from(lines)
}

fn items_from(lines: Vec<Line>) -> Vec<Item> {
    let mut keyed: Vec<(String, Line)> = Vec::with_capacity(lines.len());
    for l in lines {
        let base = slug(&l.label);
        // 同一批里标签理应唯一，万一撞了就加序号，免得被搜索结果去重吃掉一条
        let mut key = base.clone();
        let mut n = 2;
        while keyed.iter().any(|(k, _)| *k == key) {
            key = format!("{base}-{n}");
            n += 1;
        }
        keyed.push((key, l));
    }
    let items = keyed
        .iter()
        .enumerate()
        .map(|(i, (key, l))| Item {
            id: format!("{ID}:copy-{key}"),
            title: single_line(&l.value),
            subtitle: format!("{} · 回车复制", l.label),
            icon: "🧮".into(),
            score: SCORE - i as u32,
        })
        .collect();
    *RESULTS.lock().unwrap() = keyed;
    items
}

impl Module for Codec {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "编解码"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![
            CommandDef {
                key: "uuid",
                title: "生成 UUID",
                subtitle: "打开开发工具箱；搜索框里 uuid 5 可直接生成多个",
                icon: "🆔",
                keywords: &["uuid", "guid", "唯一id", "weiyiid"],
                view: None,
                hidden: false,
            },
            CommandDef {
                key: "now",
                title: "时间戳转换",
                subtitle: "打开开发工具箱；搜索框里 ts <时间> 可直接换算",
                icon: "🕒",
                keywords: &["timestamp", "时间戳", "now", "shijianchuo", "ts"],
                view: None,
                hidden: false,
            },
            CommandDef {
                key: "base64",
                title: "Base64 编码 / 解码",
                subtitle: "打开开发工具箱；搜索框里 b64 <文本> 可直接转换",
                icon: "🧮",
                keywords: &["base64", "b64", "编码", "解码", "bianma"],
                view: None,
                hidden: false,
            },
            CommandDef {
                key: "url",
                title: "URL 编码 / 解码",
                subtitle: "打开开发工具箱；搜索框里 url <文本> 可直接转换",
                icon: "🔗",
                keywords: &["url", "urlencode", "urldecode", "转义"],
                view: None,
                hidden: false,
            },
            CommandDef {
                key: "unicode",
                title: "Unicode 转义 / 还原",
                subtitle: "打开开发工具箱；搜索框里 uni <文本> 可直接转换",
                icon: "🔤",
                keywords: &["unicode", "转义", "escape"],
                view: None,
                hidden: false,
            },
        ]
    }

    fn search(&self, query: &Query, _m: &mut FuzzyMatcher, _cfg: &AppConfig) -> Vec<Item> {
        let text = query.text();
        let lines = prefixed(text).unwrap_or_else(|| auto_detect(text));
        if lines.is_empty() {
            return Vec::new();
        }
        items_from(lines)
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        if let Some(wanted) = key.strip_prefix("copy-") {
            let value = RESULTS
                .lock()
                .unwrap()
                .iter()
                .find(|(k, _)| k == wanted)
                .map(|(_, l)| l.value.clone())
                .ok_or("结果已过期，请重新搜索")?;
            return copy(app, value);
        }
        // 静态命令：打开开发工具箱页面，并把剪贴板内容填进去
        let tab = match key {
            "base64" | "url" | "unicode" => key,
            "uuid" => "uuid",
            "now" => "time",
            _ => return Err(format!("未知命令 {key}")),
        };
        let text = if tab == "uuid" { String::new() } else { crate::modules::toolbox::clipboard_text() };
        crate::modules::toolbox::open(app, tab, text)
    }
}

/// 复制到剪贴板，并记入剪贴板历史（wtools 自己写入的变化监听线程会跳过）
fn copy(app: &AppHandle, value: String) -> Result<(), String> {
    let svc = app.state::<Arc<ClipboardService>>();
    svc.record_text(app, &value, "编解码");
    svc.deliver(app, vec![Content::Text(value)], false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 同一种转换，两次搜索给出的命令 ID 必须一样（使用频率加权才有意义）
    #[test]
    fn result_ids_are_stable_across_searches() {
        let ids = |text: &str| -> Vec<String> {
            items_from(convert("base64", text)).into_iter().map(|i| i.id).collect()
        };
        let first = ids("hello");
        let second = ids("另一段完全不同的内容");
        assert!(first.contains(&"codec:copy-base64-编码".to_string()), "实际: {first:?}");
        assert_eq!(first, second, "同样的页签、不同的内容，命令 ID 应当一致");
    }

    #[test]
    fn slug_strips_punctuation() {
        assert_eq!(slug("Base64 编码"), "base64-编码");
        assert_eq!(slug("URL 编码（保留 :/?&=）"), "url-编码-保留");
        assert_eq!(slug("UUID v4 #1"), "uuid-v4-1");
    }








    #[test]
    fn auto_detect_picks_the_right_tool() {
        assert_eq!(auto_detect("\\u4f60\\u597d")[0].value, "你好");
        assert_eq!(auto_detect("%E4%BD%A0%E5%A5%BD")[0].value, "你好");
        assert_eq!(auto_detect("5L2g5aW9IHd0b29scw==")[0].value, "你好 wtools");
        assert!(auto_detect("1700000000").iter().any(|l| l.value == "1700000000000"));
        // 普通文字不触发
        assert!(auto_detect("safari").is_empty());
        assert!(auto_detect("打开设置").is_empty());
    }

    /// 每个静态命令都要能对应到工具箱的一个页签，否则回车打不开页面
    #[test]
    fn every_command_maps_to_a_tab() {
        for def in Codec.commands() {
            let tab = match def.key {
                "now" => "time",
                other => other,
            };
            assert!(TABS.contains(&tab), "命令 {} 没有对应页签", def.key);
        }
    }

    #[test]
    fn prefixed_commands() {
        let b = prefixed("b64 你好").unwrap();
        assert_eq!(b[0].value, "5L2g5aW9");
        let u = prefixed("url a b&c").unwrap();
        assert_eq!(u[0].value, "a%20b%26c");
        assert_eq!(prefixed("uni 你好").unwrap()[0].value, "\\u4f60\\u597d");
        assert_eq!(prefixed("uuid 5").unwrap().len(), 5);
        assert!(prefixed("ts 2024-03-01").is_some());
        assert!(prefixed("safari").is_none());
        // 只敲前缀、没带内容时不出结果，让「进入工具」的静态命令露出来
        assert!(prefixed("b64").is_none());
        assert!(prefixed("url").is_none());
        assert!(prefixed("uni").is_none());
        // uuid / ts 不需要内容也能直接给结果
        assert_eq!(prefixed("uuid").unwrap().len(), 4);
        assert_eq!(prefixed("now").unwrap().len(), 6);
    }
}
