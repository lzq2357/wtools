//! 批量导入收藏：粘一份清单进来，一行一条，行尾可以带 `#标签`。

use super::store::{Kind, NewClip};
use super::{hash_of, ClipboardService};

/// 这一行是不是本机的一个文件 / 目录。
///
/// 只认**真的存在**的绝对路径（`~` 先展开）。光看长相不行——
/// `/usr/bin` 和 `a/b/c` 都像路径，但后者多半是个代码片段；
/// 存成文件却打不开，比存成文本更让人迷惑
fn looks_like_path(line: &str) -> bool {
    let p = match line.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
        None if line.starts_with('/') => line.to_string(),
        None => return false,
    };
    std::path::Path::new(&p).exists()
}

/// 导入清单里的一行：内容 + 这一行自己的标签
#[derive(Debug, Clone, PartialEq)]
pub struct ImportLine {
    pub content: String,
    pub tags: Vec<String>,
}

/// 把一段文本拆成要导入的行：去掉首尾空白，跳过空行、`#` 注释和自己重复的。
/// 跳过的计入 `ignored`。
///
/// **行尾的 `#标签` 是这一行自己的标签**：`int-website-pay #支付 #核心` 存的内容是
/// `int-website-pay`，带上「支付」「核心」两个标签。一份清单里各行标签不一样是常态，
/// 全靠上面那个统一的标签框就得拆成好几次导。
///
/// 只认**行尾连续**的那几个 `#xxx`：中间夹着内容的（`a #b c`）不算标签，
/// 否则 `#` 出现在正文里（URL 的锚点、SQL 注释）就会被吃掉。
/// 整行以 `#` 开头的仍然是注释行。
fn parse_lines(text: &str, ignored: &mut usize) -> Vec<ImportLine> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        // 空行和 # 注释跳过：手写的清单里这两样很常见
        if line.is_empty() || line.starts_with('#') {
            *ignored += 1;
            continue;
        }
        let (content, tags) = split_trailing_tags(line);
        if content.is_empty() {
            *ignored += 1;
            continue;
        }
        // 自己重复的只算一条（按内容算，标签不同不算两条）
        if seen.insert(content.clone()) {
            out.push(ImportLine { content, tags });
        } else {
            *ignored += 1;
        }
    }
    out
}

/// 切出行尾那串 `#标签`，返回（正文, 标签）
fn split_trailing_tags(line: &str) -> (String, Vec<String>) {
    let mut words: Vec<&str> = line.split_whitespace().collect();
    let mut tags: Vec<String> = Vec::new();
    while let Some(last) = words.last() {
        let Some(tag) = last.strip_prefix('#').map(str::trim) else { break };
        // `#` 后面得真有字，而且标签里不能带逗号（逗号是标签之间的分隔符）
        if tag.is_empty() || tag.contains(',') {
            break;
        }
        tags.push(tag.to_string());
        words.pop();
    }
    tags.reverse();
    tags.dedup();
    // 正文按原样取：不能用 words.join(" ")，那会把内容里的多个空格、制表符压没
    let content = match tags.len() {
        0 => line.to_string(),
        n => {
            let cut = line.len() - words_suffix_len(line, n);
            line[..cut].trim_end().to_string()
        }
    };
    (content, tags)
}

/// 行尾 n 个以空白分隔的词（含它们前面的空白）一共占多少字节
fn words_suffix_len(line: &str, n: usize) -> usize {
    let mut rest = line.trim_end();
    for _ in 0..n {
        rest = match rest.rsplit_once(char::is_whitespace) {
            Some((head, _)) => head.trim_end(),
            None => "",
        };
    }
    line.len() - rest.len()
}

/// 按行导入的结果。分清四种去向，用户才知道「这次到底进去了什么」
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct ImportResult {
    /// 新加进来的
    pub added: usize,
    /// 本来就有，这次补上了收藏或标签
    pub updated: usize,
    /// 本来就有，而且收藏和标签都齐了
    pub skipped: usize,
    /// 空行、注释、文件里自己重复的
    pub ignored: usize,
}

impl ClipboardService {
    /// 按行导入：一行一条，存进来、设为收藏、打上标签。
    ///
    /// 用来把手头现成的清单（服务 appId、常用 SQL、固定话术、常去的目录……）
    /// 一次性灌进收藏，而不是复制一条收藏一条。
    /// 每行可以在**行尾**带 `#标签`，和统一指定的那个标签合并。
    /// 看着像本机文件路径的行按**文件**存，打开时直接跳到访达里。
    ///
    /// **倒着插**：列表按 `used_at DESC, id DESC` 排，
    /// 而一次导入里这些记录的秒级时间戳是一样的，倒着插文件第一行才会排在最上面。
    pub fn import_lines(&self, text: &str, tag: Option<&str>, source: &str) -> ImportResult {
        let common = tag.map(str::trim).filter(|t| !t.is_empty());
        let mut result = ImportResult::default();
        let lines = parse_lines(text, &mut result.ignored);
        let mut store = self.store.lock().unwrap();
        for line in lines.iter().rev() {
            let body = &line.content;
            // 这一行要打的标签：统一的那个 + 行尾写的那些
            let mut want: Vec<String> = common.map(str::to_string).into_iter().collect();
            for t in &line.tags {
                if !want.contains(t) {
                    want.push(t.clone());
                }
            }
            let is_file = looks_like_path(body);
            let (kind, prefix, meta) =
                if is_file { (Kind::Files, "f", "1".to_string()) } else { (Kind::Text, "t", body.chars().count().to_string()) };
            let hash = hash_of(prefix, body.as_bytes());
            let existed = store.id_of_hash(&hash).ok().flatten();
            let id = match store.upsert(&NewClip {
                kind,
                content: body,
                hash: &hash,
                meta: &meta,
                source_app: Some(source),
                source_bundle: None,
            }) {
                Ok(id) => id,
                Err(e) => {
                    crate::log!("[clipboard] 导入失败 {body}: {e}");
                    result.ignored += 1;
                    continue;
                }
            };
            // 已经在库里、而且收藏和标签都齐了，就不用动它
            let before = store.get(id).ok().flatten();
            let was_ready = before
                .as_ref()
                .is_some_and(|c| c.favorite && want.iter().all(|t| c.tags.contains(t)));
            if existed.is_some() && was_ready {
                result.skipped += 1;
                continue;
            }
            let _ = store.set_favorite(id, true);
            if !want.is_empty() {
                let mut tags = before.map(|c| c.tags).unwrap_or_default();
                for t in want {
                    if !tags.contains(&t) {
                        tags.push(t);
                    }
                }
                let _ = store.set_tags(id, &tags);
            }
            if existed.is_some() {
                result.updated += 1;
            } else {
                result.added += 1;
            }
        }
        result
    }
}

#[cfg(test)]
#[cfg(test)]
mod import_tests {
    use super::super::*;
    use super::*;

    fn svc(name: &str) -> Arc<ClipboardService> {
        let dir = std::env::temp_dir().join(format!("wtools-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        ClipboardService::open(dir, None).unwrap()
    }

    fn favorites(s: &ClipboardService) -> Vec<String> {
        s.store
            .lock()
            .unwrap()
            .list("", store::Filter::Favorite, None, 100, false, SearchScope::ALL)
            .unwrap()
            .into_iter()
            .map(|c| c.content)
            .collect()
    }

    /// 一行一条、自动收藏、打上标签；空行和 # 注释不算
    #[test]
    fn imports_one_favorite_per_line() {
        let s = svc("basic");
        let r = s.import_lines("alpha\n\n# 这是注释\nbeta\n  gamma  \n", Some("appid"), "导入");
        assert_eq!((r.added, r.updated, r.skipped, r.ignored), (3, 0, 0, 2));
        // 文件里的顺序 = 收藏页里的顺序（倒着插就是为了这个）
        assert_eq!(favorites(&s), ["alpha", "beta", "gamma"]);
        let tags = s.store.lock().unwrap().tags().unwrap();
        assert_eq!(tags, ["appid"]);
    }

    /// 同一份清单导两次不会出现重复条目
    #[test]
    fn importing_twice_changes_nothing() {
        let s = svc("twice");
        s.import_lines("alpha\nbeta\n", Some("appid"), "导入");
        let again = s.import_lines("alpha\nbeta\n", Some("appid"), "导入");
        assert_eq!((again.added, again.updated, again.skipped), (0, 0, 2));
        assert_eq!(favorites(&s), ["alpha", "beta"]);
    }

    /// 文件里自己写重了的，只进一条
    #[test]
    fn duplicate_lines_inside_the_file_collapse() {
        let s = svc("dup");
        let r = s.import_lines("alpha\nalpha\nbeta\n", None, "导入");
        assert_eq!((r.added, r.ignored), (2, 1));
        assert_eq!(favorites(&s), ["alpha", "beta"]);
    }

    /// 行尾的 #标签 归这一行自己；和统一指定的那个合并
    #[test]
    fn per_line_tags_come_from_the_end_of_the_line() {
        let s = svc("linetags");
        let r = s.import_lines("alpha #支付 #核心\nbeta #查询\ngamma\n", Some("appid"), "导入");
        assert_eq!(r.added, 3);
        let tags_of = |content: &str| -> Vec<String> {
            let mut store = s.store.lock().unwrap();
            let all = store.list("", store::Filter::Favorite, None, 50, false, SearchScope::ALL).unwrap();
            all.into_iter().find(|c| c.content == content).unwrap().tags
        };
        // 统一标签在前，行尾标签跟上
        assert_eq!(tags_of("alpha"), ["appid", "支付", "核心"]);
        assert_eq!(tags_of("beta"), ["appid", "查询"]);
        assert_eq!(tags_of("gamma"), ["appid"]);
        // 内容里不能把标签带进去
        assert_eq!(favorites(&s), ["alpha", "beta", "gamma"]);
    }

    /// `#` 只在行尾连续出现时才算标签——正文里的 # 不能被吃掉
    #[test]
    fn a_hash_inside_the_line_is_not_a_tag() {
        let s = svc("hashmid");
        s.import_lines("https://x.com/a#section #网址\nSELECT 1 -- #注释 里的井号\n", None, "导入");
        let list = favorites(&s);
        assert!(list.contains(&"https://x.com/a#section".to_string()), "锚点要留在内容里: {list:?}");
        assert!(
            list.iter().any(|c| c.starts_with("SELECT 1 -- #注释 里的井号")),
            "中间的 # 不是标签: {list:?}"
        );
    }

    /// 真实存在的路径按文件存，这样打开时能跳访达；长得像路径但不存在的仍是文本
    #[test]
    fn existing_paths_are_imported_as_files() {
        let s = svc("paths");
        let dir = std::env::temp_dir().join("wtools-import-path-test");
        std::fs::create_dir_all(&dir).unwrap();
        let text = format!("{}\n/no/such/place\na/b/c\n", dir.display());
        s.import_lines(&text, None, "导入");

        let mut store = s.store.lock().unwrap();
        let all = store.list("", store::Filter::Favorite, None, 50, false, SearchScope::ALL).unwrap();
        let kind_of = |content: &str| all.iter().find(|c| c.content == content).map(|c| c.kind);
        assert_eq!(kind_of(&dir.display().to_string()), Some(store::Kind::Files), "存在的路径该是文件");
        assert_eq!(kind_of("/no/such/place"), Some(store::Kind::Text), "不存在的只能当文本");
        assert_eq!(kind_of("a/b/c"), Some(store::Kind::Text), "相对路径不算");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 已经在剪贴板历史里、但还没收藏的，导入时补上收藏和标签，算「更新」
    #[test]
    fn existing_history_entry_gets_promoted() {
        let s = svc("promote");
        s.save(&pasteboard::Content::Text("alpha".into()), Some("Chrome"), None, 100, 0).unwrap();
        assert!(favorites(&s).is_empty(), "刚复制的还不是收藏");
        let r = s.import_lines("alpha\n", Some("appid"), "导入");
        assert_eq!((r.added, r.updated, r.skipped), (0, 1, 0));
        assert_eq!(favorites(&s), ["alpha"]);
    }
}
