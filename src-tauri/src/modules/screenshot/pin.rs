//! 贴图：把截下来的那块钉成一个置顶小窗，对照着写东西用。
//!
//! 每张贴图一个窗口（`pin-1`、`pin-2`……），PNG 字节存在这里，窗口加载完来取；
//! 窗口关掉时把字节放掉。贴图**不激活应用**：它是给你边看边在别处打字用的，
//! 钉上去的那一刻不该把键盘从你正在用的应用手里拿走。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder, WindowEvent};

pub const PREFIX: &str = "pin-";

static NEXT: AtomicU64 = AtomicU64::new(1);
static IMAGES: Mutex<Option<HashMap<String, Vec<u8>>>> = Mutex::new(None);

/// 贴图窗口四周留给阴影和描边的边距（逻辑像素）。和 pin 页面的 CSS 对应
const MARGIN: f64 = 6.0;

/// 钉一张图。`x, y, w, h` 是选区在屏幕上的位置（逻辑像素，全局坐标、原点在主屏左上）
pub fn open(app: &AppHandle, png: Vec<u8>, x: f64, y: f64, w: f64, h: f64) -> Result<String, String> {
    let label = format!("{PREFIX}{}", NEXT.fetch_add(1, Ordering::SeqCst));
    IMAGES.lock().unwrap().get_or_insert_with(HashMap::new).insert(label.clone(), png);
    let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("pin.html".into()))
        .title("wtools 贴图")
        // 贴图盖在原位：往外扩一圈边距，图本身就正好落在截取的地方
        .position(x - MARGIN, y - MARGIN)
        .inner_size(w + MARGIN * 2.0, h + MARGIN * 2.0)
        .decorations(false)
        .resizable(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        // 钉上去不抢键盘
        .focused(false)
        .build();
    let win = match built {
        Ok(w) => w,
        Err(e) => {
            drop_image(&label);
            return Err(e.to_string());
        }
    };
    #[cfg(target_os = "macos")]
    if let Some(ns) = crate::mac::ns_window(&win) {
        use objc2_app_kit::NSWindowCollectionBehavior;
        // 切桌面、进全屏应用时贴图跟着走——钉住的意思就是一直在眼前
        ns.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        ns.orderFrontRegardless();
    }
    // 不管怎么关的（双击、Esc、退出应用），字节都跟着放掉
    let gone = label.clone();
    win.on_window_event(move |e| {
        if matches!(e, WindowEvent::Destroyed) {
            drop_image(&gone);
            crate::log!("[pin] {gone} 关闭，还剩 {} 张", count());
        }
    });
    crate::log!("[pin] {label} 钉在 ({x:.0},{y:.0}) {w:.0}×{h:.0}，共 {} 张", count());
    Ok(label)
}

/// 窗口来取自己的图。取走不删：页面刷新（开发时热更新）还要能再取
pub fn image(label: &str) -> Option<Vec<u8>> {
    IMAGES.lock().unwrap().as_ref()?.get(label).cloned()
}

fn drop_image(label: &str) {
    if let Some(m) = IMAGES.lock().unwrap().as_mut() {
        m.remove(label);
    }
}

fn count() -> usize {
    IMAGES.lock().unwrap().as_ref().map_or(0, HashMap::len)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 图存进去能取到，放掉之后取不到；取一次不会把它拿空
    #[test]
    fn images_live_until_dropped() {
        IMAGES.lock().unwrap().get_or_insert_with(HashMap::new).insert("pin-t".into(), vec![1, 2, 3]);
        assert_eq!(image("pin-t"), Some(vec![1, 2, 3]));
        assert_eq!(image("pin-t"), Some(vec![1, 2, 3]), "取走不删，刷新还要能再取");
        drop_image("pin-t");
        assert_eq!(image("pin-t"), None);
        assert_eq!(image("pin-不存在"), None);
    }
}
