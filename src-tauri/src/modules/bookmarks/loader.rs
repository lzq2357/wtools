//! 读取并解析 Chrome 的书签文件
//!
//! 登录 Google 账号后书签存在 `AccountBookmarks`（本地 `Bookmarks` 可能是空的），两个都要读。
//! 文件 mtime 变化时自动重新加载。

use super::Bookmark;
use std::path::PathBuf;
use std::sync::Mutex;

/// Chrome 用户数据目录
fn chrome_dirs() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    vec![PathBuf::from(home).join("Library/Application Support/Google/Chrome")]
}

const FILE_NAMES: [&str; 2] = ["Bookmarks", "AccountBookmarks"];

/// 所有 Profile 下存在的书签文件
pub fn bookmark_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in chrome_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            if !e.path().is_dir() {
                continue;
            }
            for name in FILE_NAMES {
                let f = e.path().join(name);
                if f.is_file() {
                    files.push(f);
                }
            }
        }
    }
    files
}

/// 书签文件的 mtime 指纹，用于判断缓存是否过期
fn stamp(files: &[PathBuf]) -> String {
    files
        .iter()
        .map(|f| {
            let m = std::fs::metadata(f)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis());
            format!("{}:{m}", f.display())
        })
        .collect::<Vec<_>>()
        .join("|")
}

/// 递归把一棵书签树拍平
fn flatten(node: &serde_json::Value, folder: &str, out: &mut Vec<Bookmark>) {
    let kind = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if kind == "url" {
        let url = node.get("url").and_then(|v| v.as_str()).unwrap_or("");
        if url.is_empty() {
            return;
        }
        let title = node.get("name").and_then(|v| v.as_str()).unwrap_or(url);
        let added = node
            .get("date_added")
            .and_then(|v| v.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| v.as_i64()))
            .unwrap_or(0);
        out.push(Bookmark::new(title.to_string(), url.to_string(), folder.to_string(), added));
        return;
    }
    let name = node.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let next = if kind == "folder" && !name.is_empty() {
        if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") }
    } else {
        folder.to_string()
    };
    if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for c in children {
            flatten(c, &next, out);
        }
    }
}

/// 解析一个书签文件
pub fn parse_file(data: &str) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let Ok(json) = serde_json::from_str::<serde_json::Value>(data) else { return out };
    if let Some(roots) = json.get("roots").and_then(|v| v.as_object()) {
        for root in roots.values() {
            flatten(root, "", &mut out);
        }
    }
    out
}

/// 读取全部书签（跨 Profile 按 URL 去重，新加的排前面）
pub fn load_all(files: &[PathBuf]) -> Vec<Bookmark> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<Bookmark> = Vec::new();
    for f in files {
        let Ok(data) = std::fs::read_to_string(f) else { continue };
        for bm in parse_file(&data) {
            if seen.insert(bm.url.clone()) {
                out.push(bm);
            }
        }
    }
    out.sort_by(|a, b| b.date_added.cmp(&a.date_added));
    out
}

/// 书签缓存：文件 mtime 变了才重新读
static CACHE: Mutex<Option<(String, Vec<Bookmark>)>> = Mutex::new(None);

/// 在缓存上直接做事，不把整个列表克隆出来（每次按键都会调用）
pub fn with_bookmarks<T>(f: impl FnOnce(&[Bookmark]) -> T) -> T {
    let files = bookmark_files();
    let now = stamp(&files);
    let mut guard = CACHE.lock().unwrap();
    if guard.as_ref().is_none_or(|(s, _)| *s != now) {
        *guard = Some((now, load_all(&files)));
    }
    f(guard.as_ref().map(|(_, v)| v.as_slice()).unwrap_or(&[]))
}
