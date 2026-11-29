//! 剪贴板相关的前端命令
//!
//! 注意：Tauri 的同步命令在主线程执行，耗时操作（OCR、自定义操作、选择目录）都写成 async 并放到阻塞线程池。

use super::{
    actions::{self, Input, Outcome, TestResult},
    pasteboard::Content,
    store::{Clip, Filter, Kind},
    ClipboardService,
};
use crate::{
    config::{ActionOutput, ConfigStore, CustomAction, SearchScope},
    ocr::{self, OcrResult},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

type Svc<'a> = State<'a, Arc<ClipboardService>>;

const TITLE_CHARS: usize = 200;
const DETAIL_CHARS: usize = 100_000;
/// 列表预览最多携带的行数与字符数（列表按设置的行数截断显示，展开时再取全文）
const PREVIEW_LINES: usize = 40;
const PREVIEW_CHARS: usize = 4_000;

#[derive(Serialize)]
pub struct ClipItem {
    id: i64,
    kind: Kind,
    /// 列表展示的单行标题
    title: String,
    meta: String,
    source_app: Option<String>,
    favorite: bool,
    tags: Vec<String>,
    used_at: i64,
    has_ocr: bool,
    /// 图片缩略图地址
    thumb: Option<String>,
    /// 图片原图地址（展开时显示）
    image: Option<String>,
    /// 列表中显示的多行预览：文本前若干行 / 文件路径
    preview: String,
    /// 预览之外还有更多内容（展开时需请求全文）
    more: bool,
    /// 自己起的名字，没起就是空串
    name: String,
    /// 粘贴前展开占位符
    template: bool,
}

#[derive(Serialize)]
pub struct ClipDetail {
    id: i64,
    kind: Kind,
    text: Option<String>,
    truncated: bool,
    image: Option<String>,
    files: Vec<String>,
}

fn image_url(name: &str) -> String {
    format!("{}://localhost/{name}.png", super::SCHEME)
}

fn to_item(c: Clip) -> ClipItem {
    let title = match c.kind {
        Kind::Text => c
            .content
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(TITLE_CHARS)
            .collect(),
        Kind::Image => format!("图片 {}", c.meta),
        Kind::Files => {
            let names: Vec<String> = c
                .content
                .lines()
                .map(|p| {
                    std::path::Path::new(p)
                        .file_name()
                        .map_or_else(|| p.to_string(), |n| n.to_string_lossy().to_string())
                })
                .collect();
            match names.len() {
                1 => names[0].clone(),
                n => format!("{} 等 {n} 个文件", names[0]),
            }
        }
    };
    let (preview, more) = match c.kind {
        Kind::Text => {
            let mut out = String::new();
            let mut more = false;
            for (i, line) in c.content.lines().enumerate() {
                if i >= PREVIEW_LINES || out.chars().count() + line.chars().count() > PREVIEW_CHARS {
                    more = true;
                    break;
                }
                if i > 0 {
                    out.push('\n');
                }
                out.push_str(line);
            }
            if out.is_empty() && !c.content.is_empty() {
                // 单行超长文本
                out = c.content.chars().take(PREVIEW_CHARS).collect();
                more = c.content.chars().count() > PREVIEW_CHARS;
            }
            (out, more)
        }
        Kind::Files => (c.content.clone(), false),
        Kind::Image => (String::new(), false),
    };
    ClipItem {
        thumb: (c.kind == Kind::Image).then(|| image_url(&format!("{}_t", c.content))),
        image: (c.kind == Kind::Image).then(|| image_url(&c.content)),
        preview,
        more,
        id: c.id,
        kind: c.kind,
        title,
        meta: c.meta,
        source_app: c.source_app,
        favorite: c.favorite,
        tags: c.tags,
        used_at: c.used_at,
        has_ocr: c.has_ocr,
        name: c.name,
        template: c.template,
    }
}

/// `filter`：all / text / image / files / favorite；`tag`：只看带该标签的收藏
#[tauri::command]
pub fn clipboard_list(
    query: String,
    filter: Option<String>,
    tag: Option<String>,
    limit: Option<u32>,
    store: State<'_, ConfigStore>,
    svc: Svc<'_>,
) -> Result<Vec<ClipItem>, String> {
    let filter = Filter::parse(filter.as_deref().unwrap_or("all"));
    let hide_favorites = store.get().favorites.hide_in_history;
    let limit = limit.unwrap_or(300).min(2000);
    let scope = ClipboardService::scope_of(&store.get(), filter);
    let clips = svc.search_clips(&query, filter, tag.as_deref(), limit, hide_favorites, scope)?;
    Ok(clips.into_iter().map(to_item).collect())
}

#[tauri::command]
pub fn clipboard_detail(id: i64, svc: Svc<'_>) -> Result<ClipDetail, String> {
    let clip = svc.get(id)?;
    let mut d = ClipDetail {
        id,
        kind: clip.kind,
        text: None,
        truncated: false,
        image: None,
        files: Vec::new(),
    };
    match clip.kind {
        Kind::Text => {
            d.truncated = clip.content.chars().count() > DETAIL_CHARS;
            d.text = Some(clip.content.chars().take(DETAIL_CHARS).collect());
        }
        Kind::Image => d.image = Some(image_url(&clip.content)),
        Kind::Files => d.files = clip.content.lines().map(str::to_string).collect(),
    }
    Ok(d)
}

/// 粘贴（`paste`=true）或仅复制多条记录，按 `ids` 的顺序组合
#[tauri::command]
pub fn clipboard_paste(ids: Vec<i64>, paste: bool, app: AppHandle, svc: Svc<'_>) -> Result<(), String> {
    let mut contents = Vec::with_capacity(ids.len());
    let mut back = 0;
    for id in &ids {
        let (content, b) = svc.render(&svc.get(*id)?)?;
        contents.push(content);
        back = b;
    }
    {
        let store = svc.store.lock().unwrap();
        for id in ids.iter().rev() {
            let _ = store.touch(*id);
        }
    }
    svc.deliver_at(&app, contents, paste, back)
}

/// 新建一条手写的收藏（`id` 为空）或修改已有的：名字、模板开关、文本正文
#[tauri::command]
pub fn favorites_save(
    id: Option<i64>,
    name: String,
    text: Option<String>,
    template: bool,
    svc: Svc<'_>,
) -> Result<i64, String> {
    svc.save_snippet(id, &name, text.as_deref(), template)
}

/// 模板里能写哪些占位符，编辑框下面的说明用
#[tauri::command]
pub fn favorites_placeholders() -> Vec<(&'static str, &'static str)> {
    super::snippet::PLACEHOLDERS.to_vec()
}

/// 粘贴或复制任意文本（OCR 选中的文字、操作的输出等），同时记入剪贴板历史
#[tauri::command]
pub fn clipboard_paste_text(text: String, paste: bool, app: AppHandle, svc: Svc<'_>) -> Result<(), String> {
    svc.record_text(&app, &text, "wtools");
    svc.deliver(&app, vec![Content::Text(text)], paste)
}

#[tauri::command]
pub fn clipboard_delete(ids: Vec<i64>, svc: Svc<'_>) -> Result<(), String> {
    let mut store = svc.store.lock().unwrap();
    for id in ids {
        store.delete(id).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn clipboard_favorite(ids: Vec<i64>, favorite: bool, svc: Svc<'_>) -> Result<(), String> {
    let store = svc.store.lock().unwrap();
    for id in ids {
        store.set_favorite(id, favorite).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn clipboard_set_tags(id: i64, tags: Vec<String>, svc: Svc<'_>) -> Result<(), String> {
    svc.store
        .lock()
        .unwrap()
        .set_tags(id, &tags)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn clipboard_clear(svc: Svc<'_>) -> Result<(), String> {
    svc.store.lock().unwrap().clear().map_err(|e| e.to_string())
}

/// 识别图片中的文字；结果缓存到数据库，之后可直接显示，且图片可按文字被搜索到
#[tauri::command]
pub async fn clipboard_ocr(id: i64, svc: Svc<'_>) -> Result<OcrResult, String> {
    let svc = svc.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let t = std::time::Instant::now();
        let clip = svc.get(id)?;
        if clip.kind != Kind::Image {
            return Err("只有图片可以识别文字".into());
        }
        if let Ok(Some(json)) = svc.store.lock().unwrap().ocr(id) {
            if let Ok(cached) = serde_json::from_str::<OcrResult>(&json) {
                crate::log!("[ocr] 剪贴板 #{id}：用缓存，{:?}", t.elapsed());
                return Ok(cached);
            }
        }
        let path = svc.image_path(&clip);
        if !path.exists() {
            crate::log!("[ocr] 剪贴板 #{id}：图片文件丢了 {}", path.display());
            return Err("图片文件已丢失".into());
        }
        crate::log!("[ocr] 剪贴板 #{id}：开始识别 {}", clip.meta);
        let result = ocr::recognize_file(&path).inspect_err(|e| {
            crate::log!("[ocr] 剪贴板 #{id}：识别失败（{:?}）{e}", t.elapsed())
        })?;
        if let Ok(json) = serde_json::to_string(&result) {
            let _ = svc.store.lock().unwrap().set_ocr(id, &json, &result.text());
        }
        crate::log!("[ocr] 剪贴板 #{id}：识别出 {} 行，共 {:?}", result.lines.len(), t.elapsed());
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 文件记录：在访达中显示
#[tauri::command]
pub fn clipboard_reveal(id: i64, svc: Svc<'_>) -> Result<(), String> {
    let clip = svc.get(id)?;
    let path = match clip.kind {
        Kind::Files => clip.content.lines().next().unwrap_or_default().to_string(),
        Kind::Image => svc.image_path(&clip).to_string_lossy().into_owned(),
        Kind::Text => return Err("文本没有对应的文件".into()),
    };
    crate::mac::reveal(&path)
}

#[derive(Serialize)]
pub struct ActionResult {
    /// 需要展示给用户的输出（output = show）
    output: Option<String>,
    message: Option<String>,
}

#[tauri::command]
pub async fn clipboard_run_action(
    action_id: String,
    id: i64,
    app: AppHandle,
    svc: Svc<'_>,
) -> Result<ActionResult, String> {
    let svc = svc.inner().clone();
    let action = app
        .state::<ConfigStore>()
        .get()
        .clipboard
        .clone()
        .actions
        .into_iter()
        .find(|a| a.id == action_id)
        .ok_or("操作不存在")?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let clip = svc.get(id)?;
        let input = match clip.kind {
            Kind::Text => Input { kind: "text", text: clip.content.clone(), file: None },
            Kind::Image => {
                let text = svc
                    .store
                    .lock()
                    .unwrap()
                    .ocr(id)
                    .ok()
                    .flatten()
                    .and_then(|j| serde_json::from_str::<OcrResult>(&j).ok())
                    .map(|r| r.text())
                    .unwrap_or_default();
                Input { kind: "image", text, file: Some(svc.image_path(&clip).to_string_lossy().into_owned()) }
            }
            Kind::Files => Input {
                kind: "files",
                text: clip.content.clone(),
                file: clip.content.lines().next().map(str::to_string),
            },
        };
        match actions::run(&action, &input)? {
            Outcome::Done => {
                crate::window::hide_launcher(&app2);
                Ok(ActionResult { output: None, message: None })
            }
            Outcome::Output(out) => match action.output {
                ActionOutput::Copy => {
                    svc.deliver(&app2, vec![Content::Text(out)], false)?;
                    Ok(ActionResult { output: None, message: None })
                }
                ActionOutput::Paste => {
                    svc.deliver(&app2, vec![Content::Text(out)], true)?;
                    Ok(ActionResult { output: None, message: None })
                }
                ActionOutput::None => Ok(ActionResult { output: None, message: Some("已执行".into()) }),
                ActionOutput::Show => Ok(ActionResult { output: Some(out), message: None }),
            },
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn clipboard_test_action(action: CustomAction) -> Result<TestResult, String> {
    tauri::async_runtime::spawn_blocking(move || actions::test(&action))
        .await
        .map_err(|e| e.to_string())
}

// ---------------- 设置 ----------------

#[derive(Serialize, Deserialize)]
pub struct ClipboardSettings {
    enabled: bool,
    max_items: u32,
    max_days: u32,
    actions: Vec<CustomAction>,
    #[serde(default = "default_max_lines")]
    max_lines: u32,
    /// 只读：当前实际使用的数据目录
    #[serde(default)]
    data_dir: String,
    /// 只读：是否为默认目录
    #[serde(default)]
    is_default_dir: bool,
    #[serde(default)]
    search_scope: SearchScope,
}

fn default_max_lines() -> u32 {
    4
}

#[tauri::command]
pub fn clipboard_get_settings(store: State<'_, ConfigStore>, svc: Svc<'_>) -> ClipboardSettings {
    let c = store.get().clipboard.clone();
    ClipboardSettings {
        enabled: c.enabled,
        max_items: c.max_items,
        max_days: c.max_days,
        actions: c.actions,
        max_lines: c.max_lines,
        data_dir: svc.current_dir().to_string_lossy().into_owned(),
        is_default_dir: c.data_dir.is_none(),
        search_scope: c.search_scope,
    }
}

#[tauri::command]
pub fn clipboard_set_settings(settings: ClipboardSettings, store: State<'_, ConfigStore>) -> Result<(), String> {
    for a in &settings.actions {
        if a.name.trim().is_empty() {
            return Err("操作名称不能为空".into());
        }
    }
    store.update(|c| {
        c.clipboard.enabled = settings.enabled;
        c.clipboard.max_items = settings.max_items.clamp(50, 100_000);
        c.clipboard.max_days = settings.max_days;
        c.clipboard.actions = settings.actions;
        c.clipboard.max_lines = settings.max_lines.clamp(1, 20);
        c.clipboard.search_scope = settings.search_scope;
    })
}

// ---------------- 标签 ----------------

#[derive(Serialize)]
pub struct TagCount {
    name: String,
    count: usize,
}

/// 全部标签 + 各自多少条（设置页的标签管理用）
#[tauri::command]
pub fn clipboard_tag_counts(svc: Svc<'_>) -> Result<Vec<TagCount>, String> {
    let list = svc.store.lock().unwrap().tag_counts().map_err(|e| e.to_string())?;
    Ok(list.into_iter().map(|(name, count)| TagCount { name, count }).collect())
}

/// 改名（`to` 非空）或删除（`to` 为空）一个标签，返回改动的条数
#[tauri::command]
pub fn clipboard_rename_tag(
    from: String,
    to: Option<String>,
    app: AppHandle,
    svc: Svc<'_>,
) -> Result<usize, String> {
    let to = to.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let n = svc
        .store
        .lock()
        .unwrap()
        .rename_tag(&from, to.as_deref())
        .map_err(|e| e.to_string())?;
    let _ = app.emit("clipboard:changed", ());
    Ok(n)
}

// ---------------- 收藏的设置 ----------------

#[derive(Serialize, Deserialize)]
pub struct FavoritesSettings {
    max_lines: u32,
    hide_in_history: bool,
    /// 只读：已收藏多少条
    #[serde(default)]
    count: usize,
    /// 只读：一共多少个标签
    #[serde(default)]
    tags: usize,
    #[serde(default)]
    search_scope: SearchScope,
}

#[tauri::command]
pub fn favorites_get_settings(store: State<'_, ConfigStore>, svc: Svc<'_>) -> FavoritesSettings {
    let c = store.get().favorites.clone();
    let mut s = svc.store.lock().unwrap();
    FavoritesSettings {
        max_lines: c.max_lines,
        hide_in_history: c.hide_in_history,
        // 这是「一共收藏了多少条」，和搜索范围无关，所以给 ALL
        count: s
            .list("", Filter::Favorite, None, 2000, false, SearchScope::ALL)
            .map(|v| v.len())
            .unwrap_or(0),
        tags: s.tags().map(|v| v.len()).unwrap_or(0),
        search_scope: c.search_scope,
    }
}

#[tauri::command]
pub fn favorites_set_settings(
    settings: FavoritesSettings,
    store: State<'_, ConfigStore>,
) -> Result<(), String> {
    store.update(|c| {
        c.favorites.max_lines = settings.max_lines.clamp(1, 20);
        c.favorites.hide_in_history = settings.hide_in_history;
        c.favorites.search_scope = settings.search_scope;
    })
}

/// 弹出系统选择文件夹对话框；取消返回 None
#[tauri::command]
pub async fn clipboard_choose_dir() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        crate::mac::choose_folder("选择剪贴板数据目录（可选网盘目录，在多台电脑间同步）")
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 批量收藏：一行一条，存进来并设为收藏、打上标签（标签留空就不打）
#[tauri::command]
pub async fn clipboard_bulk_favorite(
    text: String,
    tag: Option<String>,
    app: AppHandle,
    svc: Svc<'_>,
) -> Result<super::ImportResult, String> {
    let tag = tag.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let svc = svc.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || {
        svc.import_lines(&text, tag.as_deref(), "批量收藏")
    })
    .await
    .map_err(|e| e.to_string())?;
    let _ = app.emit("clipboard:changed", ());
    Ok(r)
}

/// 切换数据目录；`dir` 为 None 时恢复默认目录
#[tauri::command]
pub fn clipboard_set_dir(dir: Option<String>, store: State<'_, ConfigStore>, svc: Svc<'_>) -> Result<String, String> {
    let msg = svc.switch_dir(dir.as_deref())?;
    store.update(|c| c.clipboard.data_dir = dir)?;
    Ok(msg)
}
