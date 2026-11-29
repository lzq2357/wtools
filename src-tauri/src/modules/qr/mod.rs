//! 二维码：把文本 / 链接生成二维码，或识别图片里的二维码
//!
//! 生成的是 SVG（矢量、无额外依赖），在独立的小窗口里显示，可复制为图片或存成文件。
//! 识别走系统 Vision 的条码检测，和 OCR 同一套 API，不需要第三方库。
//!
//! 对应 ztools「超级剪贴板」里的二维码功能。

use crate::config::AppConfig;
use super::{CommandDef, Item, Module};
use crate::matcher::{FuzzyMatcher, Query};
use crate::modules::clipboard::pasteboard::{self, Content};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

pub struct Qr;

const ID: &str = "qr";

/// 识别到的建议排在普通搜索结果前面
const SCORE: u32 = 9_400;

/// 二维码能编码的内容长度上限（再长就超出版本 40 的容量了）
const MAX_LEN: usize = 1500;

/// 待显示的内容：窗口刚创建时前端还没开始监听，由 `window` 暂存、前端加载完主动来取
#[derive(Debug, Clone, Serialize)]
pub struct Pending {
    /// make（生成）或 decode（识别）
    tab: String,
    text: String,
}

/// 生成二维码 SVG
pub fn to_svg(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("内容为空".into());
    }
    if text.len() > MAX_LEN {
        return Err(format!("内容太长（{} 字节，上限 {MAX_LEN}）", text.len()));
    }
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|e| format!("生成失败: {e}"))?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .dark_color(qrcode::render::svg::Color("#000000"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .build();
    // 去掉 XML 声明：这段 SVG 要内联进 HTML，带 <?xml?> 会被当成注释
    Ok(match svg.find("<svg") {
        Some(i) => svg[i..].to_string(),
        None => svg,
    })
}

/// 打开二维码窗口，直接生成某段内容
pub fn open(app: &AppHandle, text: &str) -> Result<(), String> {
    // 先验证能不能编码，不能就别开窗了
    to_svg(text)?;
    open_tab(app, "make", text.to_string())
}

/// 打开二维码窗口并切到某个页签
pub fn open_tab(app: &AppHandle, tab: &str, text: String) -> Result<(), String> {
    let pending = Pending { tab: tab.to_string(), text };
    crate::window::open_with(app, &crate::window::QR, pending)
}

/// 识别图片里的二维码 / 条码，返回所有识别到的内容
#[cfg(target_os = "macos")]
pub fn decode(png: &[u8]) -> Result<Vec<String>, String> {
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::AnyThread;
    use objc2_foundation::{NSArray, NSData, NSDictionary};
    use objc2_vision::{VNDetectBarcodesRequest, VNImageRequestHandler, VNRequest};

    autoreleasepool(|_| {
        let data = NSData::with_bytes(png);
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &data,
            &NSDictionary::new(),
        );
        // SAFETY: 只是创建请求对象并在本线程使用，参数全部由 Vision 管理
        let request = unsafe { VNDetectBarcodesRequest::new() };
        let as_request: Retained<VNRequest> = Retained::into_super(Retained::into_super(request.clone()));
        handler
            .performRequests_error(&NSArray::from_retained_slice(&[as_request]))
            .map_err(|e| format!("识别失败: {}", e.localizedDescription()))?;
        let mut out = Vec::new();
        // SAFETY: performRequests 返回后结果已就绪
        if let Some(results) = unsafe { request.results() } {
            for obs in results.iter() {
                if let Some(s) = unsafe { obs.payloadStringValue() } {
                    let s = s.to_string();
                    if !s.is_empty() && !out.contains(&s) {
                        out.push(s);
                    }
                }
            }
        }
        Ok(out)
    })
}

#[cfg(not(target_os = "macos"))]
pub fn decode(_png: &[u8]) -> Result<Vec<String>, String> {
    Err("当前系统不支持二维码识别".into())
}

/// 剪贴板里的图片（没有图片时为 None）
fn clipboard_image() -> Option<Vec<u8>> {
    match pasteboard::read()? {
        Content::Image { png, .. } => Some(png),
        _ => None,
    }
}

/// 剪贴板里的文本
fn clipboard_text() -> Option<String> {
    match pasteboard::peek()? {
        pasteboard::Peek::Text(s) => Some(s),
        _ => None,
    }
}

/// 给内容识别建议用：这段文本可以生成二维码
pub fn make_item(subtitle: &str) -> Item {
    Item {
        id: format!("{ID}:make-clipboard"),
        title: "生成二维码".into(),
        subtitle: subtitle.into(),
        icon: "🔳".into(),
        score: SCORE,
    }
}

/// 给内容识别建议用：剪贴板里的图片可以识别二维码
pub fn decode_item() -> Item {
    Item {
        id: format!("{ID}:decode"),
        title: "识别二维码".into(),
        subtitle: "识别剪贴板图片里的二维码".into(),
        icon: "🔍".into(),
        score: SCORE,
    }
}

/// 搜索框里输入的待编码内容（`qr <内容>`）
static INPUT: Mutex<Option<String>> = Mutex::new(None);

impl Module for Qr {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "二维码"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![
            CommandDef {
                key: "make-clipboard",
                title: "生成二维码",
                subtitle: "qr <内容>；不带内容时用剪贴板里的文本",
                icon: "🔳",
                keywords: &["qrcode", "qr", "二维码", "erweima", "扫码"],
                view: None,
                hidden: false,
            },
            CommandDef {
                key: "decode",
                title: "识别二维码",
                subtitle: "识别剪贴板图片里的二维码",
                icon: "🔍",
                keywords: &["qrcode", "decode", "识别二维码", "扫码", "saoma"],
                view: None,
                hidden: false,
            },
        ]
    }

    /// `qr <内容>` / `二维码 <内容>`：直接拿后面的内容生成
    fn search(&self, query: &Query, _m: &mut FuzzyMatcher, _cfg: &AppConfig) -> Vec<Item> {
        let text = query.text();
        let Some((head, rest)) = text.split_once(char::is_whitespace) else {
            *INPUT.lock().unwrap() = None;
            return Vec::new();
        };
        let rest = rest.trim();
        let head = head.to_lowercase();
        if rest.is_empty() || !matches!(head.as_str(), "qr" | "qrcode" | "二维码" | "erweima") {
            *INPUT.lock().unwrap() = None;
            return Vec::new();
        }
        *INPUT.lock().unwrap() = Some(rest.to_string());
        vec![Item {
            id: format!("{ID}:make-input"),
            title: format!("生成二维码：{rest}"),
            subtitle: "回车显示二维码".into(),
            icon: "🔳".into(),
            score: SCORE,
        }]
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "make-input" => {
                let text = INPUT.lock().unwrap().clone().ok_or("没有要生成的内容")?;
                open(app, &text)
            }
            "make-clipboard" => {
                let text = clipboard_text().ok_or("剪贴板里没有文本")?;
                open(app, &text)
            }
            // 打开页面的识别页：在那儿能看到识别结果、也能换一张图
            "decode" => open_tab(app, "decode", String::new()),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

pub mod commands {
    use super::*;

    /// 边打边预览：内容 → SVG。内容为空时返回空串而不是报错（刚清空输入框不该飘红）
    #[tauri::command]
    pub fn qr_svg(text: String) -> Result<String, String> {
        if text.trim().is_empty() {
            return Ok(String::new());
        }
        super::to_svg(&text)
    }

    /// 识别剪贴板里的图片
    #[tauri::command]
    pub fn qr_decode_clipboard() -> Result<Vec<String>, String> {
        let png = clipboard_image().ok_or("剪贴板里没有图片")?;
        super::decode(&png)
    }

    /// 选一张图片来识别；用户取消时返回 None
    #[tauri::command]
    pub async fn qr_decode_file() -> Result<Option<Vec<String>>, String> {
        let path = tauri::async_runtime::spawn_blocking(|| {
            let out = std::process::Command::new("osascript")
                .args([
                    "-e",
                    r#"POSIX path of (choose file with prompt "选择含二维码的图片" of type {"public.image"})"#,
                ])
                .output()
                .map_err(|e| e.to_string())?;
            // 用户取消时 osascript 以非零退出
            if !out.status.success() {
                return Ok::<Option<String>, String>(None);
            }
            Ok(Some(String::from_utf8_lossy(&out.stdout).trim().to_string()))
        })
        .await
        .map_err(|e| e.to_string())??;
        let Some(path) = path else { return Ok(None) };
        let data = std::fs::read(&path).map_err(|e| format!("读取失败: {e}"))?;
        super::decode(&data).map(Some)
    }

    /// 把前端画好的 PNG（base64）写进剪贴板
    #[tauri::command]
    pub fn qr_copy_png(base64: String, app: AppHandle) -> Result<(), String> {
        let png = crate::modules::codec::b64_decode(&base64).ok_or("图片数据无效")?;
        let svc = app.state::<std::sync::Arc<crate::modules::clipboard::ClipboardService>>();
        svc.deliver(&app, vec![Content::Image { png, width: 0, height: 0 }], false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_is_generated() {
        let svg = to_svg("https://example.com").unwrap();
        assert!(svg.starts_with("<svg"), "内联进 HTML 的 SVG 不能带 XML 声明");
        assert!(svg.contains("</svg>"));
        assert!(to_svg("").is_err());
        assert!(to_svg(&"x".repeat(MAX_LEN + 1)).is_err());
    }

    #[test]
    fn prefix_only_triggers_with_content() {
        let m = &mut FuzzyMatcher::new();
        assert_eq!(Qr.search(&Query::new("qr https://a.com"), m, &AppConfig::default()).len(), 1);
        assert_eq!(Qr.search(&Query::new("二维码 你好"), m, &AppConfig::default()).len(), 1);
        assert!(Qr.search(&Query::new("qr"), m, &AppConfig::default()).is_empty());
        assert!(Qr.search(&Query::new("safari 浏览器"), m, &AppConfig::default()).is_empty());
    }

    #[test]
    #[ignore = "调用系统 Vision 识别"]
    fn generate_then_decode() {
        // 用系统命令把 SVG 转成 PNG 再识别，验证生成的二维码确实可被扫出来
        let text = "https://wtools.example.com/?a=1";
        let svg = to_svg(text).unwrap();
        let dir = std::env::temp_dir();
        let svg_path = dir.join("wtools-qr-test.svg");
        let png_path = dir.join("wtools-qr-test.png");
        std::fs::write(&svg_path, &svg).unwrap();
        let ok = std::process::Command::new("qlmanage")
            .args(["-t", "-s", "600", "-o"])
            .arg(&dir)
            .arg(&svg_path)
            .output()
            .is_ok();
        assert!(ok, "需要 qlmanage 把 SVG 转成 PNG");
        let produced = dir.join("wtools-qr-test.svg.png");
        let png = std::fs::read(&produced).or_else(|_| std::fs::read(&png_path)).unwrap();
        let found = decode(&png).unwrap();
        println!("识别到: {found:?}");
        assert!(found.iter().any(|s| s == text));
    }
}
