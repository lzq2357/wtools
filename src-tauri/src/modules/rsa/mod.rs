//! RSA 解密：粘贴密文自动用配置的私钥尝试解密，解出的明文直接显示在搜索结果里，回车复制
//!
//! 私钥存在配置目录下单独的 `rsa-keys.json`（0600），见 `store.rs` 里为什么不用钥匙串。
//!
//! 解密时遍历「全部密钥 × OAEP / PKCS#1 v1.5」，密文长度是模长整数倍时按段解密再拼接。
//!
//! 判定成功要当心：rsa crate 对 v1.5 实现了 implicit rejection（Bleichenbacher 防护），
//! **padding 不合法时它不报错**，而是返回一段由私钥和密文派生的伪随机数据。
//! 所以 v1.5 这条路上拿不到「解密失败」的信号，只能靠「解出来像不像人话」来判断：
//! 非空、长度够、没有控制字符。OAEP 会如实报错，因此先试 OAEP、最后才试 v1.5。
//!
//! 逻辑自 ztools「开发工具箱」(`dev-toolbox/rsa.js`) 迁移。

use crate::config::AppConfig;
use super::{CommandDef, Item, Module};
use crate::matcher::{FuzzyMatcher, Query};
use crate::modules::clipboard::pasteboard::Content;
use crate::modules::clipboard::ClipboardService;
use crate::modules::codec;
use rsa_crate::pkcs1::DecodeRsaPrivateKey;
use rsa_crate::pkcs8::DecodePrivateKey;
use rsa_crate::traits::PublicKeyParts;
use rsa_crate::{Oaep, Pkcs1v15Encrypt, PrivateKey};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

pub mod store;

pub struct RsaDecrypt;

const ID: &str = "rsa";

/// 解出明文的结果排在普通搜索结果前面
const SCORE: u32 = 9_600;

/// 疑似 RSA 密文的最短 base64 长度（1024 位密钥的一段密文是 172 个 base64 字符）
const MIN_CIPHER_CHARS: usize = 172;

/// 明文至少要有这么多字节（实测标定，见 plausible_plaintext）
const MIN_PLAINTEXT_BYTES: usize = 8;

/// 上一次解出的明文，执行时复制
static LAST: Mutex<Option<String>> = Mutex::new(None);

/// 一次成功的解密
#[derive(Debug, Clone)]
pub struct Decrypted {
    pub text: String,
    pub key_name: String,
    pub padding: &'static str,
}

/// 宽容解析 PEM：标准 PEM 与裸 base64 都接受，PKCS#8 / PKCS#1 自动尝试
pub fn parse_key(pem_or_base64: &str) -> Option<PrivateKey> {
    let raw = pem_or_base64.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.contains("-----BEGIN") {
        return PrivateKey::from_pkcs8_pem(raw).ok().or_else(|| PrivateKey::from_pkcs1_pem(raw).ok());
    }
    let body: String = raw.split_whitespace().collect::<String>();
    let wrapped: String = body
        .as_bytes()
        .chunks(64)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let pkcs8 = format!("-----BEGIN PRIVATE KEY-----\n{wrapped}\n-----END PRIVATE KEY-----");
    let pkcs1 = format!("-----BEGIN RSA PRIVATE KEY-----\n{wrapped}\n-----END RSA PRIVATE KEY-----");
    PrivateKey::from_pkcs8_pem(&pkcs8).ok().or_else(|| PrivateKey::from_pkcs1_pem(&pkcs1).ok())
}

/// 解出来的东西像不像真的明文。
///
/// v1.5 的 implicit rejection 会在失败时返回伪随机字节，这里是唯一的拦截点。判据：
/// 1. 不能有控制字符（随机字节几乎必然踩到）；
/// 2. 要够长。门槛按**字节**算而不是字符数：每个字节都是一次 1/256 的抽样，
///    字节数才是「这串东西有多不可能是随机凑出来的」的度量。
///
/// 门槛 8 是实测标定的（见 `calibrate_threshold`）：2 万次随机密文里，
/// 解出「合法 UTF-8 且无控制字符」的有 298 次，但几乎全是 0-4 字节的碎片，
/// 达到 8 字节的只有 1 次（0.005%）。
///
/// 代价是七字节以内的纯英文明文会被漏掉——宁可漏报，也不能把乱码当明文显示。
fn plausible_plaintext(s: &str) -> bool {
    s.len() >= MIN_PLAINTEXT_BYTES
        && !s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

/// 按模长分段解密；长度不是模长整数倍直接判不匹配
fn decrypt_all(key: &PrivateKey, data: &[u8], padding: &str) -> Option<String> {
    let size = key.size();
    if size == 0 || data.is_empty() || data.len() % size != 0 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in data.chunks(size) {
        let part = match padding {
            "PKCS#1 v1.5" => key.decrypt(Pkcs1v15Encrypt, chunk).ok()?,
            "OAEP(SHA-1)" => key.decrypt(Oaep::<sha1::Sha1>::new(), chunk).ok()?,
            _ => key.decrypt(Oaep::<rsa_crate::sha2::Sha256>::new(), chunk).ok()?,
        };
        out.extend_from_slice(&part);
    }
    // 必须是合法 UTF-8，而且要像人话
    String::from_utf8(out).ok().filter(|s| plausible_plaintext(s))
}

/// 先试会如实报错的 OAEP，最后才试「永远不报错」的 v1.5
const PADDINGS: [&str; 3] = ["OAEP(SHA-1)", "OAEP(SHA-256)", "PKCS#1 v1.5"];

/// 用钥匙串里的全部私钥尝试解密一段 base64 密文
pub fn try_decrypt(cipher_b64: &str) -> Option<Decrypted> {
    let data = codec::b64_decode(&normalize_cipher(cipher_b64))?;
    // RSA 密文至少 512 位
    if data.len() < 64 {
        return None;
    }
    for (name, pem) in store::all() {
        let Some(key) = parse_key(&pem) else { continue };
        for padding in PADDINGS {
            if let Some(text) = decrypt_all(&key, &data, padding) {
                return Some(Decrypted { text, key_name: name, padding });
            }
        }
    }
    None
}

/// 密文常是从 JSON、日志里抄出来的：`\/` 是 JSON 对斜杠的转义，中间可能折行、
/// 两头可能裹着引号。先洗干净再判断形状和解密
fn normalize_cipher(s: &str) -> String {
    s.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .replace("\\/", "/")
        .replace("\\n", "")
        .replace("\\r", "")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// 看起来像 RSA 密文：洗干净之后是足够长的 base64
pub fn looks_like_cipher(s: &str) -> bool {
    let t = normalize_cipher(s);
    t.chars().count() >= MIN_CIPHER_CHARS
        && t.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=-_".contains(&c))
        && !t.bytes().all(|c| c.is_ascii_digit())
}

/// 识别并尝试解密，成功时给出可复制的结果项（剪贴板建议与搜索共用）
pub fn detect_items(text: &str) -> Vec<Item> {
    if !looks_like_cipher(text) {
        return Vec::new();
    }
    let Some(d) = try_decrypt(text) else { return Vec::new() };
    *LAST.lock().unwrap() = Some(d.text.clone());
    vec![Item {
        id: format!("{ID}:copy"),
        title: codec::single_line(&d.text),
        subtitle: format!("RSA 解密成功（{} · {}）· 回车复制", d.key_name, d.padding),
        icon: "🔐".into(),
        score: SCORE,
    }]
}

impl Module for RsaDecrypt {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "RSA"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![CommandDef {
            key: "open",
            title: "RSA 解密",
            subtitle: "打开开发工具箱；粘贴密文到搜索框也会自动尝试解密",
            icon: "🔐",
            keywords: &["rsa", "解密", "jiemi", "decrypt"],
            view: None,
            hidden: false,
        }]
    }

    fn search(&self, query: &Query, _m: &mut FuzzyMatcher, _cfg: &AppConfig) -> Vec<Item> {
        detect_items(query.text())
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "copy" => {
                let text = LAST.lock().unwrap().clone().ok_or("结果已过期，请重新粘贴密文")?;
                let svc = app.state::<Arc<ClipboardService>>();
                svc.record_text(app, &text, "RSA 解密");
                svc.deliver(app, vec![Content::Text(text)], false)
            }
            "open" => crate::modules::toolbox::open(app, "rsa", crate::modules::toolbox::clipboard_text()),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

/// 设置页看到的密钥条目（只有名称，私钥本身不出钥匙串）
#[derive(Debug, Clone, Serialize)]
pub struct KeyInfo {
    pub name: String,
    /// 能否被正常解析（解析不了的密钥解密时会被跳过）
    pub valid: bool,
    /// 密钥位数
    pub bits: usize,
}

/// 文件里认出来的一条
#[derive(Debug, Clone)]
struct Entry {
    name: String,
    value: String,
}

/// 导入结果。四类分别给出名字，界面上才说得清谁进来了、谁没进来
#[derive(Debug, Default, Clone, Serialize)]
pub struct ImportResult {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    /// 钥匙串里已经有了，跳过
    pub skipped: Vec<String>,
    /// 值不像私钥的配置项，跳过（一个配置文件里混着别的项是常态）
    pub ignored: usize,
}

/// 私钥的 base64 开头。PKCS#8 / PKCS#1 的 DER 都是一个长 SEQUENCE，
/// 头两个字节必是 `30 82`（0x82 = 后面跟两字节长度），base64 出来就是 `MII`
const KEY_PREFIX: &str = "MII";

/// 最短的 base64 长度。512 位私钥约 450 字符，往下留点余量
const MIN_KEY_CHARS: usize = 300;

/// 值看着像不像一把私钥。开头 + 长度 + 字符集三道，
/// 挡住同一个文件里的 `timeout = 3000`、`url = https://…` 这类
fn looks_like_key(v: &str) -> bool {
    v.starts_with(KEY_PREFIX)
        && v.len() >= MIN_KEY_CHARS
        && v.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
}

/// 解析 `名字 = 私钥` 的配置文件。`#` / `!` 开头是注释。
/// 不像私钥的值直接丢掉，只回报丢了几个
fn parse_entries(raw: &str) -> (Vec<Entry>, usize) {
    let mut names = Vec::new();
    let mut values = Vec::new();
    let mut ignored = 0;
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            ignored += 1;
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || !looks_like_key(v) {
            ignored += 1;
            continue;
        }
        names.push(k.to_string());
        values.push(v.to_string());
    }
    let entries = short_names(&names)
        .into_iter()
        .zip(values)
        .map(|(name, value)| Entry { name, value })
        .collect();
    (entries, ignored)
}

/// 配置文件里的键常带一长串前缀（`RSA.privateKey.paymentForSAP`），
/// 末段互不重复时就只留末段——列表里看的是「哪把钥匙」，不是它在哪个配置文件里
fn short_names(keys: &[String]) -> Vec<String> {
    let shorts: Vec<String> =
        keys.iter().map(|k| k.rsplit('.').next().unwrap_or(k).trim().to_string()).collect();
    let distinct: std::collections::BTreeSet<&String> = shorts.iter().collect();
    if shorts.iter().all(|s| !s.is_empty()) && distinct.len() == shorts.len() {
        shorts
    } else {
        keys.to_vec()
    }
}

/// 决定每条的去向。纯函数，不碰钥匙串，方便单测。
///
/// - 钥匙串里已经有同样的内容（不管挂在哪个名字下）：跳过。
///   同一份配置导第二遍、或者键名改过一次，都不该再写一遍
/// - 同名但内容变了：更新——那是换过的密钥，不是重复
/// - 解析不了的：计入 ignored，不往钥匙串里塞
fn plan_import(
    entries: Vec<Entry>,
    current: &std::collections::BTreeMap<String, String>,
) -> (Vec<(String, String)>, ImportResult) {
    let mut write = Vec::new();
    let mut r = ImportResult::default();
    let mut used: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for e in entries {
        let value = e.value.trim().to_string();
        if parse_key(&value).is_none() {
            r.ignored += 1;
            continue;
        }
        // 同一个文件里重名的加序号
        let mut name = e.name.clone();
        let mut n = 2;
        while used.contains(&name) {
            name = format!("{} {n}", e.name);
            n += 1;
        }
        used.insert(name.clone());

        // 内容已经在钥匙串里（名字可能不一样）：重复导入，跳过
        if let Some((have, _)) = current.iter().find(|(_, pem)| pem.trim() == value) {
            r.skipped.push(have.clone());
            continue;
        }
        match current.get(&name) {
            Some(_) => {
                r.updated.push(name.clone());
                write.push((name, value));
            }
            None => {
                r.added.push(name.clone());
                write.push((name, value));
            }
        }
    }
    (write, r)
}

/// 展开开头的 `~`，让路径可以照抄文档里的写法
fn expand_home(p: &str) -> String {
    match p.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
        None => p.to_string(),
    }
}

/// 从一个 `名字 = 私钥` 的配置文件导入私钥到钥匙串
pub fn import_file(path: &std::path::Path) -> Result<ImportResult, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("读不到 {}：{e}", path.display()))?;
    let (entries, ignored) = parse_entries(&raw);
    if entries.is_empty() {
        return Err("这个文件里没有 `名字 = 私钥` 的行".into());
    }
    let mut keys = store::all();
    let (write, mut result) = plan_import(entries, &keys);
    result.ignored += ignored;
    if !write.is_empty() {
        keys.extend(write);
        store::save(&keys)?;
    }
    Ok(result)
}

pub mod commands {
    use super::*;
    use tauri::State;

    /// 设置页：列出已保存的私钥
    #[tauri::command]
    pub fn rsa_keys() -> Vec<KeyInfo> {
        store::all()
            .into_iter()
            .map(|(name, pem)| {
                let key = parse_key(&pem);
                KeyInfo {
                    name,
                    valid: key.is_some(),
                    bits: key.map_or(0, |k| k.size() * 8),
                }
            })
            .collect()
    }

    /// 添加 / 覆盖一个私钥；先校验能不能解析，解析不了直接拒绝
    #[tauri::command]
    pub fn rsa_add_key(name: String, pem: String) -> Result<(), String> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("请填写密钥名称".into());
        }
        let key = parse_key(&pem).ok_or("解析失败：需要 PKCS#8 或 PKCS#1 的 RSA 私钥（PEM 或裸 base64）")?;
        if key.size() < 64 {
            return Err("密钥太短，至少需要 512 位".into());
        }
        store::set(&name, pem.trim())
    }

    #[tauri::command]
    pub fn rsa_delete_key(name: String) -> Result<(), String> {
        store::delete(&name)
    }

    /// 边输边校验：返回位数，解析不了返回 null。
    /// 比「点保存才报错」好用——粘错一段自己就看得出来
    #[tauri::command]
    pub fn rsa_check_key(pem: String) -> Option<usize> {
        parse_key(&pem).map(|k| k.size() * 8)
    }

    /// 密钥文件在哪（设置页里标出来，出问题时知道该看哪个文件）
    #[tauri::command]
    pub fn rsa_key_file() -> String {
        store::file().to_string_lossy().into_owned()
    }

    /// 上次导入过的文件路径（界面预填，省得每次重敲）
    #[tauri::command]
    pub fn rsa_import_path(store: State<'_, crate::config::ConfigStore>) -> String {
        store.get().rsa_import_path.clone().unwrap_or_default()
    }

    /// 从 `名字 = 私钥` 的配置文件导入。
    /// 读文件 + 解析 + 写钥匙串都不快，放到阻塞线程池
    #[tauri::command]
    pub async fn rsa_import_file(
        path: String,
        app: AppHandle,
    ) -> Result<ImportResult, String> {
        let raw = path.trim().to_string();
        let file = std::path::PathBuf::from(expand_home(&raw));
        if !file.is_file() {
            return Err(format!("{} 不存在", file.display()));
        }
        let r = tauri::async_runtime::spawn_blocking(move || import_file(&file))
            .await
            .map_err(|e| e.to_string())??;
        // 导进来了才记路径——记一个导不出东西的路径没意义
        let store = app.state::<crate::config::ConfigStore>();
        let _ = store.update(|c| c.rsa_import_path = Some(raw.clone()));
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa_crate::rand_core::TryRng;

    /// 单测用的随机源：直接用系统 CSPRNG
    struct SysRandom;

    impl rsa_crate::rand_core::TryRng for SysRandom {
        type Error = core::convert::Infallible;
        fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
            let mut b = [0u8; 4];
            self.try_fill_bytes(&mut b)?;
            Ok(u32::from_ne_bytes(b))
        }
        fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
            let mut b = [0u8; 8];
            self.try_fill_bytes(&mut b)?;
            Ok(u64::from_ne_bytes(b))
        }
        fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
            // SAFETY: 往调用方提供的缓冲区里填满随机字节
            unsafe { libc::arc4random_buf(dst.as_mut_ptr() as *mut _, dst.len()) };
            Ok(())
        }
    }

    // 系统 CSPRNG 可以当密码学随机源用
    impl rsa_crate::rand_core::TryCryptoRng for SysRandom {}

    /// 测试用的 1024 位私钥（当场生成，不是任何真实环境的密钥）
    fn test_key() -> PrivateKey {
        PrivateKey::new(&mut SysRandom, 1024).unwrap()
    }

    #[test]
    fn parses_pem_and_bare_base64() {
        use rsa_crate::pkcs8::EncodePrivateKey;
        let key = test_key();
        let pem = key.to_pkcs8_pem(rsa_crate::pkcs8::LineEnding::LF).unwrap();
        assert!(parse_key(&pem).is_some());
        // 裸 base64（去掉 PEM 头尾）也要能认
        let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
        assert!(parse_key(&body).is_some());
        assert!(parse_key("不是密钥").is_none());
        assert!(parse_key("").is_none());
    }

    #[test]
    fn decrypts_single_and_segmented_ciphertext() {
        use rsa_crate::traits::PrivateKeyParts;
        let key = test_key();
        let pub_key = key.to_public_key();
        let mut rng = SysRandom;
        let _ = key.d();

        // 单段
        let plain = "订单号 20240301123456789012";
        let cipher = pub_key.encrypt(&mut rng, Pkcs1v15Encrypt, plain.as_bytes()).unwrap();
        assert_eq!(decrypt_all(&key, &cipher, "PKCS#1 v1.5").unwrap(), plain);

        // 分段：两段密文拼在一起（每段都要够长，太短的会被 plausible_plaintext 挡掉）
        let a = pub_key.encrypt(&mut rng, Pkcs1v15Encrypt, b"segment-a").unwrap();
        let b = pub_key.encrypt(&mut rng, Pkcs1v15Encrypt, b"segment-b").unwrap();
        let joined: Vec<u8> = a.iter().chain(b.iter()).copied().collect();
        assert_eq!(decrypt_all(&key, &joined, "PKCS#1 v1.5").unwrap(), "segment-asegment-b");

        // OAEP
        let c = pub_key.encrypt(&mut rng, Oaep::<sha1::Sha1>::new(), plain.as_bytes()).unwrap();
        assert_eq!(decrypt_all(&key, &c, "OAEP(SHA-1)").unwrap(), plain);

        // 长度不是模长整数倍
        assert!(decrypt_all(&key, &cipher[..cipher.len() - 1], "PKCS#1 v1.5").is_none());
    }

    /// v1.5 永远不会报「解密失败」（implicit rejection 返回伪随机数据），
    /// 所以必须靠 plausible_plaintext 拦住噪音。这里用大量随机密文验证误报率。
    #[test]
    fn noise_is_not_reported_as_plaintext() {
        let key = test_key();
        let size = key.size();
        let mut rng = SysRandom;
        let mut false_positives = 0;
        const TRIALS: usize = 300;
        for _ in 0..TRIALS {
            let mut noise = vec![0u8; size];
            rng.try_fill_bytes(&mut noise).unwrap();
            // 保证小于模数，是个合法的密文输入
            noise[0] = 0;
            if let Some(text) = decrypt_all(&key, &noise, "PKCS#1 v1.5") {
                false_positives += 1;
                println!("误报: {text:?}");
            }
        }
        // 实测误报率约 0.005%，300 次里期望 0.015 次；放到 2 次已是极宽松的上界
        assert!(false_positives <= 2, "300 次随机密文里误报了 {false_positives} 次，门槛可能失效了");
    }

    /// 扫一遍阈值：看伪随机数据能凑出多长的「合法 UTF-8 且无控制字符」串，
    /// 据此决定 plausible_plaintext 的门槛该设在哪。
    #[test]
    #[ignore = "阈值标定，跑得久"]
    fn calibrate_threshold() {
        let key = test_key();
        let size = key.size();
        let mut rng = SysRandom;
        let mut by_bytes = std::collections::BTreeMap::new();
        let mut total = 0;
        const TRIALS: usize = 20_000;
        for _ in 0..TRIALS {
            let mut noise = vec![0u8; size];
            rng.try_fill_bytes(&mut noise).unwrap();
            noise[0] = 0;
            let Ok(out) = key.decrypt(Pkcs1v15Encrypt, &noise) else { continue };
            let Ok(text) = String::from_utf8(out) else { continue };
            if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
                continue;
            }
            total += 1;
            *by_bytes.entry(text.len()).or_insert(0) += 1;
        }
        println!("{TRIALS} 次随机密文中，解出「合法 UTF-8 且无控制字符」的共 {total} 次");
        println!("按字节长度分布：{by_bytes:?}");
        let mut cum = 0;
        for (len, n) in by_bytes.iter().rev() {
            cum += n;
            println!("  字节数 >= {len}: {cum} 次（误报率 {:.5}%）", cum as f64 * 100.0 / TRIALS as f64);
        }
    }

    #[test]
    fn plaintext_plausibility() {
        assert!(plausible_plaintext("20240301123456789012"));
        assert!(plausible_plaintext("{\"a\": 1}\n"));
        assert!(plausible_plaintext("订单已支付"));
        // 中文三个字就有 9 字节，够
        assert!(plausible_plaintext("已支付"));
        // 这几个是实测中 implicit rejection 真的吐出来过的碎片
        assert!(!plausible_plaintext(""));
        assert!(!plausible_plaintext("η"));
        assert!(!plausible_plaintext("xښr"));
        assert!(!plausible_plaintext("abc"));
        // 够长但带控制字符的也不认
        assert!(!plausible_plaintext("abcdefgh\u{1}"));
    }

    /// 建一把测试密钥的裸 base64（配置文件里就是这么写的）
    fn test_key_b64() -> String {
        use rsa_crate::pkcs8::EncodePrivateKey;
        let pem = test_key().to_pkcs8_pem(rsa_crate::pkcs8::LineEnding::LF).unwrap().to_string();
        pem.lines().filter(|l| !l.starts_with("-----")).collect()
    }

    /// 值得像私钥才收：开头 MII、够长、base64 字符集
    #[test]
    fn only_key_shaped_values_are_taken() {
        let b64 = test_key_b64();
        assert!(looks_like_key(&b64));
        // 同一个配置文件里混着的普通配置项
        assert!(!looks_like_key("3000"));
        assert!(!looks_like_key("https://example.com/pay"));
        // 开头不对
        assert!(!looks_like_key(&format!("AAA{}", &b64[3..])));
        // 够长但掺了 base64 之外的字符
        assert!(!looks_like_key(&format!("{}!", &b64[..b64.len() - 1])));
        // 开头对但太短
        assert!(!looks_like_key("MIIabc"));
    }

    /// `名字 = 私钥` 的配置文件：键名常带长前缀，末段唯一时只留末段
    #[test]
    fn reads_properties_style_files() {
        let b64 = test_key_b64();
        let raw = format!(
            "# 注释\n\nRSA.privateKey.paymentForSAP = {b64}\nRSA.privateKey.paymentForOms={b64}\n\
             timeout = 3000\npay.url = https://example.com\n没有等号的一行\n"
        );
        let (got, ignored) = parse_entries(&raw);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "paymentForSAP");
        assert_eq!(got[1].name, "paymentForOms");
        assert!(parse_key(&got[0].value).is_some());
        // timeout / pay.url / 没有等号的那行：三条都跳过
        assert_eq!(ignored, 3);

        // 末段重名时退回完整键名，免得两把钥匙挤成一个名字
        let (got, _) = parse_entries(&format!("a.key = {b64}\nb.key = {b64}\n"));
        assert_eq!(got.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["a.key", "b.key"]);
    }

    /// 导入的分流逻辑：重复的跳过、换过的更新、没见过的新增
    #[test]
    fn import_plan_sorts_entries() {
        let a = test_key_b64();
        let b = test_key_b64();

        let mut current = std::collections::BTreeMap::new();
        current.insert("支付网关".to_string(), a.clone());
        current.insert("老的".to_string(), a.clone());

        let entries = vec![
            // 同名同内容：重复导入，跳过
            Entry { name: "支付网关".into(), value: a.clone() },
            // 名字变了但内容是钥匙串里已有的那把：也是重复，跳过（报原来的名字）
            Entry { name: "换了个名字".into(), value: a.clone() },
            // 同名、内容变了：换过的密钥，更新
            Entry { name: "老的".into(), value: b.clone() },
            // 没见过的
            Entry { name: "结算".into(), value: b.clone() },
        ];
        let (write, r) = plan_import(entries, &current);
        assert_eq!(r.skipped, ["支付网关", "支付网关"]);
        assert_eq!(r.updated, ["老的"]);
        // 「结算」和「老的」内容一样，但一个是更新一个是新增，两条都要写
        assert_eq!(r.added, ["结算"]);
        assert_eq!(r.ignored, 0);
        assert_eq!(write.len(), 2);
        assert!(write.iter().all(|(n, _)| n != "支付网关"));
    }

    /// 解析不了的不往钥匙串里塞
    #[test]
    fn import_plan_drops_unparsable_values() {
        let current = std::collections::BTreeMap::new();
        // 形状对（MII 开头、够长、base64），但不是真的私钥
        let fake = format!("MII{}", "A".repeat(400));
        let (write, r) = plan_import(vec![Entry { name: "假的".into(), value: fake }], &current);
        assert!(write.is_empty());
        assert_eq!(r.ignored, 1);
        assert!(r.added.is_empty());
    }

    /// 坏文件要给得出人话
    #[test]
    fn import_rejects_unreadable_files() {
        let path = std::env::temp_dir().join("wtools-rsa-import-test.properties");
        std::fs::write(&path, "timeout = 3000\n没有密钥\n").unwrap();
        let err = import_file(&path).unwrap_err();
        assert!(err.contains("名字 = 私钥"), "{err}");
        let _ = std::fs::remove_file(&path);
        // 文件不在时也不该 panic
        let err = import_file(std::path::Path::new("/nope/keys.properties")).unwrap_err();
        assert!(err.contains("读不到"), "{err}");
    }

    /// 拿本机真实的密钥文件走一遍解析（只打印名字和位数，不打印私钥）
    #[test]
    #[ignore = "需要指定文件：WTOOLS_KEY_FILE=... cargo test -- --ignored"]
    fn parses_a_real_key_file() {
        let Ok(p) = std::env::var("WTOOLS_KEY_FILE") else { return };
        let raw = std::fs::read_to_string(&p).unwrap();
        let (entries, ignored) = parse_entries(&raw);
        println!("认出 {} 条（跳过 {ignored} 行）：", entries.len());
        for e in &entries {
            let bits = parse_key(&e.value)
                .map_or("解析不了".to_string(), |k| format!("RSA {} 位", k.size() * 8));
            println!("  {} · {bits}", e.name);
        }
        assert!(entries.iter().all(|e| parse_key(&e.value).is_some()), "有条目解析不了");
    }

    #[test]
    fn expands_leading_tilde() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(expand_home("~/a.properties"), format!("{home}/a.properties"));
        assert_eq!(expand_home("/abs/a.properties"), "/abs/a.properties");
    }

    /// 密文多半是从 JSON 响应或日志里抄出来的：斜杠被转成 `\/`，
    /// 可能还裹着引号、中间折了行。这些都要能认出来并解开
    #[test]
    fn accepts_ciphertext_copied_out_of_json() {
        let key = test_key();
        let pub_key = key.to_public_key();
        let plain = "订单号 20240301123456";
        let cipher =
            pub_key.encrypt(&mut SysRandom, Pkcs1v15Encrypt, plain.as_bytes()).unwrap();
        let b64 = codec::b64_encode(&cipher);
        assert!(looks_like_cipher(&b64));

        // JSON 库（PHP / Jackson 一类）会把 / 转义成 \/
        let escaped = format!("\"{}\"", b64.replace('/', "\\/"));
        assert!(looks_like_cipher(&escaped), "带转义的密文没认出来");
        assert_eq!(normalize_cipher(&escaped), b64);
        assert_eq!(
            decrypt_all(&key, &codec::b64_decode(&normalize_cipher(&escaped)).unwrap(), "PKCS#1 v1.5")
                .unwrap(),
            plain
        );

        // 从日志里抄出来的常常折了行
        let wrapped = b64
            .as_bytes()
            .chunks(64)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(looks_like_cipher(&wrapped));
        assert_eq!(normalize_cipher(&wrapped), b64);
    }

    #[test]
    fn cipher_shape_detection() {
        assert!(!looks_like_cipher("短的"));
        assert!(!looks_like_cipher(&"1".repeat(200)));
        assert!(looks_like_cipher(&"A".repeat(172)));
        assert!(!looks_like_cipher(&"A".repeat(171)));
        assert!(!looks_like_cipher(&"中".repeat(200)));
    }

}
