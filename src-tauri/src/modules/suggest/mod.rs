//! 内容识别建议：看一眼手上的内容是什么，直接给出能对它做什么
//!
//! 两个入口共用同一套识别：
//! - 搜索框呼出、还没输入时，识别**剪贴板**内容（`clipboard_suggest`）
//! - 在搜索框里打字时，识别**输入的内容**本身（[`Module::search`]），
//!   所以直接粘贴一段 JSON 进输入框也能出现「JSON 格式化」
//!
//! 建议项不进搜索索引、不出现在设置页的快捷键列表里。

use crate::config::AppConfig;
use super::{CommandDef, Item, Module};
use crate::matcher::{FuzzyMatcher, Haystack, Query};
use crate::modules::clipboard::pasteboard::{self, Peek};
use crate::modules::{codec, json, qr, rsa};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::AppHandle;

pub struct Suggest;

/// 模块 ID；建议项的命令 ID 形如 `clip:json-format`
const ID: &str = "clip";

/// 预览文字最多显示的字符数
const PREVIEW_CHARS: usize = 80;

/// 内容识别出的建议排在普通搜索结果前面
const SCORE: u32 = 10_000;

/// 搜索框里正在被识别的输入。执行建议时优先用它，没有才回到剪贴板。
/// 输入框清空（改为读剪贴板）时一并清掉。
static INPUT: Mutex<Option<String>> = Mutex::new(None);

/// 本次呼出时「挂」在搜索框上的剪贴板内容。
/// 它让你可以一边带着这段内容、一边正常搜工具：输入「json」依然能搜到 JSON 相关的动作，
/// 回车时这段内容就是工具的输入。呼出时由 `clipboard_suggest` 设置，内容过期则清空。
static PAYLOAD: Mutex<Option<String>> = Mutex::new(None);

pub fn set_payload(text: Option<String>) {
    *PAYLOAD.lock().unwrap() = text;
}

/// 被用户摘掉的那段内容的指纹。剪贴板没变之前不再给它出建议——
/// 否则收起搜索框再呼出，刚摘掉的标签又自己回来了
static DISMISSED: Mutex<Option<String>> = Mutex::new(None);

fn set_dismissed(fingerprint: Option<String>) {
    *DISMISSED.lock().unwrap() = fingerprint;
}

fn is_dismissed(fingerprint: &str) -> bool {
    DISMISSED.lock().unwrap().as_deref() == Some(fingerprint)
}

/// 一段建议对应的内容指纹：同一份剪贴板内容算同一个
fn fingerprint(s: &ClipSuggestion) -> String {
    format!("{}:{}", s.kind, s.preview)
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipSuggestion {
    /// text / image / files
    pub kind: &'static str,
    /// 单行预览
    pub preview: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Json,
    Url,
    Path,
    Plain,
}

/// 内容的来源，只影响副标题措辞
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Clipboard,
    Input,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Source::Clipboard => "用剪贴板内容",
            Source::Input => "用输入的内容",
        }
    }
}

/// 识别文本类型。顺序：网址 → JSON → 存在的本地路径 → 普通文本
pub fn classify_text(s: &str) -> TextKind {
    let t = s.trim();
    if t.is_empty() {
        return TextKind::Plain;
    }
    if (t.starts_with("http://") || t.starts_with("https://"))
        && t.len() <= 2048
        && !t.chars().any(char::is_whitespace)
    {
        return TextKind::Url;
    }
    // JSON 工具支持注释、尾逗号、Java toString 等宽松写法，
    // 这里只做形状判断，不要求能被严格解析
    let shaped = (t.starts_with('{') && t.ends_with('}'))
        || (t.starts_with('[') && t.ends_with(']'))
        || (t.starts_with('"') && t.contains("\\\""))
        || is_java_to_string(t);
    if shaped {
        return TextKind::Json;
    }
    if expand_path(t).is_some_and(|p| p.exists()) {
        return TextKind::Path;
    }
    TextKind::Plain
}

/// Java 的 `类名{a=1, b=2}`（类名可以带包名）
fn is_java_to_string(t: &str) -> bool {
    if !t.ends_with('}') {
        return false;
    }
    let Some(i) = t.find('{') else { return false };
    let head = &t[..i];
    !head.is_empty()
        && head.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && head.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$')
}

/// 文本形式的本地路径：以 / 或 ~/ 开头、不含换行；~ 展开为 HOME
pub fn expand_path(s: &str) -> Option<PathBuf> {
    let t = s.trim();
    if t.contains('\n') || t.contains('\r') {
        return None;
    }
    if let Some(rest) = t.strip_prefix("~/") {
        let home = std::env::var("HOME").ok()?;
        return Some(PathBuf::from(home).join(rest));
    }
    t.starts_with('/').then(|| PathBuf::from(t))
}

/// 压成单行并截断，用于预览条
pub fn preview(s: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in s.trim().chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        if out.chars().count() >= PREVIEW_CHARS {
            out.push('…');
            return out;
        }
        out.push(c);
    }
    out
}

fn item(key: &str, title: &str, subtitle: &str, icon: &str) -> Item {
    Item {
        id: format!("{ID}:{key}"),
        title: title.to_string(),
        subtitle: subtitle.to_string(),
        icon: icon.to_string(),
        score: SCORE,
    }
}

/// 兜底项：任何情况下都给一个「剪贴板历史」入口（复用剪贴板模块已有的命令）
fn history_item() -> Item {
    Item {
        // 剪贴板模块的 open 命令（Module::id() 为 "clipboard"），它带 view，会在搜索框内切视图
        id: "clipboard:open".into(),
        title: "剪贴板历史".into(),
        subtitle: "浏览、搜索并粘贴复制过的内容".into(),
        icon: "📋".into(),
        score: SCORE,
    }
}

fn file_items() -> Vec<Item> {
    // 「在访达中显示」排在「打开」前面：手上是一条路径时，多半是想去那儿看看，
    // 而不是直接把文件打开——打开往往是不可逆的（起一个应用、改动这个文件）
    vec![
        item("reveal", "在访达中显示", "定位到这个文件", "🔎"),
        item("open-file", "打开", "用默认应用打开", "📂"),
    ]
}

/// 一段文本能做什么
fn text_items(text: &str, src: Source) -> Vec<Item> {
    match classify_text(text) {
        TextKind::Json => vec![
            item("json-format", "JSON 格式化", src.label(), "🧾"),
            item("json-diff", "JSON 对比", "作为对比的左侧内容", "🔀"),
        ],
        TextKind::Url => vec![
            item("open-url", "打开链接", "用默认浏览器打开", "🌐"),
            qr::make_item("把链接变成二维码，手机扫一下就能打开"),
        ],
        TextKind::Path => file_items(),
        TextKind::Plain => Vec::new(),
    }
}

fn set_input(text: &str) {
    *INPUT.lock().unwrap() = Some(text.to_string());
}

fn clear_input() {
    *INPUT.lock().unwrap() = None;
}

/// 剪贴板内容还算不算「刚复制的」。
/// `age` 为 None 表示本次启动以来剪贴板没变过，一律算过期；`limit` 为 0 表示不限时间
pub fn is_fresh(age_ms: Option<u64>, limit_secs: u32) -> bool {
    if limit_secs == 0 {
        return true;
    }
    age_ms.is_some_and(|age| age <= limit_secs as u64 * 1000)
}

/// 挂着的剪贴板内容能做的所有事（内容识别 + 编解码 + RSA）
fn payload_items(text: &str) -> Vec<Item> {
    let mut items = text_items(text, Source::Clipboard);
    items.extend(rsa::detect_items(text));
    items.extend(codec::detect_items(text));
    items
}

/// 按输入词过滤候选动作：标题能模糊匹配上才留下，得分用匹配分，这样排序与别处一致
fn filter_by_title(items: Vec<Item>, query: &Query, m: &mut FuzzyMatcher) -> Vec<Item> {
    items
        .into_iter()
        .filter_map(|mut item| {
            let hay = Haystack::new(&item.title, &[]);
            let score = m.score(query, &hay)?;
            item.score = SCORE + score;
            Some(item)
        })
        .collect()
}

/// 读取当前剪贴板并给出建议；剪贴板为空或读不到时返回 None。
/// 走 `peek`：图片只认类型，不做解码
pub fn suggest() -> Option<ClipSuggestion> {
    // 这条路径代表输入框是空的，之前识别过的输入作废
    clear_input();
    let (kind, preview_text, mut items) = match &pasteboard::peek()? {
        Peek::Files(paths) => {
            let first = paths.first()?;
            let name = PathBuf::from(first)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| first.clone());
            let text = if paths.len() > 1 {
                format!("{name} 等 {} 个文件", paths.len())
            } else {
                first.clone()
            };
            ("files", text, file_items())
        }
        Peek::Image => ("image", "图片".into(), vec![qr::decode_item()]),
        // 剪贴板路径带上编解码能识别出的转换（输入框路径由 codec 模块自己出结果，
        // 这里再加一遍会和它的结果撞 id）
        Peek::Text(s) => ("text", preview(s), payload_items(s)),
    };
    items.push(history_item());
    Some(ClipSuggestion { kind, preview: preview_text, items })
}

/// 执行建议时取当前要处理的文本：优先用输入框里识别到的，否则重新读剪贴板
/// （从呼出到回车之间剪贴板内容可能已经变了）
fn current_text() -> Result<String, String> {
    if let Some(s) = INPUT.lock().unwrap().clone() {
        return Ok(s);
    }
    match pasteboard::peek() {
        Some(Peek::Text(s)) => Ok(s),
        _ => Err("剪贴板里已经不是文本了".into()),
    }
}

/// 建议项对应的本地路径（输入框里的路径、复制的文件、或文本形式的路径）
fn current_path() -> Result<String, String> {
    let from_text = |s: &str| {
        expand_path(s)
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or_else(|| "不是有效的路径".to_string())
    };
    if let Some(s) = INPUT.lock().unwrap().clone() {
        return from_text(&s);
    }
    match pasteboard::peek() {
        Some(Peek::Files(paths)) => {
            paths.into_iter().next().ok_or_else(|| "剪贴板里没有文件".into())
        }
        Some(Peek::Text(s)) => from_text(&s),
        _ => Err("剪贴板里已经不是文件或路径了".into()),
    }
}

/// 后台打开，不阻塞界面；在独立线程里 wait，避免僵尸进程
fn open_with(args: &[&str]) -> Result<(), String> {
    let mut child = std::process::Command::new("open")
        .args(args)
        .spawn()
        .map_err(|e| format!("打开失败: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

impl Module for Suggest {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "内容识别"
    }

    /// 建议项不进搜索索引，也不可绑定快捷键
    fn commands(&self) -> Vec<CommandDef> {
        Vec::new()
    }

    /// 两件事：
    /// 1. 输入框里的内容本身要识别——粘贴一段 JSON 进来就该出现「JSON 格式化」；
    /// 2. 没识别出东西时，如果搜索框上挂着剪贴板内容，就按输入词**过滤**它能做的事，
    ///    这样你可以带着内容去搜工具（输入「json」→ 出现 JSON 格式化，回车用这段内容）。
    fn search(&self, query: &Query, m: &mut FuzzyMatcher, _cfg: &AppConfig) -> Vec<Item> {
        let text = query.text();
        let items = text_items(text, Source::Input);
        if !items.is_empty() {
            set_input(text);
            return items;
        }
        clear_input();
        let Some(payload) = PAYLOAD.lock().unwrap().clone() else { return Vec::new() };
        filter_by_title(payload_items(&payload), query, m)
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "json-format" => json::open(app, "format", Some(current_text()?), None),
            "json-diff" => json::open(app, "diff", Some(current_text()?), None),
            "open-url" => {
                let url = current_text()?.trim().to_string();
                // 只放行 http(s)，不把任意 scheme 交给 open
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    return Err("这不是一个网址".into());
                }
                open_with(&[&url])
            }
            "open-file" => open_with(&[&current_path()?]),
            "reveal" => open_with(&["-R", &current_path()?]),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

pub mod commands {
    use super::ClipSuggestion;
    use crate::config::ConfigStore;
    use crate::modules::clipboard::ClipboardService;
    use std::sync::Arc;
    use tauri::State;

    /// 用户把搜索框上挂的内容去掉了：之后的搜索不该再带着它，
    /// 收起再呼出也不该把它又端上来——直到剪贴板里换了别的东西
    #[tauri::command]
    pub fn clipboard_drop_payload() {
        super::set_dismissed(super::suggest().as_ref().map(super::fingerprint));
        super::set_payload(None);
        super::clear_input();
    }

    /// 搜索框呼出时调用：当前剪贴板内容能匹配到哪些功能。
    ///
    /// 只对「刚复制的」内容给建议——几小时前复制的东西弹出来只是噪音。
    /// 时限由设置里的「剪贴板建议时效」控制，0 表示不限。
    #[tauri::command]
    pub fn clipboard_suggest(
        store: State<'_, ConfigStore>,
        svc: State<'_, Arc<ClipboardService>>,
    ) -> Option<ClipSuggestion> {
        if !super::is_fresh(svc.age_ms(), store.get().suggest_seconds) {
            // 输入框是空的，之前识别过的输入和挂着的内容同样作废
            super::clear_input();
            super::set_payload(None);
            return None;
        }
        let found = super::suggest();
        // 摘掉过的那份内容，剪贴板没换之前别再出现
        if found.as_ref().is_some_and(|s| super::is_dismissed(&super::fingerprint(s))) {
            super::clear_input();
            super::set_payload(None);
            return None;
        }
        super::set_dismissed(None);
        // 文本内容挂到搜索框上，之后可以一边带着它一边搜工具
        super::set_payload(match (&found, crate::modules::clipboard::pasteboard::peek()) {
            (Some(s), Some(crate::modules::clipboard::pasteboard::Peek::Text(text))) if s.kind == "text" => Some(text),
            _ => None,
        });
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// INPUT / PAYLOAD 是模块级全局状态，碰它们的测试必须串行
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn exclusive() -> std::sync::MutexGuard<'static, ()> {
        // 前一个测试 panic 会毒化这把锁，这里不关心
        TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 摘掉的那段内容，剪贴板没换之前不该再冒出来（收起再呼出也一样）
    #[test]
    fn dismissed_content_stays_dismissed_until_clipboard_changes() {
        let _guard = exclusive();
        let sug = |preview: &str| ClipSuggestion {
            kind: "text",
            preview: preview.into(),
            items: Vec::new(),
        };
        let json = sug(r#"{"a":1}"#);
        set_dismissed(Some(fingerprint(&json)));
        assert!(is_dismissed(&fingerprint(&json)));
        // 复制了别的东西：那是新内容，照样给建议
        assert!(!is_dismissed(&fingerprint(&sug("另一段文字"))));
        set_dismissed(None);
        assert!(!is_dismissed(&fingerprint(&json)));
    }

    /// 搜索框上挂着剪贴板内容时，输入词用来**过滤**这段内容能做的事，
    /// 而不是去识别输入词本身
    #[test]
    fn payload_lets_you_search_tools_with_content_attached() {
        let _guard = exclusive();
        let m = &mut FuzzyMatcher::new();
        set_payload(Some(r#"{"a":1}"#.into()));

        // 输入 json 能搜到针对这段内容的 JSON 动作
        let titles: Vec<String> = Suggest
            .search(&Query::new("json"), m, &AppConfig::default())
            .into_iter()
            .map(|i| i.title)
            .collect();
        assert!(titles.iter().any(|t| t == "JSON 格式化"), "实际: {titles:?}");

        // 输入完全无关的词则什么都不给
        assert!(Suggest.search(&Query::new("完全无关的词"), m, &AppConfig::default()).is_empty());

        // 输入的内容自己能被识别时，优先识别输入（而不是挂着的内容）
        let items = Suggest.search(&Query::new("https://example.com"), m, &AppConfig::default());
        assert!(items.iter().any(|i| i.title == "打开链接"));
        assert_eq!(current_text().unwrap(), "https://example.com");

        set_payload(None);
        assert!(Suggest.search(&Query::new("json"), m, &AppConfig::default()).is_empty());
    }

    #[test]
    fn freshness_window() {
        // 3 秒内算新鲜
        assert!(is_fresh(Some(0), 3));
        assert!(is_fresh(Some(2_999), 3));
        assert!(is_fresh(Some(3_000), 3));
        assert!(!is_fresh(Some(3_001), 3));
        // 没变过的一律算过期
        assert!(!is_fresh(None, 3));
        // 0 表示不限时间，连「没变过」都认
        assert!(is_fresh(Some(999_999), 0));
        assert!(is_fresh(None, 0));
    }

    #[test]
    fn classify_json() {
        assert_eq!(classify_text(r#"{"a":1}"#), TextKind::Json);
        assert_eq!(classify_text(r#"{"":""}"#), TextKind::Json);
        assert_eq!(classify_text("  [1, 2, 3]\n"), TextKind::Json);
        assert_eq!(classify_text("{\n  // 注释\n  \"a\": 1,\n}"), TextKind::Json);
        assert_eq!(classify_text(r#""{\"a\":1}""#), TextKind::Json);
        // Java toString
        assert_eq!(classify_text("Money{amount=100, currency=CNY}"), TextKind::Json);
        assert_eq!(classify_text("com.example.Order{id=1}"), TextKind::Json);
        // 形状不完整的不算
        assert_eq!(classify_text(r#"{"a":1"#), TextKind::Plain);
        assert_eq!(classify_text("随便一句话{"), TextKind::Plain);
    }

    #[test]
    fn classify_url() {
        assert_eq!(classify_text("https://example.com/a?b=1"), TextKind::Url);
        assert_eq!(classify_text("  http://example.com  "), TextKind::Url);
        // 带空格的是一句话，不是网址
        assert_eq!(classify_text("http://example.com 看这个"), TextKind::Plain);
        assert_eq!(classify_text("ftp://example.com"), TextKind::Plain);
    }

    #[test]
    fn classify_path() {
        assert_eq!(classify_text("/etc/hosts"), TextKind::Path);
        assert_eq!(classify_text(" /usr/bin \n"), TextKind::Path);
        assert_eq!(classify_text("/no/such/file/xxxyyy"), TextKind::Plain);
        assert_eq!(classify_text("普通的一段中文"), TextKind::Plain);
        assert_eq!(classify_text(""), TextKind::Plain);
    }

    #[test]
    fn preview_collapses_and_truncates() {
        assert_eq!(preview("  a\n\tb  c  "), "a b c");
        let long = "字".repeat(200);
        let p = preview(&long);
        assert_eq!(p.chars().count(), PREVIEW_CHARS + 1);
        assert!(p.ends_with('…'));
        assert_eq!(preview("short"), "short");
    }

    #[test]
    fn typed_json_produces_items_and_remembers_input() {
        let _guard = exclusive();
        set_payload(None);
        let m = &mut FuzzyMatcher::new();
        let items = Suggest.search(&Query::new(r#"{"":""}"#), m, &AppConfig::default());
        assert_eq!(items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["clip:json-format", "clip:json-diff"]);
        assert_eq!(current_text().unwrap(), r#"{"":""}"#);
        // 普通词不识别，并且会清掉上一次记住的输入
        assert!(Suggest.search(&Query::new("safari"), m, &AppConfig::default()).is_empty());
        assert!(INPUT.lock().unwrap().is_none());
    }
}
