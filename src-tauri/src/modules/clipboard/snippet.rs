//! 收藏里的「模板」：粘贴前把占位符换成当下的值。
//!
//! 只认下面这几个名字，别的花括号原样留着——收藏里常有 JSON、代码，
//! 不能见到 `{` 就动手。而且只有记录上明确开了「模板」才会走到这里，
//! 随手标星的一段代码里碰巧有 `{date}` 不会被改写。

/// 展开时用到的外部值。做成参数而不是在里面取，测试才好写
pub struct Vars {
    /// 形如 2026-12-13
    pub date: String,
    /// 形如 16:30
    pub time: String,
    /// 此刻系统剪贴板里的文本；不是文本就是空串
    pub clipboard: String,
}

pub struct Expanded {
    pub text: String,
    /// `{cursor}` 后面还有多少个字符：粘贴完要把光标往回挪这么多格。没写就是 0
    pub back: usize,
}

/// 说明文字和编辑框的提示都从这里来，和实现保持一份
pub const PLACEHOLDERS: &[(&str, &str)] = &[
    ("{date}", "今天的日期，如 2026-12-13"),
    ("{time}", "现在的时间，如 16:30"),
    ("{datetime}", "日期和时间"),
    ("{clipboard}", "此刻剪贴板里的文本"),
    ("{cursor}", "粘贴后光标停在这里"),
];

pub fn uses_clipboard(text: &str) -> bool {
    text.contains("{clipboard}")
}

pub fn expand(text: &str, vars: &Vars) -> Expanded {
    let mut out = String::with_capacity(text.len());
    // 光标位置记的是输出里的字节下标；只认第一个，后面再出现的直接去掉
    let mut cursor: Option<usize> = None;
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let name = tail[1..].find('}').map(|close| &tail[1..1 + close]);
        let value = match name {
            Some("date") => Some(vars.date.clone()),
            Some("time") => Some(vars.time.clone()),
            Some("datetime") => Some(format!("{} {}", vars.date, vars.time)),
            Some("clipboard") => Some(vars.clipboard.clone()),
            Some("cursor") => {
                cursor.get_or_insert(out.len());
                Some(String::new())
            }
            _ => None,
        };
        match (value, name) {
            (Some(v), Some(n)) => {
                out.push_str(&v);
                rest = &tail[n.len() + 2..];
            }
            // 不认识的：这个 `{` 原样输出，从它后面接着找
            _ => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    // 按字符数算回退格数。组合 emoji 这类一个字形多个码点的会多退几格，
    // 模板里光标后面放这种东西的情况太少，不值得为它拉一个分词库
    let back = cursor.map_or(0, |at| out[at..].chars().count());
    Expanded { text: out, back }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> Vars {
        Vars { date: "2026-12-13".into(), time: "16:30".into(), clipboard: "剪贴板".into() }
    }

    #[test]
    fn known_placeholders_are_replaced() {
        let e = expand("日报 {date} {time}｜{datetime}｜{clipboard}", &vars());
        assert_eq!(e.text, "日报 2026-12-13 16:30｜2026-12-13 16:30｜剪贴板");
        assert_eq!(e.back, 0);
    }

    /// JSON、代码里的花括号一个都不能动
    #[test]
    fn unknown_braces_are_left_alone() {
        for s in ["{\"a\": {\"b\": 1}}", "fn main() {}", "{name} 你好", "没闭合的 {date", "{}", "{ date }"] {
            assert_eq!(expand(s, &vars()).text, s);
        }
    }

    /// 不认识的花括号里面套着认识的，里面那个照样要换
    #[test]
    fn placeholders_inside_other_braces_still_expand() {
        assert_eq!(expand("{\"day\": \"{date}\"}", &vars()).text, "{\"day\": \"2026-12-13\"}");
    }

    #[test]
    fn cursor_is_removed_and_counted_in_characters() {
        let e = expand("SELECT * FROM {cursor} WHERE 日期 = '{date}';", &vars());
        assert_eq!(e.text, "SELECT * FROM  WHERE 日期 = '2026-12-13';");
        assert_eq!(e.back, " WHERE 日期 = '2026-12-13';".chars().count());
    }

    #[test]
    fn only_the_first_cursor_counts() {
        let e = expand("a{cursor}b{cursor}c", &vars());
        assert_eq!(e.text, "abc");
        assert_eq!(e.back, 2);
    }

    /// 剪贴板内容里自己带着占位符，不能被再展开一轮
    #[test]
    fn substituted_values_are_not_expanded_again() {
        let v = Vars { clipboard: "{date}{cursor}".into(), ..vars() };
        let e = expand("[{clipboard}]", &v);
        assert_eq!(e.text, "[{date}{cursor}]");
        assert_eq!(e.back, 0);
    }
}
