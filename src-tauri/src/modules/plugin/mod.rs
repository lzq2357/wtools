//! 用户自定义插件：在设置里写一条配置就是一个命令，不需要重新编译
//!
//! 刻意做成**声明式**的，不是动态库、也不是独立进程：
//! - 动态库要求插件和主程序用完全相同的 rustc 与依赖版本编译（Rust 没有稳定 ABI），
//!   插件崩了还会把整个 app 带崩；
//! - 独立进程 / webview 每个插件几十上百 MB、冷启动几百毫秒，正是 wtools 要替代的东西。
//!
//! 这里插件只声明「叫什么、怎么触发、执行什么」，**匹配仍然走主程序那张索引**，
//! 热路径上不多花一分钱；只有用户按下回车才去开网址或跑脚本。
//!
//! 两种触发方式：
//! - 直接搜索标题 / 关键词，输入取自剪贴板（`input = "clipboard"`）或不需要输入（`"none"`）
//! - 带触发词：配了 `prefix = "g"` 后，输入 `g 关键词` 就把「关键词」作为输入

use super::{BindableCommand, CommandDef, Item, Module};
use crate::actions::{self, Input, Outcome};
use crate::config::{ActionOutput, AppConfig, ClipKind, CustomAction, PluginDef, PluginInput};
use crate::matcher::{FuzzyMatcher, Haystack, Query};
use crate::modules::clipboard::pasteboard::{self, Peek};
use crate::modules::clipboard::ClipboardService;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

const ID: &str = "plugin";

/// 带触发词命中时，排在普通搜索结果前面
const PREFIX_SCORE: u32 = 9_300;

/// 已加载的插件：配置 + 预先算好的匹配串
struct Loaded {
    def: PluginDef,
    hay: Haystack,
}

/// 插件模块。
///
/// 配置的唯一真相是 `config.json`，这里只缓存「按配置算好的匹配串」——
/// 以前是反过来的：插件列表存在一个 `static` 里，启动时灌一次、
/// 设置页保存时再灌一次，忘了灌就出现「设置改了不生效」。
pub struct PluginModule {
    /// (配置指纹, 编译好的匹配串)。配置没变就不重算，按键路径上不花钱
    cache: Mutex<Option<(u64, Vec<Loaded>)>>,
    /// 带触发词时，用户在触发词后面输入的内容（只对下一次执行有效）
    prefix_input: Mutex<Option<(String, String)>>,
}

impl PluginModule {
    pub fn new() -> Self {
        Self { cache: Mutex::new(None), prefix_input: Mutex::new(None) }
    }

    /// 只取影响匹配的字段：算一遍比重建 Haystack（含拼音）便宜一个量级
    fn fingerprint(plugins: &[PluginDef]) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        plugins.len().hash(&mut h);
        for p in plugins {
            p.id.hash(&mut h);
            p.title.hash(&mut h);
            p.keywords.hash(&mut h);
            p.prefix.hash(&mut h);
            p.subtitle.hash(&mut h);
            p.icon.hash(&mut h);
        }
        h.finish()
    }

    fn compile(plugins: &[PluginDef]) -> Vec<Loaded> {
        plugins
            .iter()
            .map(|def| {
                let kw: Vec<&str> = def.keywords.iter().map(String::as_str).collect();
                Loaded { def: def.clone(), hay: Haystack::new(&def.title, &kw) }
            })
            .collect()
    }

    /// 拿到与当前配置一致的匹配串，必要时重建
    fn with_loaded<T>(&self, plugins: &[PluginDef], f: impl FnOnce(&[Loaded]) -> T) -> T {
        let fp = Self::fingerprint(plugins);
        let mut guard = self.cache.lock().unwrap();
        match &*guard {
            Some((cached, loaded)) if *cached == fp => f(loaded),
            _ => {
                let loaded = Self::compile(plugins);
                let out = f(&loaded);
                *guard = Some((fp, loaded));
                out
            }
        }
    }
}

impl Default for PluginModule {
    fn default() -> Self {
        Self::new()
    }
}

/// 插件要处理的输入
fn input_for(def: &PluginDef, prefix_text: Option<String>) -> Input {
    if let Some(text) = prefix_text {
        return Input { kind: "text", text, file: None };
    }
    match def.input {
        PluginInput::Clipboard => match pasteboard::peek() {
            Some(Peek::Text(s)) => Input { kind: "text", text: s, file: None },
            Some(Peek::Files(paths)) => Input {
                kind: "files",
                text: paths.join("\n"),
                file: paths.first().cloned(),
            },
            _ => Input { kind: "text", text: String::new(), file: None },
        },
        PluginInput::None => Input { kind: "text", text: String::new(), file: None },
    }
}

/// 插件配置转成执行器认识的形状
fn as_action(def: &PluginDef) -> CustomAction {
    CustomAction {
        id: def.id.clone(),
        name: def.title.clone(),
        kind: def.kind,
        template: def.template.clone(),
        applies_to: vec![ClipKind::Text, ClipKind::Files],
        output: def.output,
    }
}

/// 处理脚本输出：复制 / 粘贴 / 不处理
fn handle_output(app: &AppHandle, def: &PluginDef, out: String) -> Result<(), String> {
    if out.is_empty() || def.output == ActionOutput::None {
        return Ok(());
    }
    let svc = app.state::<Arc<ClipboardService>>();
    svc.record_text(app, &out, &def.title);
    // 插件没有自己的窗口，配成「弹窗显示」时按复制处理
    svc.deliver(app, vec![pasteboard::Content::Text(out)], def.output == ActionOutput::Paste)
}

/// 列表里第一个重复的 ID（ID 重复会让快捷键绑到另一条上）
fn first_duplicate_id(list: &[PluginDef]) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    list.iter().find(|p| !seen.insert(p.id.as_str())).map(|p| p.id.clone())
}

/// 匹配：先看触发词（`g 关键词` 命中了就只给这一条），否则按标题 / 关键词模糊匹配。
/// 返回结果和「触发词后面输入了什么」，不碰全局状态，方便单测
fn match_plugins(
    plugins: &[Loaded],
    query: &Query,
    m: &mut FuzzyMatcher,
) -> (Vec<Item>, Option<(String, String)>) {
    let item = |p: &Loaded, title: String, score: u32| Item {
        id: format!("{ID}:{}", p.def.id),
        title,
        subtitle: p.def.subtitle.clone(),
        icon: p.def.icon.clone(),
        score,
    };
    if let Some((head, rest)) = query.text().split_once(char::is_whitespace) {
        let rest = rest.trim();
        let head = head.to_lowercase();
        if !rest.is_empty() {
            if let Some(p) = plugins
                .iter()
                .find(|p| p.def.prefix.as_deref().is_some_and(|x| x.to_lowercase() == head))
            {
                let title = format!("{}：{rest}", p.def.title);
                return (
                    vec![item(p, title, PREFIX_SCORE)],
                    Some((p.def.id.clone(), rest.to_string())),
                );
            }
        }
    }
    let items = plugins
        .iter()
        .filter_map(|p| {
            let score = m.score(query, &p.hay)?;
            Some(item(p, p.def.title.clone(), score))
        })
        .collect();
    (items, None)
}

impl Module for PluginModule {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "插件"
    }

    /// 插件是运行时才知道的，没有静态命令
    fn commands(&self) -> Vec<CommandDef> {
        Vec::new()
    }

    /// 可绑快捷键的命令列表（设置页用）
    fn dynamic(&self, cfg: &AppConfig) -> Vec<BindableCommand> {
        cfg.plugins
            .iter()
            .map(|p| BindableCommand {
                id: format!("{ID}:{}", p.id),
                title: p.title.clone(),
                module: "插件".into(),
            })
            .collect()
    }

    fn search(&self, query: &Query, m: &mut FuzzyMatcher, cfg: &AppConfig) -> Vec<Item> {
        let (items, prefix_input) =
            self.with_loaded(&cfg.plugins, |loaded| match_plugins(loaded, query, m));
        *self.prefix_input.lock().unwrap() = prefix_input;
        items
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        let def = app
            .state::<crate::config::ConfigStore>()
            .get()
            .plugins
            .iter()
            .find(|p| p.id == key)
            .cloned()
            .ok_or_else(|| format!("插件不存在: {key}"))?;
        // 触发词输入只对本次执行有效
        let prefix_text = self
            .prefix_input
            .lock()
            .unwrap()
            .take()
            .filter(|(id, _)| *id == def.id)
            .map(|(_, text)| text);
        let input = input_for(&def, prefix_text);
        match actions::run(&as_action(&def), &input)? {
            Outcome::Done => Ok(()),
            Outcome::Output(out) => handle_output(app, &def, out),
        }
    }
}

pub mod commands {
    use super::*;
    use crate::config::ConfigStore;
    use tauri::State;

    #[tauri::command]
    pub fn plugin_list(store: State<'_, ConfigStore>) -> Vec<PluginDef> {
        store.get().plugins.clone()
    }

    /// 保存整份插件列表（设置页改完一次性提交），立即生效
    #[tauri::command]
    pub fn plugin_save(list: Vec<PluginDef>, app: AppHandle, store: State<'_, ConfigStore>) -> Result<(), String> {
        for p in &list {
            if p.id.trim().is_empty() || p.title.trim().is_empty() {
                return Err("插件需要 ID 和名称".into());
            }
            if p.template.trim().is_empty() {
                return Err(format!("「{}」还没填网址或命令", p.title));
            }
        }
        if let Some(dup) = first_duplicate_id(&list) {
            return Err(format!("插件 ID 重复：{dup}"));
        }
        // 配置就是唯一真相，存下去就生效（搜索时按它重算匹配串）
        store.update(|c| c.plugins = list)?;
        // 插件可以绑快捷键，改动后重新注册一遍
        crate::hotkey::apply_all(&app);
        Ok(())
    }

    /// 一键检测（复用自定义操作那套）
    #[tauri::command]
    pub fn plugin_test(plugin: PluginDef) -> actions::TestResult {
        actions::test(&as_action(&plugin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ActionKind;

    fn def(id: &str, title: &str, prefix: Option<&str>) -> PluginDef {
        PluginDef {
            id: id.into(),
            title: title.into(),
            subtitle: String::new(),
            icon: "🔌".into(),
            keywords: vec!["search".into()],
            prefix: prefix.map(str::to_string),
            input: PluginInput::None,
            kind: ActionKind::Url,
            template: "https://www.google.com/search?q={text}".into(),
            output: ActionOutput::None,
        }
    }

    /// 按配置造出已加载的插件（不碰全局，测试之间互不干扰）
    fn loaded(defs: Vec<PluginDef>) -> Vec<Loaded> {
        defs.into_iter()
            .map(|def| {
                let kw: Vec<&str> = def.keywords.iter().map(String::as_str).collect();
                let hay = Haystack::new(&def.title, &kw);
                Loaded { def, hay }
            })
            .collect()
    }

    #[test]
    fn prefix_takes_priority_and_remembers_input() {
        let plugins = loaded(vec![def("g", "谷歌搜索", Some("g"))]);
        let m = &mut FuzzyMatcher::new();
        let (items, input) = match_plugins(&plugins, &Query::new("g rust 所有权"), m);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "谷歌搜索：rust 所有权");
        assert_eq!(input, Some(("g".into(), "rust 所有权".into())));
    }

    #[test]
    fn title_and_keywords_are_searchable() {
        let plugins = loaded(vec![def("g", "谷歌搜索", Some("g"))]);
        let m = &mut FuzzyMatcher::new();
        let mut hit = |q: &str| match_plugins(&plugins, &Query::new(q), m).0.len();
        assert_eq!(hit("谷歌"), 1);
        assert_eq!(hit("search"), 1);
        // 拼音也能命中（走的是主程序那套匹配）
        assert_eq!(hit("guge"), 1);
        assert_eq!(hit("完全无关的词"), 0);
        // 触发词后面没内容时不算命中，退回普通匹配
        assert_eq!(match_plugins(&plugins, &Query::new("g"), m).1, None);
    }

    #[test]
    fn plugins_are_bindable_to_hotkeys() {
        let cfg = AppConfig {
            plugins: vec![def("g", "谷歌搜索", None), def("x", "另一个", None)],
            ..Default::default()
        };
        let ids: Vec<String> =
            PluginModule::new().dynamic(&cfg).into_iter().map(|b| b.id).collect();
        assert_eq!(ids, ["plugin:g", "plugin:x"]);
    }

    /// 配置变了，搜索结果就得跟着变——不需要谁去「重新加载」一下
    #[test]
    fn config_change_is_picked_up_without_reload() {
        let module = PluginModule::new();
        let m = &mut FuzzyMatcher::new();
        let one = AppConfig { plugins: vec![def("g", "谷歌搜索", None)], ..Default::default() };
        assert_eq!(module.search(&Query::new("谷歌"), m, &one).len(), 1);
        let renamed = AppConfig { plugins: vec![def("g", "改了个名", None)], ..Default::default() };
        assert_eq!(module.search(&Query::new("谷歌"), m, &renamed).len(), 0);
        assert_eq!(module.search(&Query::new("改了"), m, &renamed).len(), 1);
    }

    /// 重复 ID 要在保存时就拦住
    #[test]
    fn duplicate_ids_are_rejected() {
        let list = vec![def("g", "一", None), def("g", "二", None)];
        assert_eq!(first_duplicate_id(&list), Some("g".into()));
        assert_eq!(first_duplicate_id(&[def("a", "一", None)]), None);
    }
}
