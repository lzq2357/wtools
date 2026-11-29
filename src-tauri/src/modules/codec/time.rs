//! 时间戳与日期互转
//!
//! 公历换算自己算（不引第三方日期库），时区偏移问系统（`NSTimeZone`），夏令时也对。
//! 逻辑自 ztools「开发工具箱」(`dev-toolbox/time.js`) 迁移。

use super::{line, Line};

/// 本地时区在某一时刻的偏移秒数（东八区为 +28800），DST 由系统判断
#[allow(unused_unsafe)]
fn utc_offset(epoch_secs: f64) -> i64 {
    use objc2_foundation::{NSDate, NSTimeZone};
    let date = NSDate::dateWithTimeIntervalSince1970(epoch_secs);
    NSTimeZone::localTimeZone().secondsFromGMTForDate(&date) as i64
}

/// 天数 → 公历年月日（Howard Hinnant 的 civil_from_days）
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 公历年月日 → 天数
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
    pub ms: u32,
}

/// 毫秒时间戳 → 某个固定偏移下的年月日时分秒
fn to_civil(ms: i64, offset_secs: i64) -> Civil {
    let total = ms + offset_secs * 1000;
    let days = total.div_euclid(86_400_000);
    let rem = total.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    Civil {
        year,
        month,
        day,
        hour: (rem / 3_600_000) as u32,
        min: (rem / 60_000 % 60) as u32,
        sec: (rem / 1000 % 60) as u32,
        ms: (rem % 1000) as u32,
    }
}

/// 本地时间的年月日时分秒 → 毫秒时间戳（偏移取两次，跨夏令时也对）
fn from_local_civil(c: Civil) -> i64 {
    let naive = days_from_civil(c.year, c.month, c.day) * 86_400_000
        + c.hour as i64 * 3_600_000
        + c.min as i64 * 60_000
        + c.sec as i64 * 1000
        + c.ms as i64;
    let mut ms = naive - utc_offset(naive as f64 / 1000.0) * 1000;
    ms = naive - utc_offset(ms as f64 / 1000.0) * 1000;
    ms
}

fn valid_date(y: i64, m: u32, d: u32) -> bool {
    (1900..=2200).contains(&y) && (1..=12).contains(&m) && d >= 1 && {
        let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
        d as i64 <= days_from_civil(ny, nm, 1) - days_from_civil(y, m, 1)
    }
}

/// 结果年份是否落在合理范围
fn plausible(ms: i64) -> bool {
    let y = to_civil(ms, 0).year;
    (1900..=2200).contains(&y)
}

/// 解析时间输入 → (毫秒时间戳, 识别出的形式)
pub fn parse_time(input: &str) -> Option<(i64, String)> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }
    let (neg, digits) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
        return parse_numeric(digits).map(|(ms, u)| (if neg { -ms } else { ms }, u));
    }
    parse_formatted(raw)
}

fn parse_numeric(digits: &str) -> Option<(i64, String)> {
    let n: i64 = digits.parse().ok()?;
    let num = |i: usize, len: usize| digits[i..i + len].parse::<i64>().unwrap_or(0);
    // 1) 数字日期字面量优先：yyyyMMdd / yyyyMMddHHmm / yyyyMMddHHmmss / yyyyMMddHHmmssSSS
    let label = match digits.len() {
        8 => Some("yyyyMMdd"),
        12 => Some("yyyyMMddHHmm"),
        14 => Some("yyyyMMddHHmmss"),
        17 => Some("yyyyMMddHHmmssSSS"),
        _ => None,
    };
    if let Some(label) = label {
        let c = Civil {
            year: num(0, 4),
            month: num(4, 2) as u32,
            day: num(6, 2) as u32,
            hour: if digits.len() >= 12 { num(8, 2) as u32 } else { 0 },
            min: if digits.len() >= 12 { num(10, 2) as u32 } else { 0 },
            sec: if digits.len() >= 14 { num(12, 2) as u32 } else { 0 },
            ms: if digits.len() >= 17 { num(14, 3) as u32 } else { 0 },
        };
        if valid_date(c.year, c.month, c.day) && c.hour < 24 && c.min < 60 && c.sec < 60 {
            return Some((from_local_civil(c), format!("{label} 格式")));
        }
    }
    // 2) 按位数猜时间戳单位
    let guess = match digits.len() {
        10 => Some(("秒", 1000i64, 1i64)),
        13 => Some(("毫秒", 1, 1)),
        16 => Some(("微秒", 1, 1000)),
        19 => Some(("纳秒", 1, 1_000_000)),
        _ => None,
    };
    if let Some((unit, mul, div)) = guess {
        let ms = n.checked_mul(mul)? / div;
        if plausible(ms) {
            return Some((ms, format!("{unit}时间戳")));
        }
    }
    // 3) 兜底：逐个单位试，取第一个年份合理的
    for (unit, mul, div) in [("毫秒", 1i64, 1i64), ("秒", 1000, 1), ("微秒", 1, 1000), ("纳秒", 1, 1_000_000)] {
        if let Some(ms) = n.checked_mul(mul).map(|v| v / div) {
            if plausible(ms) {
                return Some((ms, format!("{unit}时间戳")));
            }
        }
    }
    None
}

/// yyyy-MM-dd[ HH:mm[:ss[.SSS]]]（分隔符可为 - / .，日期与时间之间可用空格或 T）、yyyy年M月d日
fn parse_formatted(raw: &str) -> Option<(i64, String)> {
    let chinese = raw.contains('年');
    let norm: String = raw
        .chars()
        .map(|c| match c {
            '/' | '.' | '年' | '月' => '-',
            'T' | '日' => ' ',
            other => other,
        })
        .collect();
    let mut parts = norm.trim().splitn(2, ' ');
    let date = parts.next()?.trim_end_matches('-');
    let time = parts.next().unwrap_or("").trim();
    let d: Vec<&str> = date.split('-').filter(|s| !s.is_empty()).collect();
    if d.len() != 3 {
        return None;
    }
    let year: i64 = d[0].parse().ok()?;
    let month: u32 = d[1].parse().ok()?;
    let day: u32 = d[2].parse().ok()?;
    if !valid_date(year, month, day) {
        return None;
    }
    let (mut hour, mut min, mut sec, mut ms) = (0u32, 0u32, 0u32, 0u32);
    if !time.is_empty() {
        let (hms, frac) = match time.split_once('.') {
            Some((a, b)) => (a, b),
            None => (time, ""),
        };
        let t: Vec<&str> = hms.split(':').collect();
        if t.len() < 2 || t.len() > 3 {
            return None;
        }
        hour = t[0].trim().parse().ok()?;
        min = t[1].parse().ok()?;
        sec = t.get(2).map(|s| s.parse()).transpose().ok()?.unwrap_or(0);
        if !frac.is_empty() {
            ms = format!("{frac:0<3}")[..3].parse().ok()?;
        }
        if hour >= 24 || min >= 60 || sec >= 60 {
            return None;
        }
    }
    let c = Civil { year, month, day, hour, min, sec, ms };
    let label = if chinese { "中文日期" } else { "日期时间字符串" };
    Some((from_local_civil(c), label.to_string()))
}

/// 毫秒时间戳 → 6 种常用表示
pub fn format_time(ms: i64) -> Vec<Line> {
    let off = utc_offset(ms as f64 / 1000.0);
    let l = to_civil(ms, off);
    let u = to_civil(ms, 0);
    let sign = if off >= 0 { '+' } else { '-' };
    let (oh, om) = ((off.abs() / 3600), (off.abs() % 3600 / 60));
    vec![
        line("毫秒时间戳", ms.to_string()),
        line(
            "yyyy-MM-dd HH:mm:ss",
            format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", l.year, l.month, l.day, l.hour, l.min, l.sec),
        ),
        line(
            "yyyyMMddHHmmss",
            format!("{:04}{:02}{:02}{:02}{:02}{:02}", l.year, l.month, l.day, l.hour, l.min, l.sec),
        ),
        line(
            "ISO 8601（本地）",
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}{sign}{oh:02}:{om:02}",
                l.year, l.month, l.day, l.hour, l.min, l.sec, l.ms
            ),
        ),
        line(
            "ISO 8601（UTC）",
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
                u.year, u.month, u.day, u.hour, u.min, u.sec, u.ms
            ),
        ),
        line("秒时间戳", (ms.div_euclid(1000)).to_string()),
    ]
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_math_roundtrip() {
        for ms in [0i64, 1_700_000_000_000, -86_400_000, 4_102_444_800_000] {
            let c = to_civil(ms, 0);
            let back = days_from_civil(c.year, c.month, c.day) * 86_400_000
                + c.hour as i64 * 3_600_000
                + c.min as i64 * 60_000
                + c.sec as i64 * 1000
                + c.ms as i64;
            assert_eq!(back, ms, "{c:?}");
        }
    }
    #[test]
    fn time_parse() {
        // 秒 / 毫秒时间戳
        assert_eq!(parse_time("1700000000").unwrap().0, 1_700_000_000_000);
        assert_eq!(parse_time("1700000000000").unwrap().0, 1_700_000_000_000);
        // 微秒、纳秒
        assert_eq!(parse_time("1700000000000000").unwrap().0, 1_700_000_000_000);
        assert_eq!(parse_time("1700000000000000000").unwrap().0, 1_700_000_000_000);
        // 日期字面量与分隔符格式解析成同一时刻
        let a = parse_time("20240301120000").unwrap().0;
        let b = parse_time("2024-03-01 12:00:00").unwrap().0;
        let c = parse_time("2024/03/01T12:00").unwrap().0;
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_eq!(parse_time("2024年3月1日 12:00:00").unwrap().0, a);
        // 非法日期
        assert!(parse_time("2024-02-30").is_none());
        assert!(parse_time("不是时间").is_none());
    }
    #[test]
    fn time_format_roundtrip() {
        let ms = parse_time("2024-03-01 12:34:56").unwrap().0;
        let lines = format_time(ms);
        assert_eq!(lines[0].value, ms.to_string());
        assert_eq!(lines[1].value, "2024-03-01 12:34:56");
        assert_eq!(lines[2].value, "20240301123456");
        assert_eq!(lines[5].value, (ms / 1000).to_string());
    }
}
