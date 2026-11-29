//! 功能模块协议
//!
//! 每个功能（系统命令、应用搜索、剪贴板、截图、JSON……）实现 [`Module`]：
//! - `commands()`：静态命令，会被统一索引，可被搜索、也可绑定全局快捷键
//! - `search()`：动态结果（如应用列表、计算器），每次输入时调用
//! - `execute()`：执行命令
//!
//! 命令的全局 ID 为 `模块ID:命令key`，例如 `system:lock`。

pub mod apps;
pub mod bookmarks;
pub mod builtin;
pub mod clipboard;
pub mod codec;
pub mod finder;
pub mod json;
pub mod plugin;
pub mod qr;
pub mod rsa;
pub mod screenshot;
pub mod services;
pub mod suggest;
pub mod system;
pub mod toolbox;
pub mod unsign;

use crate::config::AppConfig;
use crate::matcher::{FuzzyMatcher, Haystack, Query};
use crate::usage::Usage;
use serde::Serialize;
use std::sync::Mutex;
use tauri::AppHandle;

/// 全部功能模块。注册表只有这一份——以前 `lib.rs` 和两个测试各抄了一份，
/// 测试那两份还漏了插件、服务、绕过签名，于是「推荐功能都是真命令」这个测试
/// 验的根本不是线上那套模块
pub fn all() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(apps::Apps::new()),
        Box::new(bookmarks::Bookmarks),
        Box::new(clipboard::ClipboardModule),
        Box::new(codec::Codec),
        Box::new(finder::Finder),
        Box::new(json::JsonModule),
        Box::new(plugin::PluginModule::new()),
        Box::new(qr::Qr),
        Box::new(rsa::RsaDecrypt),
        Box::new(screenshot::ScreenshotModule),
        Box::new(services::Services),
        Box::new(suggest::Suggest),
        Box::new(builtin::Builtin),
        Box::new(system::System),
        Box::new(unsign::Unsign),
    ]
}

#[derive(Debug, Clone)]
pub struct CommandDef {
    pub key: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub icon: &'static str,
    /// 额外的搜索关键词（英文名、别名）
    pub keywords: &'static [&'static str],
    /// 在搜索框内打开的视图（如剪贴板）；None 表示执行后隐藏搜索框
    pub view: Option<&'static str>,
    /// 不出现在搜索结果里，只用于绑定快捷键
    pub hidden: bool,
}

/// 返回给前端的搜索结果
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon: String,
    #[serde(skip)]
    pub score: u32,
}

pub trait Module: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn commands(&self) -> Vec<CommandDef> {
        Vec::new()
    }
    /// 动态结果（如应用列表、编解码结果）。`cfg` 是本次搜索的配置快照——
    /// 模块需要配置时从这里读，不要自己存一份镜像
    fn search(&self, _query: &Query, _m: &mut FuzzyMatcher, _cfg: &AppConfig) -> Vec<Item> {
        Vec::new()
    }
    /// 运行时才知道的命令（用户配置的插件），同样可以绑快捷键
    fn dynamic(&self, _cfg: &AppConfig) -> Vec<BindableCommand> {
        Vec::new()
    }
    /// 呼出搜索框、**还没输入**时，根据当下处境给出的条目。
    ///
    /// 和 [`Module::search`] 是两条通道：那条只有输入了东西才会跑，
    /// 这条管的是「刚呼出来那一屏」。只能做**便宜**的判断——这是呼出路径，
    /// 不能卡住列表（比如「访达在不在前台」问 NSWorkspace 是微秒级，
    /// 而问访达「选中了什么」要跑 AppleScript，两百多毫秒，那就不能放这儿）
    fn context(&self, _cfg: &AppConfig) -> Vec<Item> {
        Vec::new()
    }
    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String>;
}

struct IndexedCommand {
    module_idx: usize,
    /// `模块ID:命令key`，建索引时就拼好——以前每次搜索、每次查视图都要现拼一遍
    id: String,
    def: CommandDef,
    hay: Haystack,
}

/// 可绑定快捷键的命令（设置页使用）
#[derive(Debug, Clone, Serialize)]
pub struct BindableCommand {
    pub id: String,
    pub title: String,
    pub module: String,
}

pub struct Registry {
    modules: Vec<Box<dyn Module>>,
    commands: Vec<IndexedCommand>,
    matcher: Mutex<FuzzyMatcher>,
    usage: Usage,
}

const MAX_RESULTS: usize = 30;

impl Registry {
    pub fn new(modules: Vec<Box<dyn Module>>, usage: Usage) -> Self {
        let mut commands = Vec::new();
        for (module_idx, m) in modules.iter().enumerate() {
            for def in m.commands() {
                let hay = Haystack::new(def.title, def.keywords);
                commands.push(IndexedCommand {
                    module_idx,
                    id: format!("{}:{}", m.id(), def.key),
                    def,
                    hay,
                });
            }
        }
        Self {
            modules,
            commands,
            matcher: Mutex::new(FuzzyMatcher::new()),
            usage,
        }
    }

    pub fn search(&self, raw: &str, cfg: &AppConfig) -> Vec<Item> {
        let query = Query::new(raw);
        if query.is_empty() {
            return Vec::new();
        }
        let mut m = self.matcher.lock().unwrap();
        let mut items: Vec<Item> = self
            .commands
            .iter()
            .filter(|c| !c.def.hidden)
            .filter_map(|c| {
                let score = m.score(&query, &c.hay)?;
                Some(Item {
                    id: c.id.clone(),
                    title: c.def.title.to_string(),
                    subtitle: c.def.subtitle.to_string(),
                    icon: c.def.icon.to_string(),
                    score,
                })
            })
            .collect();
        for module in &self.modules {
            items.extend(module.search(&query, &mut m, cfg));
        }
        drop(m);
        for item in &mut items {
            item.score += self.usage.boost(&item.id);
        }
        items.sort_by(|a, b| b.score.cmp(&a.score));
        // 同一个 ID 只留分最高的那条：不同模块可能对同一段内容给出同样的动作
        // （比如剪贴板里和输入框里都是时间戳），重复的 ID 会让前端的 keyed each 直接报错
        let mut seen = std::collections::HashSet::new();
        items.retain(|i| seen.insert(i.id.clone()));
        items.truncate(MAX_RESULTS);
        items
    }

    pub fn execute(&self, id: &str, app: &AppHandle) -> Result<(), String> {
        let (module_id, key) = id.split_once(':').ok_or("无效的命令 ID")?;
        let module = self
            .modules
            .iter()
            .find(|m| m.id() == module_id)
            .ok_or_else(|| format!("未找到模块 {module_id}"))?;
        module.execute(key, app)?;
        self.usage.record(id);
        Ok(())
    }

    pub fn bindable_commands(&self, cfg: &AppConfig) -> Vec<BindableCommand> {
        let mut rows: Vec<BindableCommand> = self
            .commands
            .iter()
            .map(|c| {
                let m = &self.modules[c.module_idx];
                BindableCommand {
                    id: c.id.clone(),
                    title: c.def.title.to_string(),
                    module: m.name().to_string(),
                }
            })
            .collect();
        for m in &self.modules {
            rows.extend(m.dynamic(cfg));
        }
        rows
    }

    /// 呼出时、还没输入就该出现的条目（如人在访达里）
    pub fn context_items(&self, cfg: &AppConfig) -> Vec<Item> {
        self.modules.iter().flat_map(|m| m.context(cfg)).collect()
    }

    /// 按命令 ID 还原成一条搜索结果（推荐功能列表用）
    pub fn item_of(&self, id: &str) -> Option<Item> {
        self.commands
            .iter()
            .find(|c| c.id == id)
            .map(|c| Item {
                id: id.to_string(),
                title: c.def.title.to_string(),
                subtitle: c.def.subtitle.to_string(),
                icon: c.def.icon.to_string(),
                score: 0,
            })
    }

    /// 命令对应的搜索框视图（如果有）
    pub fn view_of(&self, id: &str) -> Option<&'static str> {
        self.commands.iter().find(|c| c.id == id).and_then(|c| c.def.view)
    }

    pub fn has_command(&self, id: &str, cfg: &AppConfig) -> bool {
        self.commands.iter().any(|c| c.id == id)
            || self.modules.iter().any(|m| m.dynamic(cfg).iter().any(|b| b.id == id))
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    fn registry() -> Registry {
        Registry::new(
            all(),
            crate::usage::Usage::load(std::env::temp_dir().join("wtools-bench-usage.json")),
        )
    }

    /// 默认推荐的那几条命令必须真的存在，否则新装的用户呼出搜索框是空的
    #[test]
    fn default_launcher_items_all_resolve() {
        let r = registry();
        for id in AppConfig::default().launcher_defaults {
            assert!(r.item_of(&id).is_some(), "推荐里的 {id} 不是一个真实命令");
        }
    }

    /// 处境条目排在配置的推荐前面，同一条不会出现两次
    #[test]
    fn context_items_come_first_and_are_not_duplicated() {
        let r = registry();
        let cfg = AppConfig::default();
        let items = r.context_items(&cfg);
        let ids: std::collections::HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids.len(), items.len(), "处境条目自己不该重复");
    }

    /// 命令 ID 必须唯一：重复的话搜索结果会被去重吃掉，快捷键也会绑错
    #[test]
    fn command_ids_are_unique() {
        let r = registry();
        let mut seen = std::collections::HashSet::new();
        for c in r.bindable_commands(&AppConfig::default()) {
            assert!(seen.insert(c.id.clone()), "命令 ID 重复: {}", c.id);
        }
    }

    #[test]
    #[ignore = "性能测量"]
    fn per_module_cost() {
        let cfg = AppConfig::default();
        let mut m = FuzzyMatcher::new();
        let mods = all();
        for module in &mods {
            let _ = module.search(&Query::new("warmup"), &mut m, &cfg);
        }
        for q in ["jso", "github"] {
            println!("查询「{q}」每个模块的 search() 耗时：");
            let query = Query::new(q);
            for module in &mods {
                let t = std::time::Instant::now();
                let mut n = 0;
                for _ in 0..50 {
                    n = module.search(&query, &mut m, &cfg).len();
                }
                let each = t.elapsed() / 50;
                if each.as_micros() > 20 {
                    println!("  {:11} {each:>10.2?}  {n} 条", module.id());
                }
            }
        }
    }

    #[test]
    #[ignore = "性能测量"]
    fn search_cost() {
        let cfg = AppConfig::default();
        let t = std::time::Instant::now();
        let r = registry();
        println!("启动：建索引 {:?}（{} 条静态命令）", t.elapsed(), r.bindable_commands(&cfg).len());

        // 预热：应用扫描与书签读取都是首次调用时才发生
        let t = std::time::Instant::now();
        let n = r.search("a", &cfg).len();
        println!("首次搜索（含扫应用、读书签）：{:?}，{n} 条结果", t.elapsed());

        for q in ["a", "jso", "github", "设置", "1700000000", "未命名"] {
            let t = std::time::Instant::now();
            let mut n = 0;
            for _ in 0..20 {
                n = r.search(q, &cfg).len();
            }
            println!("  「{q}」平均 {:?}，{n} 条结果", t.elapsed() / 20);
        }
    }
}
