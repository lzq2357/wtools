//! 不抢焦点的浮层：搜索框、收藏 / 剪贴板面板、截图遮罩共用的那一层。
//!
//! 这三样东西都是「在别的应用上面盖一块」，要做的是同一件事：
//! **摆到眼前这个桌面的最前面、拿到键盘，但不激活 wtools。**
//!
//! 不激活是关键。激活应用的代价是系统可能切桌面——wtools 只要在别的桌面开着一个窗口
//! （设置、JSON……），一激活系统就把你带过去；浮层倒是跟来了，底下却已经不是原来那个应用。
//! 而且不激活，前台应用的身份就没变，回车才能直接粘到它里面。
//!
//! 以前三处各写各的，用了三套不同的桌面策略，「截图不上屏」「收藏留在别的桌面」
//! 「叫不过来」都出在这一层。现在只有这一份，行为差别只剩 [`Stay`] 一个参数。
//!
//! 这里的函数都只能在主线程调。

#![cfg(target_os = "macos")]

use objc2::MainThreadOnly;
use objc2_app_kit::{NSPanel, NSWindowCollectionBehavior as B};
use std::time::Duration;
use tauri::{AppHandle, WebviewWindow};

/// 叫出来之后，浮层留在哪些桌面上
#[derive(Clone, Copy, PartialEq)]
pub enum Stay {
    /// 就留在叫出它的那个桌面，不跟着切（搜索框、收藏 / 剪贴板面板）
    Here,
    /// 每个桌面都在，而且不随「调度中心」挪动（截图遮罩：它就是那块屏幕的一张定格画面）
    Everywhere,
}

/// 被叫出来后，隔多久从「每个桌面都在」收回成「就在这个桌面」。
///
/// 必须真的隔一会儿：放开和收回要是挤在同一拍里，窗口服务器根本来不及把它挪过来——
/// 实测面板原地不动，还留在上次用它的那个桌面上
const SETTLE_AFTER: Duration = Duration::from_millis(300);

objc2::define_class!(
    /// 浮层用的面板类。
    ///
    /// 关键是 `NonactivatingPanel` 样式（见 [`adopt`]）：这种面板**不激活所属应用就能成为
    /// 键盘焦点窗口**。无边框窗口默认 `canBecomeKeyWindow` 为 false，必须重写，
    /// 否则输入框收不到按键。
    #[unsafe(super(NSPanel))]
    #[name = "WtoolsPanel"]
    #[thread_kind = MainThreadOnly]
    struct Panel;

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        /// 不抢「主窗口」身份：主窗口会让系统认为应用被激活了
        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

/// 把一个 Tauri 窗口换成非激活面板。窗口建好之后调一次
pub fn adopt(win: &WebviewWindow) {
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSWindow, NSWindowStyleMask};
    let Some(ns) = crate::mac::ns_window(win) else { return };

    // Tauri 建出来的是 NSWindow，运行时换成我们的 NSPanel 子类。
    // SAFETY: Panel 继承自 NSPanel、NSPanel 继承自 NSWindow，
    // 没有新增实例变量，内存布局与原对象一致
    unsafe {
        objc2::ffi::object_setClass(
            ns as *const NSWindow as *mut AnyObject,
            <Panel as objc2::ClassType>::class() as *const _ as *mut _,
        );
    }
    ns.setStyleMask(ns.styleMask() | NSWindowStyleMask::NonactivatingPanel);
    // 面板默认「所属应用不在前台就自动藏起来」。浮层恰恰是在 wtools 不在前台时用的，
    // 什么时候收由我们自己定，不能让系统替我们收
    ns.setHidesOnDeactivate(false);
}

/// 把浮层叫到眼前：出现在当前桌面（全屏应用的桌面也算）的最前面，并拿到键盘。
///
/// 做法是先放开成「每个桌面都在」——这样不管它原来留在哪儿、是不是藏着，
/// 眼前这个桌面上都有它——摆上来，[`Stay::Here`] 的再收回去。
///
/// 试过的别的路子，都不行：
/// - `set_focus()`：会激活应用，见模块说明
/// - `MoveToActiveSpace`：wtools 不在前台时不管用，orderFront 了也还留在原来的桌面，
///   先 orderOut 再摆也一样
pub fn summon(app: &AppHandle, win: &WebviewWindow, stay: Stay) {
    let Some(ns) = crate::mac::ns_window(win) else { return };
    ns.setCollectionBehavior(everywhere(stay));
    // orderFrontRegardless：应用不在前台时也照样摆到最前（普通的 orderFront 会被拖到
    // 「下次激活」才执行，表现就是按了没反应、切一下应用它才冒出来）
    ns.orderFrontRegardless();
    ns.makeKeyWindow();
    if stay == Stay::Here {
        let (w, h) = (win.clone(), app.clone());
        std::thread::spawn(move || {
            std::thread::sleep(SETTLE_AFTER);
            let _ = h.run_on_main_thread(move || {
                if let Some(ns) = crate::mac::ns_window(&w) {
                    ns.setCollectionBehavior(B::FullScreenAuxiliary | B::IgnoresCycle);
                }
            });
        });
    }
}

fn everywhere(stay: Stay) -> B {
    let base = B::CanJoinAllSpaces | B::FullScreenAuxiliary | B::IgnoresCycle;
    match stay {
        Stay::Here => base,
        Stay::Everywhere => base | B::Stationary,
    }
}

/// 浮层在不在眼前这个桌面上
pub fn on_active_space(win: &WebviewWindow) -> bool {
    crate::mac::ns_window(win).is_some_and(|ns| ns.isOnActiveSpace())
}

/// 浮层就在手边：可见、在当前桌面上、而且正拿着键盘。
/// 快捷键据此决定这一下是「收起」还是「叫过来」
pub fn at_hand(win: &WebviewWindow) -> bool {
    win.is_visible().unwrap_or(false)
        && crate::mac::ns_window(win).is_some_and(|ns| ns.isOnActiveSpace() && ns.isKeyWindow())
}

/// 整个应用隐藏着（比如在设置窗口里按过 ⌘H）就取消隐藏，但不激活它。
/// 隐藏着的应用，窗口怎么摆都不上屏；而普通的取消隐藏会顺带激活应用
pub fn unhide_app_quietly() {
    use objc2_app_kit::NSApplication;
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else { return };
    let ns = NSApplication::sharedApplication(mtm);
    if ns.isHidden() {
        ns.unhideWithoutActivation();
    }
}
