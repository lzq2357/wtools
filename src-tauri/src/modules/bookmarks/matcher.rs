//! 乱序 / 模糊 / 拼音匹配与打分
//!
//! 空格 = AND（顺序随意，每个词都要命中），词内 `/` = OR（任一命中即可）。

use super::{blocked, Bookmark};

/// 子序列匹配：命中越连续、起点越靠前分越高；0 表示没命中
fn subsequence_score(needle: &str, haystack: &str) -> u32 {
    let n: Vec<char> = needle.chars().collect();
    if n.len() < 2 {
        return 0;
    }
    let h: Vec<char> = haystack.chars().collect();
    let (mut hi, mut first, mut gaps, mut last) = (0usize, None::<usize>, 0usize, None::<usize>);
    for c in n {
        let Some(off) = h[hi..].iter().position(|x| *x == c) else { return 0 };
        let idx = hi + off;
        first.get_or_insert(idx);
        if let Some(l) = last {
            gaps += idx - l - 1;
        }
        last = Some(idx);
        hi = idx + 1;
    }
    30u32.saturating_sub(gaps as u32).saturating_sub(first.unwrap_or(0) as u32 / 3).max(1)
}

/// 单个词对单条书签的命中：(得分, 是否只靠文件夹命中)
fn token_hit(token: &str, bm: &Bookmark) -> (u32, bool) {
    if let Some(i) = bm.lower_title.find(token) {
        let i = i.min(50) as u32;
        return (100 - i + if i == 0 { 20 } else { 0 }, false);
    }
    let ascii = token.is_ascii();
    if ascii {
        if !bm.pinyin.is_empty() && bm.pinyin.contains(token) {
            return (70, false);
        }
        if token.len() >= 2 && !bm.pinyin_abbr.is_empty() && bm.pinyin_abbr.contains(token) {
            return (65, false);
        }
    }
    if bm.lower_folder.contains(token) {
        return (60, true);
    }
    if let Some(i) = bm.lower_url.find(token) {
        return (50 - (i as u32 / 4).min(30), false);
    }
    // 中文按字散落命中太宽松，只认连续子串
    if !ascii {
        return (0, false);
    }
    (subsequence_score(token, &bm.lower_title), false)
}

/// 搜索：空格分词取 AND，词内 `/` 取 OR。返回 (书签, 得分, 是否只靠文件夹命中)。
/// `black` 里的文件夹（含子文件夹）不参与
pub fn search_in(
    list: &[Bookmark],
    query: &str,
    limit: usize,
    black: &[String],
) -> Vec<(Bookmark, u32, bool)> {
    let lower = query.trim().to_lowercase();
    let groups: Vec<Vec<&str>> = lower
        .split_whitespace()
        .map(|t| t.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>())
        .filter(|g: &Vec<&str>| !g.is_empty())
        .collect();
    if groups.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(Bookmark, u32, bool)> = Vec::new();
    for bm in list {
        if blocked(&bm.lower_folder, black) {
            continue;
        }
        let mut total = 0u32;
        let mut via_folder = false;
        let mut miss = false;
        for group in &groups {
            let (best, folder) = group
                .iter()
                .map(|alt| token_hit(alt, bm))
                .max_by_key(|(s, _)| *s)
                .unwrap_or((0, false));
            if best == 0 {
                miss = true;
                break;
            }
            total += best;
            via_folder |= folder;
        }
        if !miss {
            scored.push((bm.clone(), total, via_folder));
        }
    }
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.date_added.cmp(&a.0.date_added)));
    scored.truncate(limit);
    scored
}
