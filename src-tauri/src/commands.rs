//! 暴露给前端的命令

use crate::{
    config::{ConfigStore, LAUNCHER_TOGGLE},
    hotkey::{self, HotkeyState},
    modules::{Item, Registry},
    window,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

#[tauri::command]
pub fn search(
    query: String,
    registry: State<'_, Registry>,
    store: State<'_, ConfigStore>,
) -> Vec<Item> {
    registry.search(&query, &store.get())
}

/// 从搜索框执行：视图类命令（如剪贴板）在搜索框内切换；其他命令先收起搜索框再执行。
///
/// 先收起是必须的——截图要先让搜索框从屏幕上消失，粘贴要把焦点还给原来的应用。
/// 但失败时得把它**叫回来**：错误是前端弹的轻提示，而提示画在搜索框窗口里，
/// 窗口已经藏起来了就等于什么都没发生——命令悄无声息地失败，用户只会以为没反应。
#[tauri::command]
pub fn execute(id: String, app: AppHandle, registry: State<'_, Registry>) -> Result<(), String> {
    if let Some(view) = registry.view_of(&id) {
        window::show_launcher(&app, view);
        return Ok(());
    }
    window::hide_launcher(&app, true);
    let result = registry.execute(&id, &app);
    if result.is_err() {
        window::show_launcher(&app, window::SEARCH_VIEW);
    }
    result
}

#[tauri::command]
pub fn hide_launcher(app: AppHandle) {
    window::hide_launcher(&app, true);
}

/// 打开设置窗口，并收起搜索框——设置是独立窗口，搜索框留着只会挡路
#[tauri::command]
pub fn open_settings(app: AppHandle) -> Result<(), String> {
    window::hide_launcher(&app, true);
    window::open_settings(&app)
}

/// 通用设置
#[derive(Serialize)]
pub struct GeneralSettings {
    tray_icon: bool,
    suggest_seconds: u32,
    resume_seconds: u32,
    keep_open_in_view: bool,
    /// 呼出搜索框、还没输入时推荐哪些功能
    launcher_defaults: Vec<String>,
}

fn general_of(cfg: &crate::config::AppConfig) -> GeneralSettings {
    GeneralSettings {
        tray_icon: cfg.tray_icon,
        suggest_seconds: cfg.suggest_seconds,
        resume_seconds: cfg.launcher_resume_seconds,
        keep_open_in_view: cfg.keep_open_in_view,
        launcher_defaults: cfg.launcher_defaults.clone(),
    }
}

#[tauri::command]
pub fn general_get(store: State<'_, ConfigStore>) -> GeneralSettings {
    general_of(&store.get())
}

/// 要改的通用设置，没给的字段保持原样。
///
/// 以前每个开关一条命令（`set_tray_icon`、`set_suggest_seconds`、`set_resume_seconds`……），
/// 加一个开关要在 Rust 命令、命令表、前端 api、设置页四个地方各写一遍，
/// 设置页那四个 handler 还是逐字复制的。现在是一条命令、一个 handler。
#[derive(Deserialize)]
pub struct GeneralPatch {
    tray_icon: Option<bool>,
    /// 只对这么多秒内复制的内容给建议，0 为不限
    suggest_seconds: Option<u32>,
    /// 隐藏后保留现场的秒数，0 为每次呼出都从头开始
    resume_seconds: Option<u32>,
    keep_open_in_view: Option<bool>,
    launcher_defaults: Option<Vec<String>>,
}

/// 改完直接把新的设置返回去，省得前端再查一次（以前每个 handler 都要紧跟一个 generalGet）
#[tauri::command]
pub fn general_set(
    patch: GeneralPatch,
    app: AppHandle,
    store: State<'_, ConfigStore>,
) -> Result<GeneralSettings, String> {
    store.update(|c| {
        if let Some(v) = patch.tray_icon {
            c.tray_icon = v;
        }
        if let Some(v) = patch.suggest_seconds {
            c.suggest_seconds = v.min(3600);
        }
        if let Some(v) = patch.resume_seconds {
            c.launcher_resume_seconds = v.min(3600);
        }
        if let Some(v) = patch.keep_open_in_view {
            c.keep_open_in_view = v;
        }
        if let Some(v) = patch.launcher_defaults {
            c.launcher_defaults = v;
        }
    })?;
    let cfg = store.get();
    // 菜单栏图标即时生效，不需要重启
    if patch.tray_icon.is_some() {
        crate::tray::apply(&app, cfg.tray_icon).map_err(|e| e.to_string())?;
    }
    Ok(general_of(&cfg))
}

/// 配置里的推荐功能，展开成搜索结果的样子（认不出来的 ID 自动跳过）。
///
/// **设置页用这个**——它要展示和编辑的就是「配置里写了什么」，不能混进当下处境的条目
#[tauri::command]
pub fn launcher_defaults(store: State<'_, ConfigStore>, registry: State<'_, Registry>) -> Vec<Item> {
    store.get().launcher_defaults.iter().filter_map(|id| registry.item_of(id)).collect()
}

/// 呼出搜索框、还没输入时实际显示的那一屏：**当下处境的条目在前，配置的推荐在后**。
///
/// 搜索框用这个而不是 [`launcher_defaults`]：人在访达里选中了文件，
/// 「复制绝对路径」就该直接摆在那儿，不该还要先打字（见 `Module::context`）
#[tauri::command]
pub fn launcher_items(store: State<'_, ConfigStore>, registry: State<'_, Registry>) -> Vec<Item> {
    let cfg = store.get();
    let mut items = registry.context_items(&cfg);
    let mut seen: std::collections::HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
    // 配置里也写了同一条时只留处境那份（它排在前面）
    items.extend(
        cfg.launcher_defaults
            .iter()
            .filter(|id| seen.insert((*id).clone()))
            .filter_map(|id| registry.item_of(id)),
    );
    items
}

#[derive(Serialize)]
pub struct HotkeyRow {
    id: String,
    title: String,
    module: String,
    accelerator: Option<String>,
    error: Option<String>,
}

#[tauri::command]
pub fn list_hotkeys(
    registry: State<'_, Registry>,
    store: State<'_, ConfigStore>,
    hk: State<'_, HotkeyState>,
) -> Vec<HotkeyRow> {
    let cfg = store.get();
    let bindable = registry.bindable_commands(&cfg);
    let errors = hk.errors();
    let row = |id: String, title: String, module: String| HotkeyRow {
        accelerator: cfg.hotkeys.get(&id).cloned(),
        error: errors.get(&id).cloned(),
        id,
        title,
        module,
    };
    let mut rows = vec![row(
        LAUNCHER_TOGGLE.into(),
        "呼出 / 隐藏搜索框".into(),
        "wtools".into(),
    )];
    rows.extend(bindable.into_iter().map(|c| row(c.id, c.title, c.module)));
    rows
}

#[tauri::command]
pub fn set_hotkey(id: String, accelerator: Option<String>, app: AppHandle) -> Result<(), String> {
    hotkey::set(&app, &id, accelerator)
}

/// 录制快捷键时暂停（true）/ 恢复（false）全局快捷键
#[tauri::command]
pub fn suspend_hotkeys(suspend: bool, app: AppHandle) {
    if suspend {
        hotkey::suspend(&app);
    } else {
        hotkey::apply_all(&app);
    }
}

