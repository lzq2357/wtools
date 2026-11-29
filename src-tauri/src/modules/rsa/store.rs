//! 私钥存储：配置目录下的 `rsa-keys.json`，权限 0600（只有本人能读）
//!
//! 原本放 macOS 钥匙串，放弃了。钥匙串的授权是按「**单个条目** × 应用签名」记的：
//! 一把私钥一个条目，导进来十几把就要点十几次「始终允许」；而 `pnpm tauri dev` 的
//! 调试版和装到 /Applications 的正式版签名不同，换个构建之前点过的又全不算数。
//! 结果就是每次打开都在弹框——这不是配置能关掉的，是钥匙串的设计。
//!
//! 换成文件之后代价是明牌的：私钥以明文躺在磁盘上，谁能读到你的用户目录就能读到它。
//! 所以单独一个文件、0600 权限，不混进 config.json——那个文件会被设置页反复重写，
//! 也更可能被同步或备份带走。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// 存放目录，启动时由 `init` 填上（Tauri 的 app_config_dir）
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// 启动时告诉本模块配置目录在哪
pub fn init(dir: PathBuf) {
    *DIR.lock().unwrap() = Some(dir);
}

/// 密钥文件的位置
pub fn file() -> PathBuf {
    let dir = DIR.lock().unwrap().clone().unwrap_or_else(|| {
        let home = std::env::var("HOME").unwrap_or_default();
        PathBuf::from(home).join("Library/Application Support/com.wtools.app")
    });
    dir.join("rsa-keys.json")
}

/// 全部私钥：名字 → PEM / 裸 base64。读不到就是空的，不是错误
pub fn all() -> BTreeMap<String, String> {
    std::fs::read_to_string(file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// 整表落盘。先写临时文件再 rename，中途崩溃不会留下半截文件
pub fn save(keys: &BTreeMap<String, String>) -> Result<(), String> {
    let path = file();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("建目录失败: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(keys).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, data).map_err(|e| format!("写入失败: {e}"))?;
    restrict(&tmp);
    std::fs::rename(&tmp, &path).map_err(|e| format!("保存失败: {e}"))
}

/// 只有本人可读写。装的是私钥，别人的账号不该能打开
#[cfg(unix)]
fn restrict(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict(_path: &std::path::Path) {}

/// 写入一把（同名覆盖）
pub fn set(name: &str, pem: &str) -> Result<(), String> {
    let mut keys = all();
    keys.insert(name.to_string(), pem.to_string());
    save(&keys)
}

pub fn delete(name: &str) -> Result<(), String> {
    let mut keys = all();
    keys.remove(name);
    save(&keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 这些用例都改全局的 DIR，不能并行跑
    static LOCK: Mutex<()> = Mutex::new(());

    fn with_temp_dir<T>(f: impl FnOnce() -> T) -> T {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join("wtools-rsa-store-test");
        let _ = std::fs::remove_dir_all(&dir);
        init(dir.clone());
        let out = f();
        let _ = std::fs::remove_dir_all(&dir);
        *DIR.lock().unwrap() = None;
        out
    }

    #[test]
    fn roundtrip() {
        with_temp_dir(|| {
            assert!(all().is_empty(), "新目录里不该有密钥");
            set("支付网关", "pem-a").unwrap();
            set("结算", "pem-b").unwrap();
            assert_eq!(all().get("支付网关").map(String::as_str), Some("pem-a"));
            // BTreeMap 按 UTF-8 字节序排，「支」(U+652F) 在「结」(U+7ED3) 前面
            assert_eq!(all().into_keys().collect::<Vec<_>>(), ["支付网关", "结算"]);

            // 同名覆盖
            set("支付网关", "pem-c").unwrap();
            assert_eq!(all().get("支付网关").map(String::as_str), Some("pem-c"));
            assert_eq!(all().len(), 2);

            delete("结算").unwrap();
            assert_eq!(all().into_keys().collect::<Vec<_>>(), ["支付网关"]);
            // 删不存在的不算错
            delete("没有这把").unwrap();
        });
    }

    #[test]
    fn file_is_private() {
        with_temp_dir(|| {
            set("k", "pem").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(file()).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600, "密钥文件不该让别人读到");
            }
        });
    }

    #[test]
    fn broken_file_reads_as_empty() {
        with_temp_dir(|| {
            let path = file();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "{ 坏掉的 json").unwrap();
            // 读不懂就当没有，不能让整个功能打不开
            assert!(all().is_empty());
        });
    }
}
