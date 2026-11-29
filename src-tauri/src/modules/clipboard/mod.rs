//! 剪贴板历史：后台轮询 changeCount 记录新内容；在搜索框的「剪贴板」视图中筛选、搜索、
//! 多选粘贴、收藏打标签，并对单条记录执行字数统计 / OCR / 自定义操作。

pub mod commands;
mod deliver;
mod edit;
mod entry;
mod import;
pub(crate) mod pasteboard;
mod snippet;
mod store;

pub use entry::ClipboardModule;
pub(crate) use entry::{favorites_filter, parse_use, search_item, use_clip, SEARCH_HITS};
use entry::{looks_like_pinyin, pinyin_rank, PINYIN_SCAN};
pub use import::ImportResult;

use crate::actions;
use crate::config::{AppConfig, SearchScope};
use crate::config::ConfigStore;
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
use store::{Clip, Filter, Kind, NewClip, Store};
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
                crate::log!("[clipboard] 打开 {} 失败（{e}），改用默认目录", dir.display());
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
                            let _ = app.emit("clipboard:changed", ());
                        }
                        Err(e) => crate::log!("[clipboard] 保存失败: {e}"),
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

    /// 查内容：先按原文走 SQL，没命中、而输入又像拼音时再用拼音筛一遍。
    ///
    /// 剪贴板页、收藏页、主搜索框都走这一条——三处各写一份迟早走样
    pub fn search_clips(
        &self,
        query: &str,
        filter: Filter,
        tag: Option<&str>,
        limit: u32,
        hide_favorites: bool,
        scope: SearchScope,
    ) -> Result<Vec<Clip>, String> {
        let mut db = self.store.lock().unwrap();
        let hit = db
            .list(query, filter, tag, limit, hide_favorites, scope)
            .map_err(|e| e.to_string())?;
        if !hit.is_empty() || !looks_like_pinyin(query) {
            return Ok(hit);
        }
        // 拼音兜底要把候选捞回 Rust 里逐条打分，最吃亏的就是它——
        // 范围配置在这里同样生效，取两者里小的那个
        let pool = db
            .list("", filter, tag, PINYIN_SCAN, hide_favorites, scope)
            .map_err(|e| e.to_string())?;
        Ok(pinyin_rank(query, pool, limit as usize))
    }

    /// 这次查询该用哪份范围配置：看收藏用收藏那份，其余用剪贴板那份
    pub fn scope_of(cfg: &AppConfig, filter: Filter) -> SearchScope {
        match filter {
            Filter::Favorite => cfg.favorites.search_scope,
            _ => cfg.clipboard.search_scope,
        }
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
                let _ = app.emit("clipboard:changed", ());
            }
            Err(e) => crate::log!("[clipboard] 保存失败: {e}"),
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

    pub fn current_dir(&self) -> PathBuf {
        self.store.lock().unwrap().dir.clone()
    }
}

fn hash_of(prefix: &str, bytes: &[u8]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    prefix.hash(&mut h);
    bytes.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// 服务本体。模块的 `search()` 拿不到 AppHandle，而它要查的就是这个进程里
/// 唯一的那份剪贴板库，所以启动时在这儿留一份引用（测试里没设，搜出来是空的）
static SERVICE: std::sync::OnceLock<Arc<ClipboardService>> = std::sync::OnceLock::new();

/// 启动时登记服务本体，供主搜索框查内容用
pub fn register(svc: &Arc<ClipboardService>) {
    let _ = SERVICE.set(svc.clone());
}

pub(crate) fn service() -> Option<&'static Arc<ClipboardService>> {
    SERVICE.get()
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

