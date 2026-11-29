//! 注册成 macOS 服务：访达右键 →「服务」里出现「复制绝对路径」「新建文本文件」
//!
//! 真正的顶级右键菜单项要 FinderSync 扩展（独立的扩展 target），这里用系统服务实现。
//! 方法名与 Info.plist 里的 NSMessage 一一对应。

use super::*;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, AnyThread};
use objc2_app_kit::{NSApplication, NSPasteboard, NSPasteboardTypeFileURL};
use objc2_foundation::{NSArray, NSString, NSURL};
use std::sync::OnceLock;

/// 服务处理函数要用的 AppHandle
static APP: OnceLock<AppHandle> = OnceLock::new();

/// 从服务传来的剪贴板里取文件路径
fn paths_from(pboard: &NSPasteboard) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Some(items) = pboard.pasteboardItems() else { return out };
    for item in items.iter() {
        let Some(s) = item.stringForType(unsafe { NSPasteboardTypeFileURL }) else { continue };
        if let Some(url) = NSURL::URLWithString(&s) {
            if let Some(p) = url.path() {
                out.push(PathBuf::from(p.to_string()));
            }
        }
    }
    out
}

define_class!(
    /// 服务提供者：方法名与 Info.plist 里的 NSMessage 对应
    #[unsafe(super(NSObject))]
    #[name = "WtoolsFinderService"]
    struct Provider;

    impl Provider {
        /// 复制绝对路径：右键选中的文件；右键空白处时退回问访达当前选中项，
        /// 仍然什么都没有就复制当前文件夹（和搜索框那条命令口径一致）
        #[unsafe(method(copyPath:userData:error:))]
        fn copy_path(&self, pboard: &NSPasteboard, _user_data: *mut NSString, _error: *mut *mut NSString) {
            let Some(app) = APP.get() else { return };
            let mut paths = paths_from(pboard);
            if paths.is_empty() {
                paths = super::selection().unwrap_or_default();
            }
            let paths = match super::resolve_paths(paths, super::current_folder) {
                Ok(p) => p,
                Err(e) => {
                    crate::log!("[finder] 复制路径失败: {e}");
                    return;
                }
            };
            if let Err(e) = super::copy_paths(app, &paths) {
                crate::log!("[finder] 复制路径失败: {e}");
            }
        }

        /// 新建文本文件：右键的是文件夹就建在里面，是文件就建在同级
        #[unsafe(method(newTextFile:userData:error:))]
        fn new_text_file(&self, pboard: &NSPasteboard, _user_data: *mut NSString, _error: *mut *mut NSString) {
            let dir = paths_from(pboard)
                .into_iter()
                .find_map(|p| {
                    if p.is_dir() {
                        Some(p)
                    } else {
                        p.parent().map(Path::to_path_buf)
                    }
                })
                .or_else(|| super::current_folder().ok());
            let Some(dir) = dir else { return };
            if let Err(e) = super::new_text_file(&dir) {
                crate::log!("[finder] 新建文本失败: {e}");
            }
        }
    }
);

/// 启动时调用：把服务提供者挂到 NSApp 上，并让系统重新扫描一次服务列表
pub fn setup(app: &AppHandle) {
    let _ = APP.set(app.clone());
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        crate::log!("[finder] 注册服务需要在主线程");
        return;
    };
    let provider: Retained<Provider> = unsafe { msg_send![Provider::alloc(), init] };
    let ns_app = NSApplication::sharedApplication(mtm);
    // SAFETY: provider 一直存活（下面 forget），NSApp 只持有弱引用
    unsafe { ns_app.setServicesProvider(Some(&provider)) };
    std::mem::forget(provider);
    // 系统缓存着服务列表，应用换过位置后需要重新扫描才能在右键菜单里看到
    std::thread::spawn(|| {
        let _ = std::process::Command::new("/System/Library/CoreServices/pbs")
            .arg("-update")
            .output();
    });
    let _ = NSArray::<NSString>::new();
}
