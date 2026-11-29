//! 日志：写到 `~/Library/Application Support/com.wtools.app/wtools.log`。
//!
//! 以前全是 `eprintln!`。从访达 / 启动台打开的 app，stderr 没有去处——
//! 真出了「按了快捷键没反应」这种事，现场什么都不剩，只能靠复现。
//! 现在落盘，出问题之后还能回头看。
//!
//! 刻意不引第三方日志库：这里要的就是「一行一句话、带时间、能翻」，
//! env_logger / tracing 那套的配置和过滤在这个场景里都用不上。

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// 超过这个大小就滚一次（留一份 .1，更早的丢掉）。
/// 截图那条路每次要写五六行，1MB 够存上万次
const MAX_BYTES: u64 = 1024 * 1024;

static FILE: OnceLock<Mutex<Option<File>>> = OnceLock::new();
static PATH: OnceLock<PathBuf> = OnceLock::new();

/// 启动时调一次。给的是配置目录，日志和 config.json 放一起，
/// 用户要发日志过来时「就在那个文件夹里」说得清楚
pub fn init(dir: &Path) {
    let path = dir.join("wtools.log");
    let _ = std::fs::create_dir_all(dir);
    let _ = PATH.set(path.clone());
    let _ = FILE.set(Mutex::new(open(&path)));
    write(&format!(
        "===== wtools {} 启动 (pid {}) =====",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    ));
}

/// 日志文件在哪（设置页要显示、也要能一键打开）
pub fn path() -> PathBuf {
    PATH.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("wtools.log"))
}

fn open(path: &Path) -> Option<File> {
    OpenOptions::new().create(true).append(true).open(path).ok()
}

/// 写一行。**任何一步失败都只是不写**——日志把主流程搞挂了就本末倒置了
pub fn write(line: &str) {
    let stamp = stamp();
    // 开发时照旧打到终端，不然 `pnpm tauri dev` 反而看不见了
    if cfg!(debug_assertions) {
        eprintln!("{stamp} {line}");
    }
    let Some(lock) = FILE.get() else { return };
    let Ok(mut guard) = lock.lock() else { return };
    let Some(file) = guard.as_mut() else { return };
    let _ = writeln!(file, "{stamp} {line}");
    // 每行都 flush：出问题时进程可能是被强杀的，缓冲区里的那几行正是要看的
    let _ = file.flush();
    if file.metadata().map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
        *guard = rotate();
    }
}

/// 滚动：当前的改名成 .1（盖掉上一份），重新开一个
fn rotate() -> Option<File> {
    let path = path();
    let _ = std::fs::rename(&path, path.with_extension("log.1"));
    open(&path)
}

/// `2026-12-07 15:04:05.123`，本地时间。
///
/// 自己算而不是拉 chrono：只为了一个时间戳多一个依赖不划算。
/// 时区偏移问启动时的系统设置，夏令时切换这种事这里不讲究
fn stamp() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let (secs, millis) = (now.as_secs() as i64 + local_offset(), now.subsec_millis());
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (tod / 3600, (tod % 3600) / 60, tod % 60);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}.{millis:03}")
}

/// 此刻的本地日期和时间：(`2026-12-13`, `16:30`)。收藏模板里的 `{date}` `{time}` 用
pub fn local_date_time() -> (String, String) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
        + local_offset();
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let tod = secs.rem_euclid(86_400);
    (format!("{y:04}-{m:02}-{d:02}"), format!("{:02}:{:02}", tod / 3600, (tod % 3600) / 60))
}

/// 本地时区相对 UTC 的秒数偏移
fn local_offset() -> i64 {
    // SAFETY: localtime_r / gmtime_r 都写进调用方给的 tm，不用全局缓冲
    unsafe {
        let t: libc::time_t = 0;
        let mut local = std::mem::zeroed::<libc::tm>();
        libc::localtime_r(&t, &mut local);
        local.tm_gmtoff
    }
}

/// 天数（1970-01-01 为 0）→ 年月日。Howard Hinnant 的 civil_from_days
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 记一行日志。用法和 `println!` 一样：`log!("[screenshot] 第 {seq} 次")`
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 时间戳得是能读的本地时间，不能是 1970 或者一串数字
    #[test]
    fn stamp_looks_like_a_local_timestamp() {
        let s = stamp();
        assert_eq!(s.len(), 23, "形如 2026-12-07 15:04:05.123：{s}");
        let year: i64 = s[..4].parse().unwrap();
        assert!((2024..2100).contains(&year), "年份不对：{s}");
        assert_eq!(&s[4..5], "-");
        assert_eq!(&s[10..11], " ");
        assert_eq!(&s[13..14], ":");
        assert_eq!(&s[19..20], ".");
    }

    /// 几个边界日期：闰年、世纪年、月末
    #[test]
    fn days_convert_to_civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        // 2000-02-29：被 400 整除的世纪年是闰年
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(20_794), (2026, 12, 7));
        assert_eq!(civil_from_days(20_819), (2027, 1, 1)); // 跨年
    }

    /// 没 init 过也不能炸——日志挂了主流程还得照跑
    #[test]
    fn writing_before_init_is_a_no_op() {
        write("init 之前就写，应该什么都不发生");
    }
}
