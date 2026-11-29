//! 剪贴板历史：后台轮询 changeCount 记录新内容；在搜索框的「剪贴板」视图中筛选、搜索、
//! 多选粘贴、收藏打标签，并对单条记录执行字数统计 / OCR / 自定义操作。

pub mod commands;
pub(crate) mod pasteboard;
mod store;

use super::{CommandDef, Module};
use crate::actions;
use crate::{config::ConfigStore, window};
use pasteboard::Content;
use std::{
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        atomic::{AtomicIsize, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use store::{Clip, Kind, NewClip, Store};
use tauri::{
    http::{header, Request, Response, StatusCode},
    AppHandle, Emitter, Manager, UriSchemeContext, UriSchemeResponder, Wry,
};

pub const VIEW: &str = "clipboard";
/// 收藏是单独一个视图：和历史用同一套列表组件，但只看收藏、按标签筛，
/// 这样它能单独绑一个全局快捷键，不用先进历史再切栏
pub const VIEW_FAVORITES: &str = "favorites";
pub const SCHEME: &str = "wclip";
const POLL_INTERVAL: Duration = Duration::from_millis(400);
/// 自定义数据目录下实际使用的子目录名
const SYNC_SUBDIR: &str = "wtools-clipboard";

/// 默认不记录的应用（密码管理器、钥匙串）
const IGNORED_BUNDLES: &[&str] = &[
    "com.1password.1password",
    "com.agilebits.onepassword7",
    "com.bitwarden.desktop",
    "com.apple.keychainaccess",
    "com.apple.Passwords",
    "org.keepassxc.keepassxc",
];

pub struct ClipboardService {
    store: Mutex<Store>,
    default_dir: PathBuf,
    /// 自己写入剪贴板后的 changeCount，监听时跳过，避免把来源改成 wtools
    self_change: AtomicIsize,
    /// 连续粘贴多条期间暂停记录（毫秒时间戳）
    suppress_until: AtomicU64,
    /// 剪贴板内容最后一次变化的时刻（毫秒时间戳，0 表示本次启动以来没变过）。
    /// 搜索框据此判断「剪贴板里的东西还新鲜吗」，只对刚复制的内容给建议。
    last_change: AtomicU64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl ClipboardService {
    pub fn open(default_dir: PathBuf, custom: Option<String>) -> Result<Arc<Self>, String> {
        let (dir, synced) = match custom {
            Some(c) => (PathBuf::from(c).join(SYNC_SUBDIR), true),
            None => (default_dir.clone(), false),
        };
        let store = Store::open(&dir, synced)
            .or_else(|e| {
                // 自定义目录不可用（如网盘未挂载）时退回默认目录，保证功能可用
                eprintln!("[clipboard] 打开 {} 失败（{e}），改用默认目录", dir.display());
                Store::open(&default_dir, false)
            })
            .map_err(|e| format!("打开剪贴板数据库失败: {e}"))?;
        Ok(Arc::new(Self {
            store: Mutex::new(store),
            default_dir,
            self_change: AtomicIsize::new(-1),
            suppress_until: AtomicU64::new(0),
            last_change: AtomicU64::new(0),
        }))
    }

    /// 启动后台监听线程
    pub fn start_watcher(self: &Arc<Self>, app: AppHandle) {
        let svc = self.clone();
        std::thread::Builder::new()
            .name("clipboard-watch".into())
            .spawn(move || {
                let mut last = pasteboard::change_count();
                loop {
                    std::thread::sleep(POLL_INTERVAL);
                    let cc = pasteboard::change_count();
                    if cc == last {
                        continue;
                    }
                    last = cc;
                    // 不管记不记历史、是不是自己写的，变化时刻都要记下来
                    svc.last_change.store(now_ms(), Ordering::Relaxed);
                    if cc == svc.self_change.load(Ordering::Relaxed)
                        || now_ms() < svc.suppress_until.load(Ordering::Relaxed)
                    {
                        continue;
                    }
                    let cfg = app.state::<ConfigStore>().get().clipboard.clone();
                    if !cfg.enabled {
                        continue;
                    }
                    let (app_name, bundle) = pasteboard::frontmost_app();
                    if bundle.as_deref().is_some_and(|b| IGNORED_BUNDLES.contains(&b)) {
                        continue;
                    }
                    let Some(content) = pasteboard::read() else { continue };
                    match svc.save(&content, app_name.as_deref(), bundle.as_deref(), cfg.max_items, cfg.max_days) {
                        Ok(()) => {
                            let _ = app.emit_to(window::LAUNCHER, "clipboard:changed", ());
                        }
                        Err(e) => eprintln!("[clipboard] 保存失败: {e}"),
                    }
                }
            })
            .ok();
    }

    fn save(
        &self,
        content: &Content,
        app_name: Option<&str>,
        bundle: Option<&str>,
        max_items: u32,
        max_days: u32,
    ) -> Result<(), String> {
        let mut store = self.store.lock().unwrap();
        let (kind, body, meta, hash) = match content {
            Content::Text(s) => (Kind::Text, s.clone(), s.chars().count().to_string(), hash_of("t", s.as_bytes())),
            Content::Files(paths) => {
                let joined = paths.join("\n");
                let h = hash_of("f", joined.as_bytes());
                (Kind::Files, joined, paths.len().to_string(), h)
            }
            Content::Image { png, width, height } => {
                let h = hash_of("i", png);
                let file = store.images_dir.join(format!("{h}.png"));
                if !file.exists() {
                    std::fs::write(&file, png).map_err(|e| e.to_string())?;
                    if let Some(thumb) = pasteboard::thumbnail(png, 480.0) {
                        let _ = std::fs::write(store.images_dir.join(format!("{h}_t.png")), thumb);
                    }
                }
                (Kind::Image, h.clone(), format!("{width}×{height}"), h)
            }
        };
        store
            .upsert(&NewClip {
                kind,
                content: &body,
                hash: &hash,
                meta: &meta,
                source_app: app_name,
                source_bundle: bundle,
            })
            .map_err(|e| e.to_string())?;
        store.prune(max_items, max_days).map_err(|e| e.to_string())
    }

    fn get(&self, id: i64) -> Result<Clip, String> {
        self.store
            .lock()
            .unwrap()
            .get(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "记录不存在".into())
    }

    fn image_path(&self, clip: &Clip) -> PathBuf {
        self.store
            .lock()
            .unwrap()
            .images_dir
            .join(format!("{}.png", clip.content))
    }

    fn content_of(&self, clip: &Clip) -> Result<Content, String> {
        Ok(match clip.kind {
            Kind::Text => Content::Text(clip.content.clone()),
            Kind::Files => Content::Files(clip.content.lines().map(str::to_string).collect()),
            Kind::Image => {
                let png = std::fs::read(self.image_path(clip)).map_err(|_| "图片文件已丢失")?;
                Content::Image { png, width: 0, height: 0 }
            }
        })
    }

    /// 把 wtools 自己产生的新文本（OCR 选中文字、操作输出等）记入历史。
    /// 写剪贴板时会记下 changeCount 让监听线程跳过（避免来源变成 wtools、避免重复），
    /// 所以这类内容需要在这里主动入库；已有相同内容时只会更新使用时间并置顶。
    pub fn record_text(&self, app: &AppHandle, text: &str, source: &str) {
        if text.trim().is_empty() {
            return;
        }
        let cfg = app.state::<ConfigStore>().get().clipboard.clone();
        if !cfg.enabled {
            return;
        }
        let content = Content::Text(text.to_string());
        match self.save(&content, Some(source), None, cfg.max_items, cfg.max_days) {
            Ok(()) => {
                let _ = app.emit_to(window::LAUNCHER, "clipboard:changed", ());
            }
            Err(e) => eprintln!("[clipboard] 保存失败: {e}"),
        }
    }

    /// 写入系统剪贴板并记下 changeCount
    fn write(&self, content: &Content) -> Result<(), String> {
        let cc = pasteboard::write(content)?;
        self.self_change.store(cc, Ordering::Relaxed);
        // 自己写的也算「刚复制」，否则刚复制完呼出搜索框反而没有建议
        self.last_change.store(now_ms(), Ordering::Relaxed);
        Ok(())
    }

    /// 剪贴板内容距今多少毫秒；从没变过返回 None
    pub fn age_ms(&self) -> Option<u64> {
        match self.last_change.load(Ordering::Relaxed) {
            0 => None,
            t => Some(now_ms().saturating_sub(t)),
        }
    }

    /// 复制或粘贴多条内容（按传入顺序）。
    /// - 全是文本：用换行拼成一段；全是文件：合并为一次文件粘贴
    /// - 含图片或类型混合：粘贴时逐条依次粘贴；仅复制时无法合并图片，返回错误
    pub fn deliver(&self, app: &AppHandle, contents: Vec<Content>, paste: bool) -> Result<(), String> {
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
            window::hide_launcher(app, true);
            return Ok(());
        }
        if !pasteboard::is_trusted(false) {
            // 弹出系统授权引导；本次只复制第一条
            self.write(&plan[0])?;
            pasteboard::is_trusted(true);
            return Err("已复制。自动粘贴需要在「系统设置 → 隐私与安全性 → 辅助功能」中允许 wtools".into());
        }
        window::hide_launcher(app, true);
        self.paste_sequence(plan, Duration::from_millis(180));
        Ok(())
    }

    /// 在后台依次写入并发送 ⌘V（等焦点回到之前的应用后开始）
    fn paste_sequence(&self, plan: Vec<Content>, initial_delay: Duration) {
        let total_ms = initial_delay.as_millis() as u64 + plan.len() as u64 * 400 + 600;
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
        });
    }


    /// 切换数据目录；目标已有数据（如另一台电脑同步来的）则直接使用，否则复制现有数据过去
    pub fn switch_dir(&self, custom: Option<&str>) -> Result<String, String> {
        let (target, synced) = match custom {
            Some(c) => (PathBuf::from(c).join(SYNC_SUBDIR), true),
            None => (self.default_dir.clone(), false),
        };
        let mut store = self.store.lock().unwrap();
        if store.dir == target {
            return Ok("数据目录未变化".into());
        }
        let msg = if target.join("clipboard.db").exists() {
            "已切换。目标目录中已有数据（可能来自其他电脑），已直接使用；原目录数据保留未删除"
        } else {
            store.copy_to(&target)?;
            "已切换，现有记录已复制到新目录；原目录数据保留未删除"
        };
        *store = Store::open(&target, synced).map_err(|e| format!("打开新目录失败: {e}"))?;
        Ok(msg.into())
    }

    /// 按行导入：一行一条，存进来、设为收藏、打上标签。
    ///
    /// 用来把手头现成的清单（服务 appId、常用 SQL、固定话术……）一次性灌进收藏，
    /// 而不是复制一条收藏一条。**倒着插**：列表按 `used_at DESC, id DESC` 排，
    /// 而一次导入里这些记录的秒级时间戳是一样的，倒着插文件第一行才会排在最上面。
    pub fn import_lines(&self, text: &str, tag: Option<&str>, source: &str) -> ImportResult {
        let tag = tag.map(str::trim).filter(|t| !t.is_empty());
        let mut result = ImportResult::default();
        let lines = parse_lines(text, &mut result.ignored);
        let mut store = self.store.lock().unwrap();
        for line in lines.iter().rev() {
            let hash = hash_of("t", line.as_bytes());
            let existed = store.id_of_hash(&hash).ok().flatten();
            let id = match store.upsert(&NewClip {
                kind: Kind::Text,
                content: line,
                hash: &hash,
                meta: &line.chars().count().to_string(),
                source_app: Some(source),
                source_bundle: None,
            }) {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("[clipboard] 导入失败 {line}: {e}");
                    result.ignored += 1;
                    continue;
                }
            };
            // 已经在库里、而且收藏和标签都齐了，就不用动它
            let before = store.get(id).ok().flatten();
            let was_ready = before.as_ref().is_some_and(|c| {
                c.favorite && tag.is_none_or(|t| c.tags.iter().any(|x| x == t))
            });
            if existed.is_some() && was_ready {
                result.skipped += 1;
                continue;
            }
            let _ = store.set_favorite(id, true);
            if let Some(t) = tag {
                let mut tags = before.map(|c| c.tags).unwrap_or_default();
                if !tags.iter().any(|x| x == t) {
                    tags.push(t.to_string());
                }
                let _ = store.set_tags(id, &tags);
            }
            if existed.is_some() {
                result.updated += 1;
            } else {
                result.added += 1;
            }
        }
        result
    }

    /// 按行批量删除：每行一条，按**内容完全相同**去找，找到就删掉。
    ///
    /// 和批量收藏用同一套行规则（空行、`#` 注释、自己重复的都跳过），
    /// 这样同一份清单既能拿来加、也能拿来删。
    pub fn delete_lines(&self, text: &str) -> DeleteResult {
        let mut result = DeleteResult::default();
        let lines = parse_lines(text, &mut result.ignored);
        let mut store = self.store.lock().unwrap();
        for line in &lines {
            let hash = hash_of("t", line.as_bytes());
            match store.id_of_hash(&hash).ok().flatten() {
                Some(id) => match store.delete(id) {
                    Ok(()) => result.deleted += 1,
                    Err(e) => {
                        eprintln!("[clipboard] 删除失败 {line}: {e}");
                        result.ignored += 1;
                    }
                },
                // 库里本来就没有这条，说一声就行，不算错
                None => result.missing += 1,
            }
        }
        result
    }

    pub fn current_dir(&self) -> PathBuf {
        self.store.lock().unwrap().dir.clone()
    }
}

/// 把一段文本拆成要处理的行：去掉首尾空白，跳过空行、`#` 注释和自己重复的。
/// 跳过的计入 `ignored`
fn parse_lines(text: &str, ignored: &mut usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        // 空行和 # 注释跳过：手写的清单里这两样很常见
        if line.is_empty() || line.starts_with('#') {
            *ignored += 1;
            continue;
        }
        // 自己重复的只算一条
        if seen.insert(line.to_string()) {
            out.push(line.to_string());
        } else {
            *ignored += 1;
        }
    }
    out
}

/// 按行批量删除的结果
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct DeleteResult {
    /// 真删掉的
    pub deleted: usize,
    /// 库里没有这条内容
    pub missing: usize,
    /// 空行、注释、自己重复的
    pub ignored: usize,
}

/// 按行导入的结果。分清四种去向，用户才知道「这次到底进去了什么」
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct ImportResult {
    /// 新加进来的
    pub added: usize,
    /// 本来就有，这次补上了收藏或标签
    pub updated: usize,
    /// 本来就有，而且收藏和标签都齐了
    pub skipped: usize,
    /// 空行、注释、文件里自己重复的
    pub ignored: usize,
}

fn hash_of(prefix: &str, bytes: &[u8]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    prefix.hash(&mut h);
    bytes.hash(&mut h);
    format!("{:016x}", h.finish())
}

// ---------------- 模块：搜索框入口与快捷键命令 ----------------

pub struct ClipboardModule;

impl Module for ClipboardModule {
    fn id(&self) -> &'static str {
        "clipboard"
    }
    fn name(&self) -> &'static str {
        "剪贴板"
    }
    fn commands(&self) -> Vec<CommandDef> {
        vec![
            CommandDef {
                key: "open",
                title: "剪贴板历史",
                subtitle: "浏览、搜索并粘贴复制过的内容",
                icon: "📋",
                keywords: &["clipboard", "history", "粘贴板", "复制历史"],
                view: Some(VIEW),
                hidden: false,
            },
            CommandDef {
                key: "favorites",
                title: "收藏",
                subtitle: "只看收藏的内容，可按标签筛选",
                icon: "⭐",
                keywords: &["favorite", "star", "收藏", "shoucang", "标星", "标签"],
                view: Some(VIEW_FAVORITES),
                hidden: false,
            },
        ]
    }
    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        window::show_launcher(app, if key == "favorites" { VIEW_FAVORITES } else { VIEW });
        Ok(())
    }
}

/// `wclip://localhost/<hash>.png`：只允许访问 images 目录下的 PNG
pub fn handle_protocol(
    ctx: UriSchemeContext<'_, Wry>,
    req: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let name = req.uri().path().trim_start_matches('/').to_string();
    let dir = ctx
        .app_handle()
        .state::<Arc<ClipboardService>>()
        .store
        .lock()
        .unwrap()
        .images_dir
        .clone();
    std::thread::spawn(move || {
        let valid = name.ends_with(".png")
            && name[..name.len() - 4]
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == '_' || c == 't');
        let res = match valid.then(|| std::fs::read(dir.join(&name)).ok()).flatten() {
            Some(bytes) => Response::builder()
                .header(header::CONTENT_TYPE, "image/png")
                .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
                .body(bytes),
            None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
        };
        responder.respond(res.unwrap_or_else(|_| Response::new(Vec::new())));
    });
}

#[cfg(test)]
mod import_tests {
    use super::*;

    fn svc(name: &str) -> Arc<ClipboardService> {
        let dir = std::env::temp_dir().join(format!("wtools-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        ClipboardService::open(dir, None).unwrap()
    }

    fn favorites(s: &ClipboardService) -> Vec<String> {
        s.store
            .lock()
            .unwrap()
            .list("", store::Filter::Favorite, None, 100)
            .unwrap()
            .into_iter()
            .map(|c| c.content)
            .collect()
    }

    /// 一行一条、自动收藏、打上标签；空行和 # 注释不算
    #[test]
    fn imports_one_favorite_per_line() {
        let s = svc("basic");
        let r = s.import_lines("alpha\n\n# 这是注释\nbeta\n  gamma  \n", Some("appid"), "导入");
        assert_eq!((r.added, r.updated, r.skipped, r.ignored), (3, 0, 0, 2));
        // 文件里的顺序 = 收藏页里的顺序（倒着插就是为了这个）
        assert_eq!(favorites(&s), ["alpha", "beta", "gamma"]);
        let tags = s.store.lock().unwrap().tags().unwrap();
        assert_eq!(tags, ["appid"]);
    }

    /// 同一份清单导两次不会出现重复条目
    #[test]
    fn importing_twice_changes_nothing() {
        let s = svc("twice");
        s.import_lines("alpha\nbeta\n", Some("appid"), "导入");
        let again = s.import_lines("alpha\nbeta\n", Some("appid"), "导入");
        assert_eq!((again.added, again.updated, again.skipped), (0, 0, 2));
        assert_eq!(favorites(&s), ["alpha", "beta"]);
    }

    /// 文件里自己写重了的，只进一条
    #[test]
    fn duplicate_lines_inside_the_file_collapse() {
        let s = svc("dup");
        let r = s.import_lines("alpha\nalpha\nbeta\n", None, "导入");
        assert_eq!((r.added, r.ignored), (2, 1));
        assert_eq!(favorites(&s), ["alpha", "beta"]);
    }

    /// 批量删除：按内容完全相同去找；库里没有的只是报个数，不算错
    #[test]
    fn bulk_delete_removes_exactly_the_listed_lines() {
        let s = svc("delete");
        s.import_lines("alpha\nbeta\ngamma\n", Some("appid"), "导入");
        assert_eq!(favorites(&s), ["alpha", "beta", "gamma"]);

        let r = s.delete_lines("beta\n# 注释\n\nnot-there\nbeta\n");
        assert_eq!(r.deleted, 1, "只删 beta");
        assert_eq!(r.missing, 1, "not-there 库里没有");
        assert_eq!(r.ignored, 3, "注释、空行、重复的 beta");
        assert_eq!(favorites(&s), ["alpha", "gamma"]);
    }

    /// 同一份清单既能拿来加、也能拿来删——行规则是同一套
    #[test]
    fn the_same_list_can_add_and_remove() {
        let s = svc("roundtrip");
        let list = "# 途虎服务\nalpha\n\nbeta\n";
        s.import_lines(list, Some("appid"), "导入");
        assert_eq!(favorites(&s), ["alpha", "beta"]);
        let r = s.delete_lines(list);
        assert_eq!(r.deleted, 2);
        assert!(favorites(&s).is_empty());
    }

    /// 已经在剪贴板历史里、但还没收藏的，导入时补上收藏和标签，算「更新」
    #[test]
    fn existing_history_entry_gets_promoted() {
        let s = svc("promote");
        s.save(&pasteboard::Content::Text("alpha".into()), Some("Chrome"), None, 100, 0).unwrap();
        assert!(favorites(&s).is_empty(), "刚复制的还不是收藏");
        let r = s.import_lines("alpha\n", Some("appid"), "导入");
        assert_eq!((r.added, r.updated, r.skipped), (0, 1, 0));
        assert_eq!(favorites(&s), ["alpha"]);
    }
}
