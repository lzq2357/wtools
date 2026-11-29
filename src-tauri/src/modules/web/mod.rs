//! 网页搜索：在搜索框里打「g 关键词」「bing 关键词」，回车用浏览器搜
//!
//! 两种出现方式：
//! - **点名**：输入以某个引擎的关键字或名字开头（`g rust`、`google rust`），
//!   这一条排在最前面——你已经说了要用它搜
//! - **兜底**：随便输点什么，列表最下面也挂着前两个引擎的「用 X 搜索」，
//!   本机什么都没搜到时不用删掉重打
//!
//! 输入的本身是个网址时，给一条「打开网址」。

use super::{Item, Module};
use crate::config::{AppConfig, WebEngine, WebSearchConfig};
use crate::matcher::{FuzzyMatcher, Query};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{AppHandle, State};

pub struct Web;

const ID: &str = "web";

/// 点名用某个引擎搜：排在普通结果前面（和计算器一个量级，略低——算式优先）
const NAMED_SCORE: u32 = 9_500;
/// 兜底：排在所有正经结果后面
const FALLBACK_SCORE: u32 = 40;
/// 兜底最多挂几个引擎，再多就把列表尾巴占满了
const FALLBACK_ENGINES: usize = 2;
/// 短于这个长度不挂兜底：刚敲一个字母时列表底下跳出「用 Google 搜索 g」只是打扰
const FALLBACK_MIN_CHARS: usize = 2;

/// 兜底条目的 ID 前缀。搜索汇总那边据此不给它加「常用」分：
/// 兜底就该待在最下面，用得再多也不能爬到本机结果上面去
pub const FALLBACK_ID: &str = "web:fb:";

/// 上一次搜索给出的条目：命令 key → 要打开的网址。
///
/// 网址不放进条目 ID：ID 会记进使用频率里（见 `usage`），那样每搜一个词就多一条记录，
/// 搜过什么也跟着落了盘。ID 只是「哪个引擎」，词留在内存里
static LAST: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// 这段输入打算让哪个引擎搜什么
#[derive(Debug, PartialEq)]
pub struct Plan<'a> {
    pub engine: &'a WebEngine,
    pub query: String,
    /// 用户点了名（输入以关键字 / 引擎名开头），不是兜底
    pub named: bool,
}

/// 输入以「关键字 + 空格」或「引擎名 + 空格」开头、后面还有内容
fn named<'a>(text: &str, engines: &'a [WebEngine]) -> Option<(&'a WebEngine, String)> {
    let (head, rest) = text.split_once(char::is_whitespace)?;
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let head = head.to_lowercase();
    let engine = engines.iter().find(|e| {
        (!e.keyword.is_empty() && e.keyword.to_lowercase() == head) || e.name.to_lowercase() == head
    })?;
    Some((engine, rest.to_string()))
}

pub fn plan<'a>(text: &str, cfg: &'a WebSearchConfig) -> Vec<Plan<'a>> {
    let text = text.trim();
    let engines: Vec<&WebEngine> = cfg.engines.iter().filter(|e| e.url.contains("{query}")).collect();
    if let Some((engine, query)) = named(text, &cfg.engines) {
        if engine.url.contains("{query}") {
            return vec![Plan { engine, query, named: true }];
        }
    }
    if !cfg.fallback || text.chars().count() < FALLBACK_MIN_CHARS || looks_like_url(text) {
        return Vec::new();
    }
    engines
        .into_iter()
        .take(FALLBACK_ENGINES)
        .map(|engine| Plan { engine, query: text.to_string(), named: false })
        .collect()
}

/// 只认写明了协议的：`example.com` 这种裸域名和「文件名.后缀」「版本号」分不清，
/// 认错了会把一条「打开网址」顶到最前面
fn looks_like_url(text: &str) -> bool {
    let lower = text.to_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && lower.len() > "https://".len()
        && !text.contains(char::is_whitespace)
}

pub fn url_for(engine: &WebEngine, query: &str) -> String {
    engine.url.replace("{query}", &url_encode(query))
}

fn url_encode(s: &str) -> String {
    // 空格写成 +：搜索引擎都认，地址栏里也比 %20 好读
    crate::modules::codec::text::url_encode(s, false).replace("%20", "+")
}

fn browser_label(cfg: &WebSearchConfig) -> &str {
    if cfg.browser.is_empty() {
        "默认浏览器"
    } else {
        &cfg.browser
    }
}

/// 用指定浏览器打开；那个浏览器不在了（卸载、改名）就退回系统默认的，不能让回车没反应
fn open(url: &str, browser: &str) -> Result<(), String> {
    let run = |args: &[&str]| {
        std::process::Command::new("open")
            .args(args)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if !browser.is_empty() && run(&["-a", browser, url]) {
        return Ok(());
    }
    if run(&[url]) {
        Ok(())
    } else {
        Err(format!("打不开 {url}"))
    }
}

impl Module for Web {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "网页搜索"
    }

    fn search(&self, query: &Query, _m: &mut FuzzyMatcher, cfg: &AppConfig) -> Vec<Item> {
        let web = &cfg.web_search;
        let mut urls = HashMap::new();
        let mut items = Vec::new();
        if web.enabled {
            let text = query.text();
            if looks_like_url(text) {
                urls.insert("open".to_string(), text.to_string());
                items.push(Item {
                    id: format!("{ID}:open"),
                    title: "打开网址".into(),
                    subtitle: format!("{text} · 回车在{}里打开", browser_label(web)),
                    icon: "🌐".into(),
                    score: NAMED_SCORE,
                });
            }
            for (i, p) in plan(text, web).into_iter().enumerate() {
                // key 用引擎在列表里的位置：关键字可以留空、可以重复，位置不会
                let at = web.engines.iter().position(|e| std::ptr::eq(e, p.engine)).unwrap_or(i);
                let key = format!("{}:{at}", if p.named { "go" } else { "fb" });
                urls.insert(key.clone(), url_for(p.engine, &p.query));
                items.push(Item {
                    id: format!("{ID}:{key}"),
                    title: format!("用 {} 搜索「{}」", p.engine.name, p.query),
                    subtitle: format!("回车在{}里打开", browser_label(web)),
                    icon: "🔍".into(),
                    score: if p.named { NAMED_SCORE } else { FALLBACK_SCORE - i as u32 },
                });
            }
        }
        *LAST.lock().unwrap() = Some(urls);
        items
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        use tauri::Manager;
        let url = LAST
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(key).cloned())
            .ok_or("结果已过期，请重新输入")?;
        let browser = app.state::<crate::config::ConfigStore>().get().web_search.browser.clone();
        crate::window::hide_launcher(app);
        open(&url, &browser)
    }
}

// ---------------- 设置 ----------------

/// 设置页要的：当前配置 + 本机装了哪些浏览器
#[derive(Serialize)]
pub struct WebSettings {
    #[serde(flatten)]
    config: WebSearchConfig,
    /// 下拉里可选的浏览器（应用名）。当前选的那个即使没装也列着，免得一打开设置就被改掉
    browsers: Vec<String>,
}

const KNOWN_BROWSERS: &[&str] =
    &["Google Chrome", "Safari", "Microsoft Edge", "Firefox", "Arc", "Brave Browser", "Chromium"];

fn installed_browsers(current: &str) -> Vec<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let exists = |name: &str| {
        ["/Applications", "/System/Applications", &format!("{home}/Applications"), "/System/Volumes/Preboot/Cryptexes/App/System/Applications"]
            .iter()
            .any(|dir| std::path::Path::new(dir).join(format!("{name}.app")).exists())
    };
    let mut list: Vec<String> = KNOWN_BROWSERS.iter().filter(|b| exists(b)).map(|b| b.to_string()).collect();
    if !current.is_empty() && !list.iter().any(|b| b == current) {
        list.push(current.to_string());
    }
    list
}

#[tauri::command]
pub fn web_get_settings(store: State<'_, crate::config::ConfigStore>) -> WebSettings {
    let config = store.get().web_search.clone();
    WebSettings { browsers: installed_browsers(&config.browser), config }
}

#[derive(Deserialize)]
pub struct WebPatch {
    enabled: bool,
    fallback: bool,
    browser: String,
    engines: Vec<WebEngine>,
}

#[tauri::command]
pub fn web_set_settings(
    settings: WebPatch,
    store: State<'_, crate::config::ConfigStore>,
) -> Result<WebSettings, String> {
    let engines: Vec<WebEngine> = settings
        .engines
        .into_iter()
        .map(|e| WebEngine {
            keyword: e.keyword.trim().to_string(),
            name: e.name.trim().to_string(),
            url: e.url.trim().to_string(),
        })
        // 名字和网址都空的是刚点了「添加」还没填的那行，不存
        .filter(|e| !(e.name.is_empty() && e.url.is_empty()))
        .collect();
    if let Some(bad) = engines.iter().find(|e| !e.url.contains("{query}")) {
        return Err(format!("「{}」的网址里要有 {{query}}，它会被换成你输入的词", bad.name));
    }
    if let Some(bad) = engines.iter().find(|e| e.name.is_empty()) {
        return Err(format!("网址是 {} 的那一行还没起名字", bad.url));
    }
    store.update(|c| {
        c.web_search = WebSearchConfig {
            enabled: settings.enabled,
            fallback: settings.fallback,
            browser: settings.browser.trim().to_string(),
            engines,
        };
    })?;
    Ok(web_get_settings(store))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> WebSearchConfig {
        WebSearchConfig::default()
    }

    fn names(text: &str, cfg: &WebSearchConfig) -> Vec<(String, String, bool)> {
        plan(text, cfg).into_iter().map(|p| (p.engine.name.clone(), p.query, p.named)).collect()
    }

    /// 关键字和引擎名都能点名，大小写不论；点了名就只出这一条
    #[test]
    fn a_keyword_or_name_picks_the_engine() {
        let c = cfg();
        for text in ["g rust 生命周期", "G rust 生命周期", "google rust 生命周期", "Google   rust 生命周期"] {
            assert_eq!(names(text, &c), [("Google".to_string(), "rust 生命周期".to_string(), true)], "{text}");
        }
        assert_eq!(names("bing 天气", &c), [("Bing".to_string(), "天气".to_string(), true)]);
    }

    /// 没点名：最下面挂前两个引擎，搜的是整段输入
    #[test]
    fn anything_else_falls_back_to_the_first_engines() {
        let c = cfg();
        assert_eq!(
            names("rust 生命周期", &c),
            [
                ("Google".to_string(), "rust 生命周期".to_string(), false),
                ("Bing".to_string(), "rust 生命周期".to_string(), false),
            ]
        );
        // 只打了关键字、后面还没内容：这时它就是个普通的词
        assert!(names("g", &c).is_empty(), "一个字母不挂兜底");
        assert_eq!(names("gh", &c).len(), 2);
        assert_eq!(names("g ", &c).len(), 0);
    }

    #[test]
    fn fallback_can_be_turned_off_without_losing_keywords() {
        let c = WebSearchConfig { fallback: false, ..cfg() };
        assert!(names("rust 生命周期", &c).is_empty());
        assert_eq!(names("g rust", &c).len(), 1);
    }

    /// 网址模板里没有 {query} 的引擎用不了，不能给出一条回车没用的结果
    #[test]
    fn engines_without_a_query_slot_are_skipped() {
        let mut c = cfg();
        c.engines[0].url = "https://www.google.com/".into();
        assert!(names("g rust", &c).iter().all(|(n, _, _)| n != "Google"));
    }

    #[test]
    fn queries_are_encoded_into_the_url() {
        let c = cfg();
        assert_eq!(
            url_for(&c.engines[0], "a b&c=中"),
            "https://www.google.com/search?q=a+b%26c%3D%E4%B8%AD"
        );
    }

    /// 写明协议的才算网址；网址不再拿去搜
    #[test]
    fn only_explicit_urls_count_as_urls() {
        assert!(looks_like_url("https://example.com/a?b=1"));
        assert!(looks_like_url("HTTP://example.com"));
        for no in ["example.com", "https://", "https://a b", "v1.2.3", "main.rs"] {
            assert!(!looks_like_url(no), "{no}");
        }
        assert!(names("https://example.com/a", &cfg()).is_empty());
    }
}
