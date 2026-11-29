//! 暴露给前端的命令

use crate::{
    config::{ConfigStore, LAUNCHER_TOGGLE},
    hotkey::{self, HotkeyState},
    matcher::{FuzzyMatcher, Haystack, Query},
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

/// 给前端那些本地筛选框用的模糊匹配：传一列名字，返回命中的下标（按分数排）。
///
/// 界面上的筛选框原来都是 `name.includes(query)`，中文名只能一个字一个字敲。
/// 拼音表和匹配规则都在 Rust 这边（搜索框、书签用的是同一套），
/// 与其在前端再实现一份、还得各处对齐，不如把名字送过来让它来筛——
/// 列表都是几百条短字符串，一次往返的开销可以忽略
#[tauri::command]
pub fn fuzzy_filter(query: String, items: Vec<String>) -> Vec<usize> {
    let q = Query::new(&query);
    if q.is_empty() {
        return (0..items.len()).collect();
    }
    let mut m = FuzzyMatcher::new();
    let mut hits: Vec<(u32, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, name)| m.score(&q, &Haystack::new(name, &[])).map(|s| (s, i)))
        .collect();
    // 分数高的在前；同分保持原来的顺序
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|(_, i)| i).collect()
}

/// 从搜索框执行：视图类命令（如剪贴板）在搜索框内切换；其他命令先收起搜索框再执行。
///
/// 先收起是必须的——截图要先让搜索框从屏幕上消失，粘贴要把焦点还给原来的应用。
/// 但失败时得把它**叫回来**：错误是前端弹的轻提示，而提示画在搜索框窗口里，
/// 窗口已经藏起来了就等于什么都没发生——命令悄无声息地失败，用户只会以为没反应。
#[tauri::command]
pub fn execute(
    id: String,
    // ⌘回车：能多开的窗口另开一扇，而不是唤起已有的那扇。不能多开的忽略它
    fresh: Option<bool>,
    app: AppHandle,
    registry: State<'_, Registry>,
) -> Result<(), String> {
    if let Some(view) = registry.view_of(&id) {
        window::show_launcher(&app, view);
        return Ok(());
    }
    window::hide_launcher(&app);
    let result = window::with_fresh(fresh.unwrap_or(false), || registry.execute(&id, &app));
    if result.is_err() {
        window::show_launcher(&app, window::SEARCH_VIEW);
    }
    result
}

/// 前端说「把我收起来」。谁喊的收谁：收藏 / 剪贴板面板喊的收它自己，其余的收搜索框
#[tauri::command]
pub fn hide_launcher(window: tauri::WebviewWindow, app: AppHandle) {
    if crate::clip_panel::is_panel(window.label()) {
        crate::clip_panel::hide(&app, window.label());
    } else {
        crate::window::hide_launcher(&app);
    }
}

/// 打开设置窗口，并收起搜索框——设置是独立窗口，搜索框留着只会挡路
#[tauri::command]
pub fn open_settings(app: AppHandle) -> Result<(), String> {
    window::hide_launcher(&app);
    window::open_settings(&app)
}

/// 通用设置
#[derive(Serialize)]
pub struct GeneralSettings {
    tray_icon: bool,
    suggest_seconds: u32,
    resume_seconds: u32,
    /// 呼出搜索框、还没输入时推荐哪些功能
    launcher_defaults: Vec<String>,
    /// 搜索框里出现哪几类结果
    sources: crate::config::SearchSources,
}

fn general_of(cfg: &crate::config::AppConfig) -> GeneralSettings {
    GeneralSettings {
        tray_icon: cfg.tray_icon,
        suggest_seconds: cfg.suggest_seconds,
        resume_seconds: cfg.launcher_resume_seconds,
        launcher_defaults: cfg.launcher_defaults.clone(),
        sources: cfg.sources.clone(),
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
    launcher_defaults: Option<Vec<String>>,
    /// 搜索框的结果来源，整组一起给
    sources: Option<crate::config::SearchSources>,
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
        if let Some(v) = patch.launcher_defaults {
            c.launcher_defaults = v;
        }
        if let Some(v) = patch.sources {
            c.sources = v;
        }
    })?;
    let cfg = store.get();
    // 菜单栏图标即时生效，不需要重启
    if patch.tray_icon.is_some() {
        crate::tray::apply(&app, cfg.tray_icon).map_err(|e| e.to_string())?;
    }
    Ok(general_of(&cfg))
}

/// 呼出搜索框、还没输入时实际显示的那一屏：**当下处境的条目在前，配置的推荐在后**。
///
/// 设置页不用这个——那边要展示和编辑的是「配置里写了什么」，混进当下处境的条目
/// 就改不动了；它直接拿 `general_get` 里的 `launcher_defaults`。
/// 这边则要带上处境：人在访达里选中了文件，「复制绝对路径」就该直接摆在那儿，
/// 不该还要先打字（见 `Module::context`）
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
    let bindable = registry.bindable_commands();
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

/// 日志文件在哪，以及「在访达里打开」。
///
/// 截图卡住、快捷键没反应这类问题事后没法复现，得让用户能把日志捞出来
#[tauri::command]
pub fn log_path() -> String {
    crate::log::path().to_string_lossy().into_owned()
}

#[tauri::command]
pub fn log_reveal() -> Result<(), String> {
    crate::mac::reveal(crate::log::path())
}

/// 搜索框里能出现的一个条目，设置页用来逐个勾选
#[derive(Serialize)]
pub struct SearchEntry {
    /// 应用是 .app 的绝对路径，命令是 `模块ID:命令key`
    id: String,
    title: String,
    /// 给人看的第二行：应用是路径，命令是它自己的说明
    subtitle: String,
    /// 命令的图标（emoji）。应用没有——给几百个应用抠图标不值当，
    /// 那一页靠名字和路径认就够了
    icon: Option<String>,
}

/// 搜索框里能出现的全部功能命令。
///
/// 整类开关只能「全要或全不要」，可真正想挡的往往只是其中几个入口
#[tauri::command]
pub fn search_commands(registry: State<'_, Registry>) -> Vec<SearchEntry> {
    registry
        .searchable_commands()
        .into_iter()
        .map(|c| SearchEntry { id: c.id, title: c.title, subtitle: c.subtitle, icon: Some(c.icon) })
        .collect()
}

/// 已索引到的全部本机应用
#[tauri::command]
pub fn search_apps() -> Vec<SearchEntry> {
    let home = std::env::var("HOME").unwrap_or_default();
    crate::modules::apps::catalog()
        .into_iter()
        .map(|(title, path)| {
            let subtitle = match path.strip_prefix(&home) {
                Some(rest) if !home.is_empty() => format!("~{rest}"),
                _ => path.clone(),
            };
            SearchEntry { id: path, title, subtitle, icon: None }
        })
        .collect()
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


#[cfg(test)]
mod tests {
    use super::*;

    /// 界面上的筛选框要能用拼音找中文名字
    #[test]
    fn fuzzy_filter_understands_pinyin() {
        let apps: Vec<String> =
            ["腾讯会议", "访达", "Visual Studio Code", "数据库管理器"].iter().map(|s| s.to_string()).collect();
        let names = |q: &str| -> Vec<&str> {
            fuzzy_filter(q.into(), apps.clone()).into_iter().map(|i| apps[i].as_str()).collect()
        };
        // 全拼
        assert_eq!(names("tengxun"), ["腾讯会议"]);
        // 首字母
        assert_eq!(names("txhy"), ["腾讯会议"]);
        assert_eq!(names("sjk"), ["数据库管理器"]);
        // 英文名的单词首字母照旧
        assert_eq!(names("vsc"), ["Visual Studio Code"]);
        // 原文也还能搜
        assert_eq!(names("访达"), ["访达"]);
        // 空查询给全量，顺序不变
        assert_eq!(fuzzy_filter(String::new(), apps.clone()), [0, 1, 2, 3]);
        // 谁都不像的返回空
        assert!(fuzzy_filter("zzzzz".into(), apps.clone()).is_empty());
    }
}
