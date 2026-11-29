//! 书签搜索：直接在搜索框里乱序 / 模糊 / 拼音搜索 Chrome 书签，回车用默认浏览器打开
//!
//! 查询语法：空格 = AND（顺序随意，每个词都要命中），`/` = OR（词内备选任一命中即可）。
//! 例：`github/gitlab 文档` → （github 或 gitlab）且 文档
//!
//! 数据来自本机 Chrome 各 Profile 的 `Bookmarks` 与 `AccountBookmarks`（登录账号后的书签
//! 存在后者，本地文件可能是空的），按 URL 去重；文件 mtime 变化时自动重新加载。
//! 可以把某些文件夹加入黑名单，该文件夹及其子文件夹下的书签不参与搜索。
//!
//! 逻辑自 ztools「书签搜索」(`bookmarks/bookmarks-loader.js`、`matcher.js`) 迁移。

use super::{Item, Module};
use crate::config::AppConfig;
use crate::matcher::{FuzzyMatcher, Query};
use pinyin::ToPinyin;
use serde::Serialize;
use std::collections::BTreeMap;
use tauri::AppHandle;

pub struct Bookmarks;

const ID: &str = "bm";

/// 没配置过时的默认条数
pub const DEFAULT_LIMIT: i32 = 40;

/// 命中得分放大到与应用 / 命令可比的量级
const SCALE: u32 = 8;

/// 配置里的条数换算成实际的截断长度（负数表示不限、0 表示不搜书签）
fn limit_of(limit: i32) -> usize {
    match limit {
        n if n < 0 => usize::MAX,
        n => n as usize,
    }
}

/// 文件夹是否被屏蔽（等于黑名单项，或是其子文件夹）
fn blocked(folder: &str, list: &[String]) -> bool {
    list.iter().any(|b| folder == b || folder.starts_with(&format!("{b}/")))
}

#[derive(Debug, Clone)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
    pub folder: String,
    pub date_added: i64,
    // 以下为小写 / 拼音缓存，匹配时直接用
    lower_title: String,
    lower_url: String,
    lower_folder: String,
    pinyin: String,
    pinyin_abbr: String,
}

impl Bookmark {
    fn new(title: String, url: String, folder: String, date_added: i64) -> Self {
        let (pinyin, pinyin_abbr) = pinyin_of(&title);
        Self {
            lower_title: title.to_lowercase(),
            lower_url: url.to_lowercase(),
            lower_folder: folder.to_lowercase(),
            pinyin,
            pinyin_abbr,
            title,
            url,
            folder,
            date_added,
        }
    }
}

/// 标题的全拼与首字母（没有中文时为空）
fn pinyin_of(text: &str) -> (String, String) {
    if !text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        return (String::new(), String::new());
    }
    let mut full = String::new();
    let mut abbr = String::new();
    for (c, py) in text.chars().zip(text.to_pinyin()) {
        match py {
            Some(p) => {
                full.push_str(p.plain());
                abbr.push(p.plain().as_bytes()[0] as char);
            }
            None => {
                let lower = c.to_lowercase().to_string();
                full.push_str(&lower);
                abbr.push_str(&lower);
            }
        }
    }
    (full, abbr)
}

mod loader;
mod matcher;

use loader::with_bookmarks;
use matcher::search_in;

// ---------------------------------------------------------------- 模块


impl Module for Bookmarks {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "书签"
    }

    fn search(&self, query: &Query, _m: &mut FuzzyMatcher, cfg: &AppConfig) -> Vec<Item> {
        let text = query.text();
        // 一个字的查询会把几乎所有书签捞出来，没有意义
        if text.chars().count() < 2 {
            return Vec::new();
        }
        let limit = limit_of(cfg.bookmarks.limit);
        // 关掉这一类、或条数配成 0，都是「不要书签结果」，连匹配都不用跑
        if !cfg.sources.bookmarks || limit == 0 {
            return Vec::new();
        }
        let black = &cfg.bookmarks.blacklist;
        with_bookmarks(|list| search_in(list, text, limit, black))
            .into_iter()
            .map(|(bm, score, via_folder)| {
                let mut subtitle = bm.url.clone();
                if !bm.folder.is_empty() {
                    subtitle = format!("{} · {subtitle}", bm.folder);
                }
                if via_folder {
                    subtitle = format!("📁命中文件夹 · {subtitle}");
                }
                Item {
                    id: format!("{ID}:{}", bm.url),
                    title: bm.title.clone(),
                    subtitle,
                    icon: "🔖".into(),
                    score: (score * SCALE).min(900),
                }
            })
            .collect()
    }

    fn execute(&self, key: &str, _app: &AppHandle) -> Result<(), String> {
        if !(key.starts_with("http://") || key.starts_with("https://")) {
            return Err("只能打开 http(s) 书签".into());
        }
        let mut child = std::process::Command::new("open")
            .arg(key)
            .spawn()
            .map_err(|e| format!("打开书签失败: {e}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// 设置页用：一个文件夹及其书签数
#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    /// 完整路径，如 `书签栏/工作/文档`，也是黑名单里存的那个值
    pub path: String,
    /// 直接放在这个文件夹里的书签数（不含子文件夹）
    pub count: usize,
    /// 连子文件夹一起算的书签数——屏蔽它影响的就是这么多
    pub total: usize,
    /// 自己就在黑名单里
    pub blocked: bool,
    /// 父文件夹被屏蔽，因此也不参与搜索
    pub inherited: bool,
}

/// 把「直接含书签的文件夹 → 条数」补成完整的文件夹树。
///
/// 书签本身只记它所在的那一层，所以中间层级（自己不直接放书签、只用来分类的那些）
/// 根本不会出现在统计里——设置页按树展示就会缺一截，而且那种文件夹恰恰是
/// 最该整个屏蔽掉的。这里把每一级祖先都补出来，并算上含子文件夹的总数。
fn with_ancestors(counts: BTreeMap<String, usize>) -> BTreeMap<String, (usize, usize)> {
    let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (path, count) in &counts {
        // 自己：直接条数 + 总数
        let e = out.entry(path.clone()).or_insert((0, 0));
        e.0 += count;
        e.1 += count;
        // 每一级祖先：只加总数
        let mut parent = path.as_str();
        while let Some((head, _)) = parent.rsplit_once('/') {
            out.entry(head.to_string()).or_insert((0, 0)).1 += count;
            parent = head;
        }
    }
    out
}

pub mod commands {
    use super::*;
    use crate::config::ConfigStore;
    use tauri::State;

    /// 所有书签文件夹（含书签数）与当前屏蔽状态
    #[tauri::command]
    pub fn bookmarks_folders(store: State<'_, ConfigStore>) -> Vec<Folder> {
        let black = store.get().bookmarks.blacklist.clone();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        with_bookmarks(|list| {
            for bm in list {
                if bm.folder.is_empty() {
                    continue;
                }
                *counts.entry(bm.folder.clone()).or_default() += 1;
            }
        });
        // 按路径排序返回：前端据此直接拼出树，父一定排在子前面
        with_ancestors(counts)
            .into_iter()
            .map(|(path, (count, total))| {
                let lower = path.to_lowercase();
                let explicit = black.contains(&lower);
                Folder {
                    path,
                    count,
                    total,
                    blocked: explicit,
                    inherited: !explicit && blocked(&lower, &black),
                }
            })
            .collect()
    }

    /// 更新黑名单（立即生效并落盘）
    #[tauri::command]
    pub fn bookmarks_set_blacklist(list: Vec<String>, store: State<'_, ConfigStore>) -> Result<(), String> {
        let list: Vec<String> = list.into_iter().map(|s| s.to_lowercase()).collect();
        store.update(|c| c.bookmarks.blacklist = list)
    }

    /// 当前的结果条数上限（设置页显示）
    #[tauri::command]
    pub fn bookmarks_limit(store: State<'_, ConfigStore>) -> i32 {
        store.get().bookmarks.limit
    }

    /// 更新结果条数上限（立即生效并落盘）
    #[tauri::command]
    pub fn bookmarks_set_limit(limit: i32, store: State<'_, ConfigStore>) -> Result<(), String> {
        store.update(|c| c.bookmarks.limit = limit)
    }

    /// 书签总数（设置页显示，顺便能看出有没有读到）
    #[tauri::command]
    pub fn bookmarks_count() -> usize {
        with_bookmarks(<[Bookmark]>::len)
    }
}

#[cfg(test)]
mod tests {
    use super::loader::{bookmark_files, load_all, parse_file};
    use super::*;

    const SAMPLE: &str = r#"{
      "roots": {
        "bookmark_bar": {
          "type": "folder", "name": "书签栏",
          "children": [
            { "type": "url", "name": "GitHub Blog", "url": "https://github.blog/", "date_added": "13300000000000000" },
            { "type": "folder", "name": "工作", "children": [
              { "type": "url", "name": "日志监控", "url": "https://log.example.com/", "date_added": "13300000000000001" },
              { "type": "url", "name": "Vue.js 官方文档", "url": "https://cn.vuejs.org/", "date_added": "13300000000000002" }
            ]}
          ]
        },
        "other": { "type": "folder", "name": "其他书签", "children": [
          { "type": "url", "name": "GitLab", "url": "https://gitlab.com/", "date_added": "1" }
        ]}
      }
    }"#;

    fn sample() -> Vec<Bookmark> {
        parse_file(SAMPLE)
    }

    #[test]
    fn parses_tree_with_folder_paths() {
        let list = sample();
        assert_eq!(list.len(), 4);
        let log = list.iter().find(|b| b.title == "日志监控").unwrap();
        assert_eq!(log.folder, "书签栏/工作");
        let gitlab = list.iter().find(|b| b.title == "GitLab").unwrap();
        assert_eq!(gitlab.folder, "其他书签");
    }

    #[test]
    fn and_is_order_free() {
        let list = sample();
        let hits = search_in(&list, "文档 vue", 10, &[]);
        assert_eq!(hits[0].0.title, "Vue.js 官方文档");
        // 两个词都要命中
        assert!(search_in(&list, "vue 不存在的词", 10, &[]).is_empty());
    }

    #[test]
    fn slash_is_or() {
        let list = sample();
        let hits = search_in(&list, "github/gitlab", 10, &[]);
        assert_eq!(hits.len(), 2);
    }

    #[test]
    fn fuzzy_and_pinyin() {
        let list = sample();
        // 子序列：ghb → GitHub Blog
        assert_eq!(search_in(&list, "ghb", 10, &[])[0].0.title, "GitHub Blog");
        // 全拼与首字母
        assert_eq!(search_in(&list, "rizhi", 10, &[])[0].0.title, "日志监控");
        assert_eq!(search_in(&list, "rzjk", 10, &[])[0].0.title, "日志监控");
    }

    #[test]
    fn folder_hit_is_marked() {
        let list = sample();
        let hits = search_in(&list, "工作", 10, &[]);
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|(_, _, via)| *via));
    }

    #[test]
    fn blacklist_blocks_subfolders() {
        let black = vec!["书签栏/工作".to_string()];
        assert!(blocked("书签栏/工作", &black));
        assert!(blocked("书签栏/工作/子目录", &black));
        assert!(!blocked("书签栏/工作狂", &black));
        assert!(!blocked("书签栏", &black));
    }

    /// 只作为中间层级的文件夹（自己不直接放书签）也要出现在树里，
    /// 并且带上「含子文件夹一共多少条」——屏蔽它影响的就是这个数
    #[test]
    fn folder_tree_fills_in_missing_ancestors() {
        let mut counts = BTreeMap::new();
        counts.insert("书签栏/工作/文档".to_string(), 3);
        counts.insert("书签栏/工作/工具".to_string(), 2);
        counts.insert("书签栏/日常".to_string(), 5);
        let tree = with_ancestors(counts);
        let paths: Vec<&str> = tree.keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            ["书签栏", "书签栏/工作", "书签栏/工作/工具", "书签栏/工作/文档", "书签栏/日常"],
            "中间层级「书签栏/工作」和根「书签栏」都要补出来"
        );
        // (直接条数, 含子文件夹的总数)
        assert_eq!(tree["书签栏"], (0, 10));
        assert_eq!(tree["书签栏/工作"], (0, 5));
        assert_eq!(tree["书签栏/工作/文档"], (3, 3));
        assert_eq!(tree["书签栏/日常"], (5, 5));
    }

    /// 配置里的条数怎么变成截断长度：负数不限、0 不搜、正数照搬
    #[test]
    fn limit_config_maps_to_truncation() {
        assert_eq!(limit_of(-1), usize::MAX);
        assert_eq!(limit_of(0), 0);
        assert_eq!(limit_of(5), 5);
    }

    #[test]
    #[ignore = "读取本机真实 Chrome 书签"]
    fn real_bookmarks() {
        let files = bookmark_files();
        println!("书签文件 {} 个: {files:?}", files.len());
        let list = load_all(&files);
        println!("书签 {} 条", list.len());
        for (bm, score, via) in search_in(&list, "github", 5, &[]) {
            println!("  {score} {} {} folder={} via_folder={via}", bm.title, bm.url, bm.folder);
        }
    }
}
