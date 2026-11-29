//! 剪贴板在搜索框里的入口：命令、主搜索框里的历史条目、回车时做什么。
//! 收藏模块（`modules::favorites`）也用这里的条目样式和拼音兜底。

use super::store::{Clip, Filter, Kind};
use super::{service, ClipboardService, VIEW};
use crate::config::AppConfig;
use crate::matcher::{FuzzyMatcher, Query};
use crate::modules::{CommandDef, Item, Module};
use crate::window;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

pub struct ClipboardModule;

/// 「只看收藏」这个筛选条件。收藏模块要用，但 `Filter` 不对外公开
pub(crate) fn favorites_filter() -> Filter {
    Filter::Favorite
}

/// 拼音兜底时最多看多少条：再多就不是「找东西」而是翻库了，也拖慢按键
pub(super) const PINYIN_SCAN: u32 = 800;

/// 拿去算拼音的文本长度上限。整段日志算拼音既慢又没意义——
/// 要找的词总在开头那一截（标题、第一行）
const PINYIN_CHARS: usize = 60;

/// 像不像拼音 / 英文缩写：纯 ASCII 字母。
///
/// 只有这种输入才值得走拼音那条贵一点的路——中文输入 SQL 那关就该命中
pub(super) fn looks_like_pinyin(query: &str) -> bool {
    let q = query.trim();
    !q.is_empty() && q.chars().all(|c| c.is_ascii_alphabetic())
}

/// 用主程序那套拼音模糊匹配排个序。匹配对象是「内容开头 + 标签 + 来源应用」
pub(super) fn pinyin_rank(query: &str, pool: Vec<Clip>, limit: usize) -> Vec<Clip> {
    use crate::matcher::{FuzzyMatcher, Haystack, Query};
    let q = Query::new(query);
    let mut m = FuzzyMatcher::new();
    let mut scored: Vec<(u32, Clip)> = pool
        .into_iter()
        .filter_map(|c| {
            let head: String = c.content.chars().take(PINYIN_CHARS).collect();
            // 起了名字的，名字也算进去——「rb」该能找到叫「日报」的那条
            let name = Some(c.name.as_str()).filter(|n| !n.is_empty());
            let keywords: Vec<&str> =
                c.tags.iter().map(String::as_str).chain(c.source_app.as_deref()).chain(name).collect();
            let score = m.score(&q, &Haystack::new(&head, &keywords))?;
            Some((score, c))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.truncate(limit);
    scored.into_iter().map(|(_, c)| c).collect()
}

/// 主搜索框里，剪贴板 / 收藏各最多给几条。
/// 它们是「顺带捞一把」，不该把功能入口和应用挤下去
pub(crate) const SEARCH_HITS: u32 = 5;

/// 这类结果的基准分：低于命令和应用的精确匹配，高于模糊命中的尾巴
pub(crate) const SEARCH_SCORE: u32 = 600;

/// 一条记录在主搜索框里长什么样。`kind` 决定回车时是粘贴还是跳访达
pub(crate) fn search_item(module: &str, c: &Clip, i: usize, favorite: bool) -> Item {
    let body: String = match c.kind {
        Kind::Image => format!("图片 {}", c.meta),
        _ => c.content.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect(),
    };
    // 起了名字就拿名字当标题，内容退到副标题里当预览
    let (title, preview) = if c.name.is_empty() {
        (body, String::new())
    } else {
        (c.name.clone(), format!(" · {}", body.chars().take(40).collect::<String>()))
    };
    let what = if favorite { "收藏" } else { "剪贴板" };
    let how = if c.kind == Kind::Files { "回车在访达中显示" } else { "回车粘贴" };
    let tags = c.tags.iter().map(|t| format!(" #{t}")).collect::<String>();
    Item {
        id: format!("{module}:use:{}", c.id),
        title,
        subtitle: format!("{what}{tags}{preview} · {how}"),
        icon: match c.kind {
            Kind::Files => "📁".into(),
            Kind::Image => "🖼".into(),
            _ if favorite => "⭐".into(),
            _ => "📋".into(),
        },
        score: SEARCH_SCORE - i as u32,
    }
}

/// 回车：文件跳访达，其余粘贴到刚才那个应用里
pub(crate) fn use_clip(app: &AppHandle, id: i64) -> Result<(), String> {
    let svc = app.state::<Arc<ClipboardService>>();
    let clip = svc.get(id)?;
    if clip.kind == Kind::Files {
        return crate::mac::reveal(clip.content.lines().next().unwrap_or_default());
    }
    let (content, back) = svc.render(&clip)?;
    let _ = svc.store.lock().unwrap().touch(id);
    svc.deliver_at(app, vec![content], true, back)
}

/// 命令 ID 里的 `use:<id>`
pub(crate) fn parse_use(key: &str) -> Option<i64> {
    key.strip_prefix("use:")?.parse().ok()
}

impl Module for ClipboardModule {
    fn id(&self) -> &'static str {
        "clipboard"
    }
    fn name(&self) -> &'static str {
        "剪贴板"
    }
    fn commands(&self) -> Vec<CommandDef> {
        vec![CommandDef {
            key: "open",
            title: "剪贴板历史",
            subtitle: "浏览、搜索并粘贴复制过的内容",
            icon: "📋",
            keywords: &["clipboard", "history", "粘贴板", "复制历史"],
            view: Some(VIEW),
            hidden: false,
        }]
    }
    /// 开了「剪贴板」这个来源，历史内容才进主搜索框。
    /// 默认是关的——历史条目多、噪音大，愿意的人自己开
    fn search(&self, query: &Query, _m: &mut FuzzyMatcher, cfg: &AppConfig) -> Vec<Item> {
        if !cfg.sources.clipboard || query.text().chars().count() < 2 {
            return Vec::new();
        }
        let Some(svc) = service() else { return Vec::new() };
        let hits = svc
            .search_clips(
                query.text(),
                Filter::All,
                None,
                SEARCH_HITS,
                cfg.favorites.hide_in_history,
                cfg.clipboard.search_scope,
            )
            .unwrap_or_default();
        hits.iter().enumerate().map(|(i, c)| search_item("clipboard", c, i, false)).collect()
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        if let Some(id) = parse_use(key) {
            return use_clip(app, id);
        }
        window::show_launcher(app, VIEW);
        Ok(())
    }
}

#[cfg(test)]
#[cfg(test)]
mod search_tests {
    use super::*;

    fn clip(id: i64, content: &str, tags: &[&str]) -> Clip {
        Clip {
            id,
            kind: Kind::Text,
            content: content.into(),
            meta: String::new(),
            source_app: None,
            favorite: !tags.is_empty(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            used_at: id,
            has_ocr: false,
            name: String::new(),
            template: false,
        }
    }

    /// 什么样的输入才值得去跑拼音那条路：纯 ASCII 字母才是拼音 / 缩写
    #[test]
    fn only_ascii_queries_take_the_pinyin_path() {
        assert!(looks_like_pinyin("shujuku"));
        assert!(looks_like_pinyin("sjk"));
        assert!(!looks_like_pinyin("数据库"), "中文走 SQL 那条就够了");
        assert!(!looks_like_pinyin(""));
        assert!(!looks_like_pinyin("v1.2"), "带数字和点的不像拼音");
    }

    /// 拼音筛选：全拼、首字母都能命中内容和标签，不相干的筛掉
    #[test]
    fn pinyin_matches_content_and_tags() {
        let pool = vec![
            clip(3, "select * from orders", &["数据库"]),
            clip(2, "明天去公司开会", &[]),
            clip(1, "unrelated english text", &[]),
        ];
        let names = |q: &str| -> Vec<i64> {
            pinyin_rank(q, pool.clone(), 10).into_iter().map(|c| c.id).collect()
        };
        // 标签「数据库」的全拼和首字母
        assert_eq!(names("shujuku"), [3]);
        assert_eq!(names("sjk"), [3]);
        // 内容本身的拼音
        assert_eq!(names("gongsi"), [2]);
        // 八竿子打不着的
        assert!(names("zzzz").is_empty());
    }

    /// 长文本只拿开头那截去算拼音：既是性能考虑，也避免整段日志里凑出匹配
    #[test]
    fn only_the_head_of_a_long_text_is_matched() {
        let long = format!("{}公司", "x".repeat(PINYIN_CHARS + 10));
        let pool = vec![clip(1, &long, &[])];
        assert!(pinyin_rank("gongsi", pool, 10).is_empty(), "超出截断长度的不该命中");
    }
}
