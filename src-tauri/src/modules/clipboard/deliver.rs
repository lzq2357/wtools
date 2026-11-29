//! 把内容送出去：写进系统剪贴板，或者粘到当前应用里。
//!
//! 粘贴走的是「先把发起操作的浮层收起来 → 键盘回到原来的应用 → 发 ⌘V」。
//! 开了模板的收藏在这里展开占位符（见 `snippet`）。

use super::pasteboard::{self, Content};
use super::store::{Clip, Kind};
use super::{now_ms, snippet, ClipboardService};
use crate::window;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::AppHandle;

/// `{cursor}` 最多往回挪这么多格。再长就是在一大段文字中间定位，
/// 一下一下按方向键既慢又容易被别的输入打断，不如停在末尾
const MAX_CURSOR_BACK: usize = 2000;

/// 粘贴 / 复制之前把发起这次操作的那块浮层收起来，键盘才会回到原来的应用手里。
///
/// 收的是搜索框，外加**正拿着键盘的**那块收藏 / 剪贴板面板。
/// 没拿键盘的面板不动：在搜索框里粘一条东西，旁边开着的收藏不该跟着没
fn hide_origin(app: &AppHandle) {
    if let Some(label) = crate::clip_panel::focused(app) {
        crate::clip_panel::hide(app, label);
    }
    window::hide_launcher(app);
}

impl ClipboardService {
    /// 要粘出去的内容，外加粘完后光标要回退几格。
    /// 开了「模板」的文本收藏在这里展开占位符，其余的和 `content_of` 一样
    pub(super) fn render(&self, clip: &Clip) -> Result<(Content, usize), String> {
        if clip.kind != Kind::Text || !clip.template {
            return Ok((self.content_of(clip)?, 0));
        }
        let (date, time) = crate::log::local_date_time();
        // 只有模板里真用到了才去读剪贴板
        let clipboard = match snippet::uses_clipboard(&clip.content).then(pasteboard::read).flatten() {
            Some(Content::Text(t)) => t,
            _ => String::new(),
        };
        let out = snippet::expand(&clip.content, &snippet::Vars { date, time, clipboard });
        Ok((Content::Text(out.text), out.back))
    }

    /// 复制或粘贴多条内容（按传入顺序）。
    /// - 全是文本：用换行拼成一段；全是文件：合并为一次文件粘贴
    /// - 含图片或类型混合：粘贴时逐条依次粘贴；仅复制时无法合并图片，返回错误
    pub fn deliver(&self, app: &AppHandle, contents: Vec<Content>, paste: bool) -> Result<(), String> {
        self.deliver_at(app, contents, paste, 0)
    }

    /// 同 `deliver`，粘贴完再把光标往回挪 `back` 格（模板里的 `{cursor}`）。
    /// 只对单条内容有意义：多条拼在一起之后那个位置就不对了
    pub fn deliver_at(
        &self,
        app: &AppHandle,
        contents: Vec<Content>,
        paste: bool,
        back: usize,
    ) -> Result<(), String> {
        let back = if contents.len() == 1 { back.min(MAX_CURSOR_BACK) } else { 0 };
        if contents.is_empty() {
            return Err("没有选中内容".into());
        }
        let all_text = contents.iter().all(|c| matches!(c, Content::Text(_)));
        let all_files = contents.iter().all(|c| matches!(c, Content::Files(_)));
        let has_image = contents.iter().any(|c| matches!(c, Content::Image { .. }));

        let plan: Vec<Content> = if contents.len() == 1 {
            contents
        } else if all_text {
            let joined = contents
                .iter()
                .filter_map(|c| match c {
                    Content::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            vec![Content::Text(joined)]
        } else if all_files {
            vec![Content::Files(
                contents
                    .into_iter()
                    .flat_map(|c| match c {
                        Content::Files(f) => f,
                        _ => Vec::new(),
                    })
                    .collect(),
            )]
        } else if paste {
            contents
        } else if !has_image {
            // 文本与文件混合：文件以路径文本形式合并
            let joined = contents
                .iter()
                .map(|c| match c {
                    Content::Text(t) => t.clone(),
                    Content::Files(f) => f.join("\n"),
                    Content::Image { .. } => String::new(),
                })
                .collect::<Vec<_>>()
                .join("\n");
            vec![Content::Text(joined)]
        } else {
            return Err("包含图片的多条内容无法一次复制，请改用粘贴（↩）".into());
        };

        if !paste {
            self.write(&plan[0])?;
            hide_origin(app);
            return Ok(());
        }
        if !pasteboard::is_trusted(false) {
            // 弹出系统授权引导；本次只复制第一条
            self.write(&plan[0])?;
            pasteboard::is_trusted(true);
            return Err("已复制。自动粘贴需要在「系统设置 → 隐私与安全性 → 辅助功能」中允许 wtools".into());
        }
        hide_origin(app);
        self.paste_sequence(plan, Duration::from_millis(180), back);
        Ok(())
    }

    /// 在后台依次写入并发送 ⌘V（等焦点回到之前的应用后开始）
    fn paste_sequence(&self, plan: Vec<Content>, initial_delay: Duration, back: usize) {
        let total_ms =
            initial_delay.as_millis() as u64 + plan.len() as u64 * 400 + 600 + back as u64 * 3;
        self.suppress_until.store(now_ms() + total_ms, Ordering::Relaxed);
        let first = plan.first().cloned();
        if let Some(c) = &first {
            let _ = self.write(c);
        }
        std::thread::spawn(move || {
            std::thread::sleep(initial_delay);
            for (i, c) in plan.iter().enumerate() {
                if i > 0 {
                    let _ = pasteboard::write(c);
                    std::thread::sleep(Duration::from_millis(60));
                }
                pasteboard::post_cmd_v();
                // 给目标应用时间读取剪贴板，再写入下一条
                std::thread::sleep(Duration::from_millis(300));
            }
            pasteboard::post_left(back);
        });
    }
}
