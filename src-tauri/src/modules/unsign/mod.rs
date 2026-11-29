//! 绕过应用签名：处理「xxx 已损坏，无法打开」「来自身份不明的开发者」这类拦截
//!
//! 做两件事，都是系统自带工具：
//! 1. `xattr -cr` —— 清掉包上的**全部**扩展属性。只删 com.apple.quarantine 不够：
//!    com.apple.provenance、FinderInfo、资源叉这些留着，下一步 codesign 会直接拒签
//!    （`resource fork, Finder information, or similar detritus not allowed`）
//! 2. `codesign --force --deep --sign -` —— 用临时签名重签，让签名残缺的包能通过校验
//!
//! 两步都需要管理员权限（改的是别人的应用包），走 osascript 的
//! `with administrator privileges`，由系统弹一次密码框——wtools 自己不碰密码。
//!
//! 界面是**自己列应用**而不是调系统选择器：系统的 `choose application` 给的是
//! 应用对象而不是路径，转换常失败；而且它不告诉你哪些应用其实带着隔离标记。

use super::{CommandDef, Module};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

pub struct Unsign;

const ID: &str = "unsign";

/// 列表里的一个应用
#[derive(Debug, Clone, Serialize)]
pub struct AppEntry {
    pub name: String,
    pub path: String,
    /// 带着下载隔离标记——这类正是会被拦的
    pub quarantined: bool,
}

/// 处理结果
#[derive(Debug, Clone, Serialize)]
pub struct FixResult {
    pub app: String,
    pub ok: bool,
    pub message: String,
}

/// 这个包带隔离标记吗。直接读扩展属性，不起 xattr 子进程——
/// 列表上百个应用，每个都 fork 一次要等好几秒
#[cfg(target_os = "macos")]
fn quarantined(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let name = c"com.apple.quarantine";
    // SAFETY: 两个指针都指向有效的 C 字符串；size 传 0 表示只问长度、不写回数据
    let len = unsafe { libc::getxattr(c_path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0, 0, 0) };
    len > 0
}

#[cfg(not(target_os = "macos"))]
fn quarantined(_path: &Path) -> bool {
    false
}

/// 只读的系统封签卷，上面的东西改不动
const SEALED: [&str; 2] = ["/System", "/Volumes/Preboot"];

/// 这个路径能不能动：必须是真的目录，而且不能在系统卷上。
///
/// /Applications 里混着两种假的 .app：
/// - `Safari.app` 是指向系统封签卷的软链接，只读，改不动
/// - `启动转换助理.app` 其实是个 884 字节的替身文件，根本不是包
///
/// 两种都会让 codesign 报一句看不懂的错，不如一开始就别列出来
fn writable_bundle(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    !SEALED.iter().any(|p| real.starts_with(p))
}

/// 扫应用目录。按名字排序，带隔离标记的排最前面——那些才是需要处理的
pub fn list_apps() -> Vec<AppEntry> {
    let home = std::env::var("HOME").unwrap_or_default();
    let dirs = [PathBuf::from("/Applications"), PathBuf::from(format!("{home}/Applications"))];
    let mut out: Vec<AppEntry> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "app") || !writable_bundle(&path) {
                continue;
            }
            let Some(name) = path.file_stem().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            out.push(AppEntry {
                name,
                quarantined: quarantined(&path),
                path: path.to_string_lossy().into_owned(),
            });
        }
    }
    out.sort_by(|a, b| b.quarantined.cmp(&a.quarantined).then_with(|| a.name.cmp(&b.name)));
    out
}

/// 对一个 .app 执行去隔离 + 临时重签
pub fn fix(app: &Path) -> FixResult {
    let name = app
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| app.to_string_lossy().into_owned());
    let fail = |msg: String| FixResult { app: name.clone(), ok: false, message: msg };

    if app.extension().is_none_or(|e| e != "app") || !app.is_dir() {
        return fail("这不是一个应用程序包".into());
    }
    if !writable_bundle(app) {
        return fail("这是系统自带的应用，装在只读的系统卷上，改不了也不需要改".into());
    }
    let quoted = crate::mac::shell_quote(app);
    // 三条命令一起跑，只弹一次密码框：清扩展属性 → 重签 → 验一遍。
    //
    // 第一条清的是**全部**扩展属性（`-c`），不只是隔离标记：实测 Mounty.app 这种
    // 每个文件都带着 com.apple.provenance 的包，只删隔离标记之后 codesign 仍会拒签
    // （resource fork, Finder information, or similar detritus not allowed）。
    // 最后再 verify 一次，不然 codesign 自己返回 0、包其实没签成的情况会被当成成功
    let shell = format!(
        "/usr/bin/xattr -cr {quoted} 2>/dev/null; \
         /usr/bin/codesign --force --deep --sign - {quoted} 2>&1 && \
         /usr/bin/codesign --verify --deep {quoted} 2>&1"
    );
    let script = format!("do shell script \"{}\" with administrator privileges", crate::mac::escape_applescript(&shell));
    let out = match std::process::Command::new("osascript").args(["-e", &script]).output() {
        Ok(o) => o,
        Err(e) => return fail(format!("执行失败: {e}")),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // -128 是用户在密码框上点了取消
        if err.contains("-128") {
            return fail("已取消".into());
        }
        return fail(format!("处理失败：{}", crate::mac::applescript_error(&err)));
    }
    FixResult { app: name, ok: true, message: "已去掉隔离标记并重新签名，现在可以打开了".into() }
}

pub fn open(app: &AppHandle) -> Result<(), String> {
    crate::window::open_notify(app, &crate::window::UNSIGN)
}

impl Module for Unsign {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "应用签名"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![CommandDef {
            key: "open",
            title: "绕过应用签名",
            subtitle: "修复「已损坏」「身份不明的开发者」，需要管理员密码",
            icon: "🔓",
            keywords: &["unsign", "签名", "qianming", "已损坏", "damaged", "gatekeeper", "绕过"],
            view: None,
            hidden: false,
        }]
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "open" => open(app),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

pub mod commands {
    use super::*;

    /// 应用列表。扫目录 + 读扩展属性，放到阻塞线程池
    #[tauri::command]
    pub async fn unsign_apps() -> Vec<AppEntry> {
        tauri::async_runtime::spawn_blocking(list_apps).await.unwrap_or_default()
    }

    /// 处理一个应用（会弹系统密码框）
    #[tauri::command]
    pub async fn unsign_fix(path: String) -> Result<FixResult, String> {
        tauri::async_runtime::spawn_blocking(move || fix(Path::new(&path)))
            .await
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_things_that_are_not_apps() {
        let r = fix(Path::new("/usr/bin/true"));
        assert!(!r.ok);
        assert!(r.message.contains("应用程序包"));
        // 不存在的 .app 也要挡住，不能跑到 osascript 那一步
        assert!(!fix(Path::new("/Applications/不存在的东西.app")).ok);
    }

    /// 系统自带的应用动不了：Safari 是指向只读封签卷的软链接，
    /// 「启动转换助理」压根不是目录而是个替身文件。两种都不该进列表，也不该真去签
    #[test]
    fn system_and_fake_bundles_are_not_touchable() {
        let safari = Path::new("/Applications/Safari.app");
        if safari.exists() {
            assert!(!writable_bundle(safari), "Safari 在只读系统卷上");
            let r = fix(safari);
            assert!(!r.ok);
            assert!(r.message.contains("系统"), "实际: {}", r.message);
            let apps = list_apps();
            assert!(!apps.iter().any(|a| a.path == safari.to_string_lossy()), "不该列出 Safari");
        }
        // 替身文件：有 .app 后缀但不是目录
        let fake = std::env::temp_dir().join("wtools-fake.app");
        std::fs::write(&fake, "我不是应用包").unwrap();
        assert!(!writable_bundle(&fake));
        assert!(!fix(&fake).ok);
        let _ = std::fs::remove_file(&fake);
    }

    #[test]
    fn lists_real_applications() {
        let apps = list_apps();
        assert!(!apps.is_empty(), "本机的应用程序目录不该是空的");
        assert!(apps.iter().all(|a| a.path.ends_with(".app")));
        // 带隔离标记的排在前面
        let first_clean = apps.iter().position(|a| !a.quarantined);
        let last_dirty = apps.iter().rposition(|a| a.quarantined);
        if let (Some(c), Some(d)) = (first_clean, last_dirty) {
            assert!(d < c, "带隔离标记的应该排在前面");
        }
    }
}
