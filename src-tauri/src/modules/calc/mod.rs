//! 快速计算器：在搜索框里直接算，结果就是第一条，回车复制
//!
//! 面向的是「手边随手要算一下」：`1920*0.8`、`1024*1024`、`0xff & 0x0f`、
//! `(3200-1500)/12`。所以**宁可不出结果，也不能算错或乱出结果**——搜索框每敲一个键
//! 都会走这里，`2026-11-24`、`v1.2.3`、`192.168.1.1` 这些长得像算式的东西必须认出来放过。
//!
//! 支持：`+ - * / %`（`×` `÷` 同义）、`**` 乘方、括号、位运算 `& | ^ ~ << >>`、
//! 十六/八/二进制字面量、`sqrt abs round floor ceil min max` 这几个函数。

use crate::config::AppConfig;
use crate::matcher::{FuzzyMatcher, Query};
use crate::modules::clipboard::pasteboard::Content;
use crate::modules::clipboard::ClipboardService;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

use super::{CommandDef, Item, Module};

pub struct Calc;

const ID: &str = "calc";

/// 算出来的结果排在普通搜索结果前面——你输的就是个算式，想看的就是答案
const SCORE: u32 = 9_800;

/// 上一次算出的结果，回车时复制
static LAST: Mutex<Option<String>> = Mutex::new(None);

// ---------------- 求值 ----------------

/// 一次计算的结果
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// 数值
    pub value: f64,
    /// 用户看到的那串数字（整数带千分位）
    pub text: String,
    /// 表达式里出现过十六/二进制或位运算——那多半是在跟二进制打交道，顺手把进制也给出来
    pub bases: Option<String>,
}

/// 词法单元
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    /// 函数名
    Name(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
}

/// 把一段文本切成词法单元。认不出来的字符直接判定「这不是算式」
fn lex(src: &str, commas_group_digits: bool) -> Option<(Vec<Tok>, bool)> {
    let cs: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    // 见过进制字面量或位运算：结果顺带给出十六进制
    let mut binary_flavored = false;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() || c == '_' {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let (tok, next, radix) = lex_number(&cs, i, commas_group_digits)?;
            binary_flavored |= radix;
            out.push(tok);
            i = next;
            continue;
        }
        if c.is_alphabetic() {
            let start = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            out.push(Tok::Name(cs[start..i].iter().collect::<String>().to_lowercase()));
            continue;
        }
        let two: String = cs[i..cs.len().min(i + 2)].iter().collect();
        let op = match two.as_str() {
            "**" => Some("**"),
            "<<" => Some("<<"),
            ">>" => Some(">>"),
            _ => None,
        };
        if let Some(op) = op {
            binary_flavored |= op != "**";
            out.push(Tok::Op(op));
            i += 2;
            continue;
        }
        let one = match c {
            '+' => Some("+"),
            '-' | '−' => Some("-"),
            '*' | '×' => Some("*"),
            '/' | '÷' => Some("/"),
            '%' => Some("%"),
            '&' => Some("&"),
            '|' => Some("|"),
            '^' => Some("^"),
            '~' => Some("~"),
            _ => None,
        };
        if let Some(op) = one {
            binary_flavored |= matches!(op, "&" | "|" | "^" | "~");
            out.push(Tok::Op(op));
            i += 1;
            continue;
        }
        match c {
            '(' | '（' => out.push(Tok::LParen),
            ')' | '）' => out.push(Tok::RParen),
            ',' | '，' => out.push(Tok::Comma),
            // 别的字符一律当「这不是算式」
            _ => return None,
        }
        i += 1;
    }
    Some((out, binary_flavored))
}

/// 读一个数：十进制（可带小数、科学计数）或 `0x` / `0o` / `0b` 字面量。
/// 返回 (词法单元, 下一个位置, 是不是进制字面量)
fn lex_number(cs: &[char], start: usize, commas_group_digits: bool) -> Option<(Tok, usize, bool)> {
    let mut i = start;
    if cs[i] == '0' && i + 1 < cs.len() {
        let radix = match cs[i + 1].to_ascii_lowercase() {
            'x' => Some(16),
            'o' => Some(8),
            'b' => Some(2),
            _ => None,
        };
        if let Some(radix) = radix {
            i += 2;
            let s: String = cs[i..].iter().take_while(|c| c.is_digit(radix) || **c == '_').collect();
            let digits: String = s.chars().filter(|c| *c != '_').collect();
            if digits.is_empty() {
                return None;
            }
            let v = u64::from_str_radix(&digits, radix).ok()?;
            return Some((Tok::Num(v as f64), i + s.chars().count(), true));
        }
    }
    let mut text = String::new();
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_digit() {
            text.push(c);
            i += 1;
        } else if c == '_' {
            i += 1;
        } else if (c == ',' || c == '，') && commas_group_digits && thousands_here(cs, i) {
            // 1,234,567 这种从别处抄来的数字；只在「逗号后面正好三位数字」时算千分位
            i += 1;
        } else if c == '.' && cs.get(i + 1).is_some_and(char::is_ascii_digit) && !text.contains('.') {
            text.push(c);
            i += 1;
        } else if (c == 'e' || c == 'E')
            && !text.is_empty()
            && cs.get(i + 1).is_some_and(|n| n.is_ascii_digit() || *n == '-' || *n == '+')
        {
            text.push('e');
            i += 1;
            if matches!(cs.get(i), Some('-') | Some('+')) {
                text.push(cs[i]);
                i += 1;
            }
        } else {
            break;
        }
    }
    text.parse::<f64>().ok().map(|v| (Tok::Num(v), i, false))
}

/// 这个逗号是千分位吗：后面正好跟三位数字，再后面不是数字
fn thousands_here(cs: &[char], comma: usize) -> bool {
    let rest = &cs[comma + 1..];
    rest.len() >= 3
        && rest[..3].iter().all(char::is_ascii_digit)
        && !rest.get(3).is_some_and(char::is_ascii_digit)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn eat_op(&mut self, ops: &[&str]) -> Option<&'static str> {
        match self.peek() {
            Some(Tok::Op(o)) if ops.contains(o) => {
                let o = *o;
                self.pos += 1;
                Some(o)
            }
            _ => None,
        }
    }

    /// 从低到高：`|` → `^` → `&` → 移位 → 加减 → 乘除取模 → 一元 → 乘方 → 原子
    fn expr(&mut self) -> Option<f64> {
        self.binary(0)
    }

    fn binary(&mut self, level: usize) -> Option<f64> {
        const LEVELS: [&[&str]; 6] =
            [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*", "/", "%"]];
        if level >= LEVELS.len() {
            return self.unary();
        }
        let mut lhs = self.binary(level + 1)?;
        while let Some(op) = self.eat_op(LEVELS[level]) {
            let rhs = self.binary(level + 1)?;
            lhs = apply(op, lhs, rhs)?;
        }
        Some(lhs)
    }

    fn unary(&mut self) -> Option<f64> {
        if let Some(op) = self.eat_op(&["-", "+", "~"]) {
            let v = self.unary()?;
            return match op {
                "-" => Some(-v),
                "+" => Some(v),
                _ => int_of(v).map(|i| !i as f64),
            };
        }
        self.power()
    }

    /// 乘方右结合：2**3**2 = 2**(3**2)
    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if self.eat_op(&["**"]).is_some() {
            // 右边允许带符号：2**-1
            let exp = self.unary()?;
            return finite(base.powf(exp));
        }
        Some(base)
    }

    fn atom(&mut self) -> Option<f64> {
        match self.peek().cloned() {
            Some(Tok::Num(v)) => {
                self.pos += 1;
                Some(v)
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let v = self.expr()?;
                matches!(self.peek(), Some(Tok::RParen)).then(|| self.pos += 1)?;
                Some(v)
            }
            Some(Tok::Name(name)) => {
                self.pos += 1;
                matches!(self.peek(), Some(Tok::LParen)).then(|| self.pos += 1)?;
                let mut args = vec![self.expr()?];
                while matches!(self.peek(), Some(Tok::Comma)) {
                    self.pos += 1;
                    args.push(self.expr()?);
                }
                matches!(self.peek(), Some(Tok::RParen)).then(|| self.pos += 1)?;
                call(&name, &args)
            }
            _ => None,
        }
    }
}

/// 位运算要求两边都是整数；小数做位运算没有意义，直接判这不是算式
fn int_of(v: f64) -> Option<i64> {
    (v.fract() == 0.0 && v.abs() < 9e18).then_some(v as i64)
}

fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

fn apply(op: &str, a: f64, b: f64) -> Option<f64> {
    let int2 = |f: fn(i64, i64) -> i64| Some(f(int_of(a)?, int_of(b)?) as f64);
    match op {
        "+" => finite(a + b),
        "-" => finite(a - b),
        "*" => finite(a * b),
        // 除以 0 不给结果（而不是给个 inf）
        "/" => (b != 0.0).then(|| a / b).and_then(finite),
        "%" => (b != 0.0).then(|| a % b).and_then(finite),
        "&" => int2(|x, y| x & y),
        "|" => int2(|x, y| x | y),
        "^" => int2(|x, y| x ^ y),
        "<<" => int2(|x, y| x.wrapping_shl(y as u32)),
        ">>" => int2(|x, y| x.wrapping_shr(y as u32)),
        _ => None,
    }
}

fn call(name: &str, args: &[f64]) -> Option<f64> {
    let one = |f: fn(f64) -> f64| (args.len() == 1).then(|| f(args[0])).and_then(finite);
    match name {
        "sqrt" => (args.len() == 1 && args[0] >= 0.0).then(|| args[0].sqrt()).and_then(finite),
        "abs" => one(f64::abs),
        "round" => one(f64::round),
        "floor" => one(f64::floor),
        "ceil" => one(f64::ceil),
        "min" => args.iter().copied().reduce(f64::min),
        "max" => args.iter().copied().reduce(f64::max),
        _ => None,
    }
}

/// 一眼就不是算式的东西，省得往下跑：
/// 日期（2026-11-24）、版本号 / IP（1.2.3）、纯数字、没有运算符的
fn plausible(src: &str) -> bool {
    let t = src.trim();
    // 最短的算式是 `~0`；超长的多半是粘进来的一段文本，别去啃它
    let len = t.chars().count();
    if len < 2 || len > 200 {
        return false;
    }
    // 必须有数字，也必须有运算符——「json」「1」都不该冒出结果
    if !t.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    // 全角的 × ÷ − 也算运算符：中文输入法下很容易打出来
    if !t.chars().any(|c| "+-*/%&|^~<>(（×÷−".contains(c)) {
        return false;
    }
    // 日期：`2026-11-24` / `2026/11/24` 是合法算式，但没人想算它。
    // 判据要收紧到「年份 + 两段一到两位」，否则 `10-2-3` 这种真算式会被误伤
    let parts: Vec<&str> = t.split(['-', '/']).collect();
    let digits = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit());
    if parts.len() == 3 && parts.iter().all(|p| digits(p)) {
        let year: u32 = parts[0].parse().unwrap_or(0);
        if parts[0].len() == 4 && (1900..3000).contains(&year) && parts[1..].iter().all(|p| p.len() <= 2) {
            return false;
        }
    }
    // 版本号 / IP：点分三段以上纯数字
    let dotted: Vec<&str> = t.split('.').collect();
    if dotted.len() >= 3 && dotted.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty()) {
        return false;
    }
    true
}

/// 算一段文本。不是算式（或算不出来）就返回 None
pub fn eval(src: &str) -> Option<Answer> {
    if !plausible(src) {
        return None;
    }
    // 逗号有两种身份：函数的参数分隔符、数字的千分位。
    // 同时支持就会在 `max(123,456)` 上翻车（到底是一个参数还是两个？），
    // 所以按「这段里有没有函数调用」二选一，规则简单也说得清
    let has_call = src.chars().zip(src.chars().skip(1)).any(|(a, b)| a.is_alphabetic() && (b == '(' || b == '（'));
    let (toks, binary_flavored) = lex(src, !has_call)?;
    if toks.is_empty() {
        return None;
    }
    let mut p = Parser { toks, pos: 0 };
    let value = p.expr()?;
    // 必须整段都吃掉：`1+2 abc` 不算
    if p.pos != p.toks.len() {
        return None;
    }
    let text = format_number(value);
    let bases = binary_flavored.then(|| hex_of(value)).flatten();
    Some(Answer { value, text, bases })
}

/// 整数带千分位；小数最多留 10 位且去掉末尾的 0
fn format_number(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return group(&format!("{}", v as i64));
    }
    let mut s = format!("{v:.10}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    // 1e20 这种格式化出来是一长串 0，交给 Rust 的默认显示
    if s.len() > 24 { format!("{v}") } else { s }
}

fn group(digits: &str) -> String {
    let (sign, body) = digits.strip_prefix('-').map_or(("", digits), |r| ("-", r));
    let mut out = String::new();
    for (i, c) in body.chars().enumerate() {
        if i > 0 && (body.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}")
}

/// 跟二进制打交道时顺手给出的十六进制（负数按补码）
fn hex_of(v: f64) -> Option<String> {
    let i = int_of(v)?;
    Some(if i < 0 { format!("0x{:X}", i as u64) } else { format!("0x{i:X}") })
}

// ---------------- 模块 ----------------

impl Module for Calc {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "计算器"
    }

    fn commands(&self) -> Vec<CommandDef> {
        Vec::new()
    }

    fn search(&self, query: &Query, _m: &mut FuzzyMatcher, _cfg: &AppConfig) -> Vec<Item> {
        let Some(a) = eval(query.text()) else { return Vec::new() };
        *LAST.lock().unwrap() = Some(a.text.clone());
        let subtitle = match &a.bases {
            Some(hex) => format!("{} · {hex} · 回车复制", query.text().trim()),
            None => format!("{} · 回车复制", query.text().trim()),
        };
        vec![Item {
            id: format!("{ID}:copy"),
            title: a.text,
            subtitle,
            icon: "🧮".into(),
            score: SCORE,
        }]
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "copy" => {
                let text = LAST.lock().unwrap().clone().ok_or("结果已过期，请重新输入算式")?;
                let svc = app.state::<Arc<ClipboardService>>();
                svc.record_text(app, &text, "计算器");
                svc.deliver(app, vec![Content::Text(text)], false)
            }
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(src: &str) -> Option<f64> {
        eval(src).map(|a| a.value)
    }
    fn t(src: &str) -> String {
        eval(src).expect("该算出结果").text
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(v("1+2*3"), Some(7.0));
        assert_eq!(v("(1+2)*3"), Some(9.0));
        assert_eq!(v("10-2-3"), Some(5.0), "减法左结合");
        assert_eq!(v("100/4/5"), Some(5.0));
        assert_eq!(v("7%3"), Some(1.0));
        assert_eq!(v("-3+1"), Some(-2.0));
        assert_eq!(v("2**3**2"), Some(512.0), "乘方右结合");
        assert_eq!(v("-2**2"), Some(-4.0), "一元负号在乘方外面");
        assert_eq!(v("2**-1"), Some(0.5));
        // 全角运算符和括号（中文输入法下很常见）
        assert_eq!(v("3×4"), Some(12.0));
        assert_eq!(v("12÷4"), Some(3.0));
        assert_eq!(v("（1+2）*2"), Some(6.0));
    }

    #[test]
    fn bits_and_radixes() {
        assert_eq!(v("0xff & 0x0f"), Some(15.0));
        assert_eq!(v("0b1010 | 0b0101"), Some(15.0));
        assert_eq!(v("0o17 + 1"), Some(16.0));
        assert_eq!(v("1 << 10"), Some(1024.0));
        assert_eq!(v("~0"), Some(-1.0));
        assert_eq!(v("6 ^ 3"), Some(5.0));
        // 小数不能做位运算
        assert_eq!(v("1.5 & 1"), None);
        // 跟二进制打交道时额外给出十六进制
        assert_eq!(eval("0xff + 1").unwrap().bases.as_deref(), Some("0x100"));
        assert_eq!(eval("1+1").unwrap().bases, None, "普通算式不用给进制");
    }

    #[test]
    fn functions_and_commas() {
        assert_eq!(v("sqrt(16)"), Some(4.0));
        assert_eq!(v("max(3, 9, 5)"), Some(9.0));
        assert_eq!(v("max(3,9,5)"), Some(9.0), "不带空格也要分得清参数");
        assert_eq!(v("min(2,-1)"), Some(-1.0));
        assert_eq!(v("round(2.6)+floor(2.6)+ceil(2.2)"), Some(8.0));
        assert_eq!(v("abs(0-5)"), Some(5.0));
        assert_eq!(v("sqrt(0-1)"), None, "负数开方不给结果");
        assert_eq!(v("foo(1)"), None, "不认识的函数");
        // 没有函数调用时，逗号当千分位
        assert_eq!(v("1,234+1"), Some(1235.0));
        assert_eq!(v("1,234,567*2"), Some(2469134.0));
    }

    #[test]
    fn formatting() {
        assert_eq!(t("1024*1024"), "1,048,576");
        assert_eq!(t("1+1"), "2");
        assert_eq!(t("10/4"), "2.5");
        assert_eq!(t("1/3"), "0.3333333333");
        assert_eq!(t("0-1234567"), "-1,234,567");
        assert_eq!(t("1920*0.8"), "1,536");
    }

    /// 搜索框每敲一个键都会走这里：长得像算式但不是算式的东西一律不能出结果
    #[test]
    fn does_not_fire_on_things_that_are_not_expressions() {
        for s in [
            "2026-11-24",     // 日期
            "2026/11/24",     // 日期
            "1.2.3",          // 版本号
            "192.168.1.1",    // IP
            "json",           // 普通搜索词
            "1",              // 单个数字
            "123456",         // 一串数字
            "wtools-1",       // 带横杠的词
            "a+b",            // 没有数字
            "1+",             // 不完整
            "(1+2",           // 括号没闭合
            "1+2 abc",        // 后面还有别的
            "1/0",            // 除以 0
            "100%",           // 取模缺右操作数
            "hello world 2",  // 普通文字
        ] {
            assert!(eval(s).is_none(), "「{s}」不该被当成算式");
        }
    }

    /// 真·算式要认出来（上一条的反面，防止防误触防过头）
    #[test]
    fn fires_on_real_expressions() {
        for s in ["1+1", "3*4", "(3200-1500)/12", "1024*1024", "0xff&0x0f", "15%4", "2**10", "sqrt(2)"] {
            assert!(eval(s).is_some(), "「{s}」该算出结果");
        }
    }
}
