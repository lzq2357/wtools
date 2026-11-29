//! 和 macOS 打交道的几件小事：路径展开、跑 AppleScript、在访达里定位。
//!
//! 这些东西原先散在各模块里，每处一份：`~` 展开在 RSA 和服务控制台各有一个、
//! AppleScript 在访达增强和系统命令各有一个、`open -R` 在剪贴板里出现了两次。
//! 都是三五行的小函数，但散着放就会各自长出不一样的错误处理和转义规则。

use std::path::Path;

/// 展开开头的 `~`，让配置里的路径可以照抄文档里的写法
pub fn expand_home(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
        None => path.to_string(),
    }
}

/// AppleScript 字符串字面量的转义：反斜杠和双引号
pub fn escape_applescript(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Shell 单引号字面量的转义，用来把路径安全地塞进 `do shell script`
pub fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// 跑一段 AppleScript，拿回标准输出（已去掉行尾空白）。
///
/// 授权相关的报错翻译成人话：没给「自动化」权限时系统只回一串错误码
pub fn osascript(script: &str) -> Result<String, String> {
    let out = std::process::Command::new("osascript")
        .args(["-e", script])
        .output()
        .map_err(|e| format!("执行 AppleScript 失败: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("-1743") || err.contains("not allowed") {
            return Err("需要在「系统设置 → 隐私与安全性 → 自动化」里允许 wtools 控制这个应用".into());
        }
        return Err(applescript_error(&err));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// 从 osascript 的报错里把真正那句话抠出来。
///
/// 命令失败时 osascript 回的是 `0:38: execution error: <命令的输出> (1)`，
/// 原样端给用户的话，真正有用的那句就埋在一堆 AppleScript 噪音里
pub fn applescript_error(raw: &str) -> String {
    let text = raw.trim();
    let body = text.split_once("execution error: ").map_or(text, |(_, rest)| rest);
    // 末尾那个 ` (1)` 是退出码，去掉
    let body = match body.rfind(" (") {
        Some(i) if body.ends_with(')') => &body[..i],
        _ => body,
    };
    body.trim().to_string()
}

/// 在访达里定位并选中某个文件 / 目录。
///
/// 另起线程收尸：`open` 很快就退出，不 wait 的话每次都留个僵尸进程
pub fn reveal(path: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    let mut child = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map_err(|e| format!("打不开访达: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// 窗口底下那个原生的 `NSWindow`。
///
/// 调层级、调空间行为、不等激活就置顶，这些 Tauri 没有包的事都得直接找它。
/// 以前每个要用的地方各写一遍「取指针 + unsafe 转引用」，十处十个 `unsafe`；
/// 收在这里，不安全的那一下只剩这一处要看。
///
/// **只能在主线程调**（AppKit 的窗口对象不许跨线程碰），调用方现在都满足
#[cfg(target_os = "macos")]
pub fn ns_window(win: &tauri::WebviewWindow) -> Option<&objc2_app_kit::NSWindow> {
    let ptr = win.ns_window().ok()?;
    // SAFETY: 指针由 Tauri 给出，指向这扇窗的 NSWindow；窗口活着它就有效，
    // 返回的引用借的是 `win`，不会比窗口活得久
    Some(unsafe { &*(ptr as *const objc2_app_kit::NSWindow) })
}

/// 弹系统的「选文件」框；用户取消返回 `None`。
///
/// `types` 是 UTI 列表（如 `["public.image"]`），留空表示什么都能选。
/// 走 AppleScript 而不是 Tauri 的 dialog 插件：这几个窗口本来就在跑 osascript，
/// 少一个插件依赖，提示语也能写成中文。**阻塞**，调用方自己丢到后台线程去
pub fn choose_file(prompt: &str, types: &[&str]) -> Result<Option<String>, String> {
    let filter = if types.is_empty() {
        String::new()
    } else {
        format!(" of type {{{}}}", types.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(", "))
    };
    choose(&format!(
        "POSIX path of (choose file with prompt \"{}\"{filter})",
        escape_applescript(prompt)
    ))
}

/// 弹系统的「选文件夹」框；用户取消返回 `None`。同样是阻塞调用
pub fn choose_folder(prompt: &str) -> Result<Option<String>, String> {
    choose(&format!(
        "POSIX path of (choose folder with prompt \"{}\")",
        escape_applescript(prompt)
    ))
}

/// 选择框的共同部分：取消时 osascript 以非零退出，这不是错误
fn choose(script: &str) -> Result<Option<String>, String> {
    let out = std::process::Command::new("osascript")
        .args(["-e", script])
        .output()
        .map_err(|e| format!("打不开选择框: {e}"))?;
    if !out.status.success() {
        return Ok(None);
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // 选文件夹时 AppleScript 给的路径带结尾斜杠，后面都是当普通路径用的，统一去掉
    let path = path.trim_end_matches('/').to_string();
    Ok((!path.is_empty()).then_some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_leading_tilde() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(expand_home("~/a/b"), format!("{home}/a/b"));
        assert_eq!(expand_home("/abs/path"), "/abs/path");
        // 只认开头的 `~/`，中间的波浪号是文件名的一部分
        assert_eq!(expand_home("/tmp/a~b"), "/tmp/a~b");
    }

    #[test]
    fn escapes_for_applescript_and_shell() {
        assert_eq!(escape_applescript(r#"a"b\c"#), r#"a\"b\\c"#);
        // 路径里有单引号时不能把 shell 的引号闭合掉
        assert_eq!(shell_quote(Path::new("/tmp/it's")), r"'/tmp/it'\''s'");
    }

    /// 报错要把真正那句话露出来，而不是一串 AppleScript 噪音
    #[test]
    fn unwraps_the_real_error() {
        let raw = "0:38: execution error: Mounty.app: resource fork, Finder information, \
                   or similar detritus not allowed (1)";
        assert_eq!(
            applescript_error(raw),
            "Mounty.app: resource fork, Finder information, or similar detritus not allowed"
        );
        assert_eq!(applescript_error("  codesign 不存在  "), "codesign 不存在");
    }
}
