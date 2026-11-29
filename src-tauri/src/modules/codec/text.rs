//! 文本编解码：Base64 / URL / Unicode / UUID
//!
//! 逻辑自 ztools「开发工具箱」(`dev-toolbox/codec.js`) 迁移。

use super::{line, Line};

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

fn b64_value(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a') as u32 + 26),
        b'0'..=b'9' => Some((c - b'0') as u32 + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// 解码 Base64（兼容 URL-safe 和空白），形状不合法返回 None
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let cleaned: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    if cleaned.is_empty() || cleaned.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(cleaned.len() * 3 / 4);
    for chunk in cleaned.chunks(4) {
        let mut n = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            n |= b64_value(*c)? << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// 解码并要求结果是合法 UTF-8 文本；噪音输入（普通英文单词）不会被静默「解码」
pub fn b64_decode_text(s: &str) -> Option<String> {
    let text = String::from_utf8(b64_decode(s)?).ok()?;
    // 回编校验：排除碰巧由 Base64 字符组成的普通单词。
    // 输入可能是 URL-safe 或带空白，先归一化成标准字符集再比
    let norm: String = s
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    let back = b64_encode(text.as_bytes());
    (back.trim_end_matches('=') == norm.trim_end_matches('=')).then_some(text)
}

/// 形状像 Base64、但解出来不是文本：多半是密文或二进制
pub(super) fn looks_binary_b64(s: &str) -> bool {
    let cleaned: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    cleaned.len() >= 64 && cleaned.len() % 4 != 1 && cleaned.iter().all(|c| b64_value(*c).is_some())
}

/// 看起来值得尝试解码的 Base64（够长、只含 Base64 字符、不是纯数字）
pub(super) fn maybe_base64(s: &str) -> bool {
    let t = s.trim();
    t.len() >= 8
        && t.bytes().all(|c| b64_value(c).is_some() || c == b'=')
        && !t.bytes().all(|c| c.is_ascii_digit())
}

// ---------------------------------------------------------------- URL

/// encodeURIComponent 的未保留字符集
fn is_unreserved(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&c)
}

pub fn url_encode(s: &str, keep_reserved: bool) -> String {
    let extra = b";/?:@&=+$,#";
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if is_unreserved(b) || (keep_reserved && extra.contains(&b)) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

pub fn url_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub(super) fn has_percent_escape(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(3).any(|w| w[0] == b'%' && w[1].is_ascii_hexdigit() && w[2].is_ascii_hexdigit())
}

// ---------------------------------------------------------------- Unicode

/// 非 ASCII 字符 → \uXXXX（代理对输出两个）
pub fn unicode_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if (c as u32) > 127 {
            let mut buf = [0u16; 2];
            for unit in c.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// 还原 \uXXXX（含代理对）
pub fn unicode_unescape(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut units: Vec<u16> = Vec::new();
    let mut out = String::new();
    let mut i = 0;
    let flush = |units: &mut Vec<u16>, out: &mut String| {
        if !units.is_empty() {
            out.push_str(&String::from_utf16_lossy(units));
            units.clear();
        }
    };
    while i < b.len() {
        let esc = b[i] == '\\'
            && b.get(i + 1) == Some(&'u')
            && i + 6 <= b.len()
            && b[i + 2..i + 6].iter().all(|c| c.is_ascii_hexdigit());
        if esc {
            let hex: String = b[i + 2..i + 6].iter().collect();
            units.push(u16::from_str_radix(&hex, 16).unwrap_or(0));
            i += 6;
        } else {
            flush(&mut units, &mut out);
            out.push(b[i]);
            i += 1;
        }
    }
    flush(&mut units, &mut out);
    out
}

pub(super) fn has_unicode_escape(s: &str) -> bool {
    let b: Vec<char> = s.chars().collect();
    (0..b.len()).any(|i| {
        b[i] == '\\'
            && b.get(i + 1) == Some(&'u')
            && i + 6 <= b.len()
            && b[i + 2..i + 6].iter().all(|c| c.is_ascii_hexdigit())
    })
}

// ---------------------------------------------------------------- UUID

/// UUID v4；随机数来自系统 CSPRNG
pub fn uuid_v4() -> String {
    let mut b = [0u8; 16];
    // SAFETY: 向固定长度缓冲区填充随机字节
    unsafe { libc::arc4random_buf(b.as_mut_ptr() as *mut _, b.len()) };
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

pub(super) fn uuid_lines(arg: &str) -> Vec<Line> {
    if let Ok(n) = arg.trim().parse::<usize>() {
        if (2..=100).contains(&n) {
            return (1..=n).map(|i| line(format!("UUID v4 #{i}"), uuid_v4())).collect();
        }
    }
    let u = uuid_v4();
    let plain = u.replace('-', "");
    vec![
        line("UUID v4（标准小写）", &u),
        line("无横线", &plain),
        line("大写", u.to_uppercase()),
        line("大写无横线", plain.to_uppercase()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip() {
        assert_eq!(b64_encode("你好 wtools".as_bytes()), "5L2g5aW9IHd0b29scw==");
        assert_eq!(b64_decode_text("5L2g5aW9IHd0b29scw==").unwrap(), "你好 wtools");
        // URL-safe
        assert_eq!(b64_decode_text("5L2g5aW9IHd0b29scw").unwrap(), "你好 wtools");
        // 普通英文单词不应被当成 Base64 解码
        assert!(b64_decode_text("bookmarks").is_none());
    }
    #[test]
    fn url_codec() {
        assert_eq!(url_encode("a b&c=1", false), "a%20b%26c%3D1");
        assert_eq!(url_encode("https://a.com/b?c=1", true), "https://a.com/b?c=1");
        assert_eq!(url_decode("%E4%BD%A0%E5%A5%BD").unwrap(), "你好");
        assert!(url_decode("%ZZ").is_none());
    }
    #[test]
    fn unicode_codec() {
        assert_eq!(unicode_escape("a你好"), "a\\u4f60\\u597d");
        assert_eq!(unicode_unescape("a\\u4f60\\u597d"), "a你好");
        // 代理对：emoji
        let esc = unicode_escape("😀");
        assert_eq!(esc, "\\ud83d\\ude00");
        assert_eq!(unicode_unescape(&esc), "😀");
    }
    #[test]
    fn uuid_shape() {
        let u = uuid_v4();
        assert_eq!(u.len(), 36);
        assert_eq!(u.as_bytes()[14], b'4');
        assert!(matches!(u.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        assert_eq!(uuid_lines("3").len(), 3);
        assert_eq!(uuid_lines("").len(), 4);
    }
}
