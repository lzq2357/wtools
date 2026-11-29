//! 全局快捷键：配置中的 动作ID → 快捷键，统一注册与分发

use crate::{
    config::{ConfigStore, LAUNCHER_TOGGLE},
    modules::Registry,
    window,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Mutex,
};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

#[derive(Default)]
pub struct HotkeyState {
    /// 快捷键 id → 动作 ID
    bound: Mutex<HashMap<u32, String>>,
    /// 动作 ID → 注册失败原因（供设置页展示）
    errors: Mutex<HashMap<String, String>>,
}

impl HotkeyState {
    pub fn errors(&self) -> HashMap<String, String> {
        self.errors.lock().unwrap().clone()
    }
}

pub fn parse(accel: &str) -> Result<Shortcut, String> {
    accel
        .parse::<Shortcut>()
        .map_err(|e| format!("快捷键格式无效「{accel}」: {e}"))
}

/// 全局快捷键回调（插件在主线程调用）
pub fn on_shortcut(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state != ShortcutState::Pressed {
        return;
    }
    let action = app
        .state::<HotkeyState>()
        .bound
        .lock()
        .unwrap()
        .get(&shortcut.id())
        .cloned();
    if let Some(action) = action {
        dispatch(app, &action);
    }
}

fn dispatch(app: &AppHandle, action: &str) {
    if action == LAUNCHER_TOGGLE {
        window::toggle_launcher(app, window::SEARCH_VIEW);
        return;
    }
    let registry = app.state::<Registry>();
    if let Some(view) = registry.view_of(action) {
        window::toggle_launcher(app, view);
        return;
    }
    if let Err(e) = registry.execute(action, app) {
        crate::log!("[hotkey] 执行 {action} 失败: {e}");
    }
}

/// 按当前配置重新注册全部快捷键，返回注册失败的动作
pub fn apply_all(app: &AppHandle) -> HashMap<String, String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let state = app.state::<HotkeyState>();
    let mut bound = state.bound.lock().unwrap();
    let mut errors = HashMap::new();
    bound.clear();

    let registry = app.state::<Registry>();
    let store = app.state::<ConfigStore>();
    migrate_renamed(&store);
    // 功能被删掉后，配置里可能还留着它的绑定。不清掉的话那个组合键会被白白占住：
    // 注册得上、按下去却没有对应的命令可执行
    let mut stale = Vec::new();

    let cfg = store.get();
    for (action, accel) in cfg.hotkeys.clone() {
        if action != LAUNCHER_TOGGLE && !registry.has_command(&action) {
            stale.push(action);
            continue;
        }
        let result = parse(&accel).and_then(|sc| {
            gs.register(sc)
                .map(|_| sc)
                .map_err(|e| format!("注册失败（可能被其他应用占用）: {e}"))
        });
        match result {
            Ok(sc) => {
                bound.insert(sc.id(), action);
            }
            Err(e) => {
                crate::log!("[hotkey] {action} = {accel}: {e}");
                errors.insert(action, e);
            }
        }
    }
    *state.errors.lock().unwrap() = errors.clone();
    if !stale.is_empty() {
        crate::log!("[hotkey] 清掉已失效的绑定: {}", stale.join(", "));
        let _ = store.update(|c| {
            for action in &stale {
                c.hotkeys.remove(action);
            }
        });
    }
    errors
}

/// 功能被拆出去、命令 ID 跟着变的，把用户配过的快捷键挪过去。
///
/// 不挪的话这些绑定会被下面的「清掉已失效的绑定」当成垃圾删掉，
/// 用户配好的快捷键就这么无声无息地没了
///
/// 旧 ID → 新 ID
const RENAMED: [(&str, &str); 2] = [
    // 对比从 JSON 工具里拆成了独立的「文本对比」
    ("json:diff", "diff:open"),
    // 收藏从剪贴板里拆成了独立功能
    ("clipboard:favorites", "fav:open"),
];

/// 这份配置里有哪些绑定需要搬家。新 ID 上已经有绑定了就不动——
/// 用户后配的那个才是他现在想要的
fn renamed_moves(hotkeys: &BTreeMap<String, String>) -> Vec<(&'static str, &'static str)> {
    RENAMED
        .into_iter()
        .filter(|(old, new)| hotkeys.contains_key(*old) && !hotkeys.contains_key(*new))
        .collect()
}

fn migrate_renamed(store: &ConfigStore) {
    let moving = renamed_moves(&store.get().hotkeys);
    if moving.is_empty() {
        return;
    }
    let _ = store.update(|c| {
        for (old, new) in &moving {
            if let Some(accel) = c.hotkeys.remove(*old) {
                crate::log!("[hotkey] {old} 已改名为 {new}，快捷键 {accel} 跟着搬过去");
                c.hotkeys.insert(new.to_string(), accel);
            }
        }
    });
}

/// 设置页录制快捷键期间暂停全部全局快捷键，否则按下已绑定的组合会被拦截
pub fn suspend(app: &AppHandle) {
    let _ = app.global_shortcut().unregister_all();
    app.state::<HotkeyState>().bound.lock().unwrap().clear();
}

/// 设置或清除某个动作的快捷键
pub fn set(app: &AppHandle, action: &str, accel: Option<String>) -> Result<(), String> {
    let registry = app.state::<Registry>();
    if action != LAUNCHER_TOGGLE && !registry.has_command(action) {
        return Err(format!("未知动作 {action}"));
    }
    if action == LAUNCHER_TOGGLE && accel.is_none() {
        return Err("呼出搜索框的快捷键不能为空".into());
    }

    let store = app.state::<ConfigStore>();
    let previous = store.get().hotkeys.get(action).cloned();

    if let Some(accel) = &accel {
        let id = parse(accel)?.id();
        let conflict = store.get().hotkeys.clone().into_iter().find(|(other, other_accel)| {
            other != action && parse(other_accel).map(|s| s.id()).ok() == Some(id)
        });
        if let Some((other, _)) = conflict {
            return Err(format!("与「{}」的快捷键冲突", action_title(app, &other)));
        }
    }

    let write = |value: Option<String>| {
        store.update(|cfg| match value {
            Some(v) => {
                cfg.hotkeys.insert(action.to_string(), v);
            }
            None => {
                cfg.hotkeys.remove(action);
            }
        })
    };

    write(accel)?;
    let errors = apply_all(app);
    if let Some(err) = errors.get(action) {
        // 注册失败则回滚，避免把不可用的快捷键留在配置里
        let err = err.clone();
        write(previous)?;
        apply_all(app);
        return Err(err);
    }
    Ok(())
}

pub fn action_title(app: &AppHandle, action: &str) -> String {
    if action == LAUNCHER_TOGGLE {
        return "呼出搜索框".into();
    }
    app.state::<Registry>()
        .bindable_commands()
        .into_iter()
        .find(|c| c.id == action)
        .map(|c| c.title)
        .unwrap_or_else(|| action.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// 功能拆分改了命令 ID，用户配过的快捷键要跟着搬，不能被当垃圾清掉
    #[test]
    fn renamed_bindings_move_to_the_new_id() {
        let moves = renamed_moves(&map(&[("json:diff", "Alt+D"), ("clipboard:open", "Alt+C")]));
        assert_eq!(moves, [("json:diff", "diff:open")]);

        // 新 ID 上已经有绑定了就别覆盖——那是用户后来自己配的
        assert!(renamed_moves(&map(&[("json:diff", "Alt+D"), ("diff:open", "Alt+X")])).is_empty());

        // 没配过旧的自然什么都不用做
        assert!(renamed_moves(&map(&[("clipboard:open", "Alt+C")])).is_empty());
    }
}
