//! 用户配置：JSON 文件，位于 ~/Library/Application Support/com.wtools.app/config.json
//!
//! 配置是**唯一真相**：模块不再自己留一份镜像（以前书签的黑名单、插件列表各存一份
//! `static`，靠启动时手工灌入 + 每个 setter 再灌一次来同步，漏一处就是「设置改了不生效」）。
//! 读取走 [`ConfigStore::get`]，拿到的是 `Arc`，克隆只加引用计数——搜索框每次失焦、
//! 每次呼出都要读配置，深拷贝整份配置（插件、自定义操作、系统增强全树）是划不来的。

use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, RwLock},
};
use tauri::{AppHandle, Manager};

/// 呼出/隐藏搜索框的动作 ID（不是搜索结果，但和命令共用快捷键表）
pub const LAUNCHER_TOGGLE: &str = "launcher.toggle";

// ---------------------------------------------------------------- 枚举
//
// 这些字段以前都是 `String`，取值靠各处 `match s.as_str()` 自己判断，写错只在运行时炸。
// 用枚举表达之后，非法值在解析配置时就被挡住，执行路径上不必再处理「未知类型」。
// serde 的 lowercase 命名与旧配置文件里的字符串一致，老配置照常读。

/// 操作类型：打开网址 / 运行 Shell 命令
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionKind {
    Url,
    Shell,
}

/// Shell 输出怎么处理
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionOutput {
    /// 不处理
    None,
    /// 弹窗显示（仅剪贴板的自定义操作用；插件没有窗口，等同于复制）
    #[default]
    Show,
    Copy,
    Paste,
}

/// 剪贴板记录的内容类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipKind {
    Text,
    Image,
    Files,
}

/// 逐个元素容错地读一个列表：坏掉的那条跳过，不要让整份配置跟着作废。
///
/// 插件和自定义操作是用户手写得最多的地方（也可能被外部工具改）。
/// 一条写错就整份配置回退默认、所有快捷键和设置全丢，代价太大。
fn lenient_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let raw = Vec::<serde_json::Value>::deserialize(d)?;
    let mut out = Vec::with_capacity(raw.len());
    for v in raw {
        match serde_json::from_value::<T>(v) {
            Ok(item) => out.push(item),
            Err(e) => crate::log!("[config] 跳过一条无法解析的配置: {e}"),
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// 动作 ID（`launcher.toggle` 或 `模块:命令`）→ 快捷键，如 `Alt+Space`
    pub hotkeys: BTreeMap<String, String>,
    /// 是否在菜单栏显示 wtools 图标。关掉后用快捷键呼出搜索框，
    /// 或在访达 / 启动台里点一下 wtools 打开设置窗口
    pub tray_icon: bool,
    /// 呼出搜索框时，只对「这么多秒内复制的」内容给建议；0 表示不限时间
    pub suggest_seconds: u32,
    /// 搜索框隐藏后保留现场多少秒：这段时间内再呼出，还是上次的视图和搜索结果；
    /// 0 表示每次呼出都从头开始
    pub launcher_resume_seconds: u32,
    /// 呼出搜索框、还没输入时推荐哪些功能，按这里的顺序排。
    /// 元素是命令 ID（`模块ID:命令key`），认不出来的会被忽略
    pub launcher_defaults: Vec<String>,
    pub clipboard: ClipboardConfig,
    pub favorites: FavoritesConfig,
    pub bookmarks: BookmarksConfig,
    /// 搜索框里出现哪几类结果
    pub sources: SearchSources,
    /// 工具窗口上次的大小和位置，关掉再开还是原样
    pub windows: BTreeMap<String, WindowBox>,
    /// 服务控制台的 host.py 路径；None 表示按惯例自动找
    pub services_host: Option<String>,
    /// 上次导入 RSA 私钥的配置文件路径（只记路径，私钥在钥匙串里）
    pub rsa_import_path: Option<String>,
    pub enhance: crate::enhance::EnhanceConfig,
    /// 网页搜索：`g 关键词` 这类
    pub web_search: WebSearchConfig,
}

/// 网页搜索
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebSearchConfig {
    pub enabled: bool,
    /// 没点名用哪个引擎时，也在结果最下面挂上「用 X 搜索」
    pub fallback: bool,
    /// 用哪个浏览器打开（应用名，如 `Google Chrome`）；空串表示系统默认浏览器
    pub browser: String,
    /// 按顺序排；兜底用的是前两个
    pub engines: Vec<WebEngine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebEngine {
    /// 点名用的短关键字（`g`），可以留空——留空就只能用名字点名
    pub keyword: String,
    pub name: String,
    /// 搜索网址，`{query}` 会被换成输入的词
    pub url: String,
}

impl Default for WebSearchConfig {
    fn default() -> Self {
        let engine = |keyword: &str, name: &str, url: &str| WebEngine {
            keyword: keyword.into(),
            name: name.into(),
            url: url.into(),
        };
        Self {
            enabled: true,
            fallback: true,
            browser: "Google Chrome".into(),
            engines: vec![
                engine("g", "Google", "https://www.google.com/search?q={query}"),
                engine("b", "Bing", "https://www.bing.com/search?q={query}"),
                engine("bd", "百度", "https://www.baidu.com/s?wd={query}"),
                engine("gh", "GitHub", "https://github.com/search?q={query}"),
            ],
        }
    }
}

/// 搜索框的结果来源。每一类都能单独关掉。
///
/// 关掉不是「少搜一点」，是**彻底不参与**：那一类的匹配根本不跑，
/// 按键路径上也就没有它的开销。
///
/// 剪贴板和收藏默认是关的——它们的内容量大、噪音也大，
/// 想在主搜索框里直接捞历史/收藏的人自己打开
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSources {
    /// 本机应用
    pub apps: bool,
    /// 各功能的入口命令（JSON 格式化、截图……）。
    /// 关掉之后搜索框就只剩别的来源了，等于把功能入口藏起来，慎用
    pub commands: bool,
    pub bookmarks: bool,
    /// 剪贴板历史的内容
    pub clipboard: bool,
    /// 收藏的内容
    pub favorites: bool,
    /// 不参与搜索的应用，存 .app 的绝对路径。
    ///
    /// 整类开关是「全有或全无」，但真实的噪音往往只来自几个：
    /// 装了一堆没在用的、或者名字正好和常用应用撞车的。
    /// 这里排除掉的在搜索框里彻底不出现
    pub hidden_apps: Vec<String>,
    /// 不参与搜索的功能命令，存 `模块ID:命令key`。
    /// 不常用的入口挡掉，搜起来干净；它的全局快捷键照常生效
    pub hidden_commands: Vec<String>,
}

impl Default for SearchSources {
    fn default() -> Self {
        Self {
            apps: true,
            commands: true,
            bookmarks: true,
            clipboard: false,
            favorites: false,
            hidden_apps: Vec::new(),
            hidden_commands: Vec::new(),
        }
    }
}

/// 工具窗口记住的几何信息（逻辑像素）。位置可能因为外接屏拔掉而失效，
/// 用的时候要和当前屏幕核对一遍，见 `window::restore_box`
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WindowBox {
    pub width: f64,
    pub height: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// 记下位置时窗口所在那块屏幕的逻辑尺寸。屏幕换了（拔了外接屏、换了分辨率），
    /// 原来的坐标在新屏上就是个没道理的位置——没有这个字段的旧记录同样当作不可信
    #[serde(default)]
    pub screen: Option<(f64, f64)>,
}

/// 开箱即用的推荐功能：覆盖最常用的几件事，用户可以在设置里改
fn default_launcher_items() -> Vec<String> {
    ["clipboard:open", "screenshot:capture", "json:format", "codec:base64", "qr:make-clipboard"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// 搜索时只在多大范围里找。
///
/// 剪贴板攒到几千条之后，每按一个键都要全表匹配一遍，拼音兜底还要再捞几百条
/// 回 Rust 里排序；而真正要找的东西几乎总在最近那一段里。
/// 两个条件取交集，各自 0 表示这一条不限
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchScope {
    /// 只在最近这么多条里找（按最后使用时间排）；0 = 不限
    pub max_items: u32,
    /// 只在最近这么多天里找；0 = 不限
    pub max_days: u32,
}

impl SearchScope {
    /// 不设限
    pub const ALL: Self = Self { max_items: 0, max_days: 0 };

    /// 时间窗的起点（Unix 秒）；不限天数时为 0，调用方按「0 即不过滤」处理
    pub fn since(&self, now: i64) -> i64 {
        if self.max_days == 0 {
            0
        } else {
            now - i64::from(self.max_days) * 86_400
        }
    }

    /// 扫描窗口的 SQL LIMIT；不限条数时是 -1（SQLite 的「不限」写法）
    pub fn scan_limit(&self) -> i64 {
        if self.max_items == 0 { -1 } else { i64::from(self.max_items) }
    }
}

impl Default for SearchScope {
    fn default() -> Self {
        Self::ALL
    }
}

/// 收藏：和剪贴板共用一份数据，但用的时候是两件事，所以单独一份配置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FavoritesConfig {
    /// 收藏列表中每条最多显示的行数。单独配：收藏多是长 SQL、清单这类东西，
    /// 剪贴板历史则是随手复制的碎片，两边想看的行数不一样
    pub max_lines: u32,
    /// 收藏过的内容不再出现在剪贴板历史里（两边各管各的）
    pub hide_in_history: bool,
    /// 搜索范围。收藏默认不限：攒着就是为了几个月后还能翻出来，
    /// 条数也远少于历史，没有限制的必要
    pub search_scope: SearchScope,
}

impl Default for FavoritesConfig {
    fn default() -> Self {
        Self { max_lines: 8, hide_in_history: false, search_scope: SearchScope::ALL }
    }
}

/// 书签搜索
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BookmarksConfig {
    /// 不参与搜索的文件夹（小写，含其所有子文件夹）
    pub blacklist: Vec<String>,
    /// 搜索结果里最多显示多少条书签；-1 表示全部，0 表示不搜书签
    pub limit: i32,
}

impl Default for BookmarksConfig {
    fn default() -> Self {
        Self { blacklist: Vec::new(), limit: crate::modules::bookmarks::DEFAULT_LIMIT }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipboardConfig {
    /// 是否记录剪贴板历史
    pub enabled: bool,
    /// 最多保留条数（收藏的不计入、不会被清理）
    pub max_items: u32,
    /// 最多保存天数，0 表示不限（收藏的不会被清理）
    pub max_days: u32,
    /// 自定义数据目录（如网盘目录，用于多台电脑同步）；None 为默认目录
    pub data_dir: Option<String>,
    /// 对单条记录的自定义操作
    #[serde(deserialize_with = "lenient_vec")]
    pub actions: Vec<CustomAction>,
    /// 列表中每条最多显示的行数，超出需展开查看
    pub max_lines: u32,
    /// 搜索范围。默认只在最近 500 条里找——历史是随手复制的碎片，
    /// 几天前那条还记得内容的概率本来就低，范围小一点搜出来的东西反而准
    pub search_scope: SearchScope,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: 1000,
            max_days: 0,
            data_dir: None,
            actions: default_actions(),
            max_lines: 4,
            search_scope: SearchScope { max_items: 500, max_days: 0 },
        }
    }
}

/// 自定义操作：打开网址（{text}/{file} 会被替换并做 URL 编码）或运行 Shell 命令
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomAction {
    pub id: String,
    pub name: String,
    pub kind: ActionKind,
    /// url：网址模板；shell：命令，内容通过标准输入和环境变量 WTOOLS_TEXT / WTOOLS_FILE 传入
    pub template: String,
    /// 适用的内容类型
    pub applies_to: Vec<ClipKind>,
    /// shell 输出的处理
    #[serde(default)]
    pub output: ActionOutput,
}

fn default_actions() -> Vec<CustomAction> {
    let text = vec![ClipKind::Text];
    vec![
        CustomAction {
            id: "bing-translate".into(),
            name: "必应翻译".into(),
            kind: ActionKind::Url,
            template: "https://cn.bing.com/translator?text={text}&from=auto-detect&to=zh-Hans".into(),
            applies_to: text.clone(),
            output: ActionOutput::None,
        },
        CustomAction {
            id: "baidu-search".into(),
            name: "百度搜索".into(),
            kind: ActionKind::Url,
            template: "https://www.baidu.com/s?wd={text}".into(),
            applies_to: text.clone(),
            output: ActionOutput::None,
        },
        CustomAction {
            id: "uppercase".into(),
            name: "转为大写".into(),
            kind: ActionKind::Shell,
            template: "tr '[:lower:]' '[:upper:]'".into(),
            applies_to: text,
            output: ActionOutput::Show,
        },
    ]
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut hotkeys = BTreeMap::new();
        hotkeys.insert(LAUNCHER_TOGGLE.to_string(), "Alt+Space".to_string());
        Self {
            hotkeys,
            tray_icon: true,
            suggest_seconds: 3,
            launcher_resume_seconds: 5,
            launcher_defaults: default_launcher_items(),
            clipboard: ClipboardConfig::default(),
            favorites: FavoritesConfig::default(),
            bookmarks: BookmarksConfig::default(),
            sources: SearchSources::default(),
            windows: BTreeMap::new(),
            services_host: None,
            rsa_import_path: None,
            enhance: Default::default(),
            web_search: WebSearchConfig::default(),
        }
    }
}

pub struct ConfigStore {
    path: PathBuf,
    /// 整份配置放在 `Arc` 里：读的人克隆 `Arc`（只加引用计数），
    /// 写的人在锁里换一份新的。读多写少，正是 `RwLock` + 写时复制的场景
    inner: RwLock<Arc<AppConfig>>,
}

impl ConfigStore {
    pub fn load(app: &AppHandle) -> Self {
        let dir = app
            .path()
            .app_config_dir()
            .unwrap_or_else(|_| std::env::temp_dir().join("wtools"));
        Self::at(dir.join("config.json"))
    }

    /// 从指定路径加载（测试用；正式流程走 [`ConfigStore::load`]）
    pub fn at(path: PathBuf) -> Self {
        let cfg = fs::read_to_string(&path)
            .ok()
            .and_then(|s| match serde_json::from_str::<AppConfig>(&s) {
                Ok(c) => Some(c),
                Err(e) => {
                    crate::log!("[config] 解析失败，使用默认配置: {e}");
                    None
                }
            })
            .unwrap_or_default();
        Self {
            path,
            inner: RwLock::new(Arc::new(cfg)),
        }
    }

    /// 当前配置。克隆的是 `Arc`，不是配置本身——热路径上可以放心调用
    pub fn get(&self) -> Arc<AppConfig> {
        self.inner.read().unwrap().clone()
    }

    /// 修改并落盘（先写临时文件再 rename，避免写一半崩溃导致配置损坏）
    pub fn update<F: FnOnce(&mut AppConfig)>(&self, f: F) -> Result<(), String> {
        let data = {
            let mut guard = self.inner.write().unwrap();
            // 正在被别人读的那份不动，改的是新的一份
            let cfg = Arc::make_mut(&mut *guard);
            f(cfg);
            serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?
        };
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, data).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 老版本的配置文件（枚举字段还是字符串）必须照常读出来
    #[test]
    fn reads_legacy_string_enums() {
        let json = r#"{
            "clipboard": { "layout": "single", "actions": [
                { "id": "a", "name": "A", "kind": "shell", "template": "cat",
                  "applies_to": ["text", "files"], "output": "copy" }
            ]},
            "plugins": [
                { "id": "g", "title": "搜", "kind": "url", "template": "https://x/{text}" }
            ]
        }"#;
        let c: AppConfig = serde_json::from_str(json).unwrap();
        // layout 和 plugins 这两个字段都已经没了（各自单栏、插件功能去掉了），
        // 老配置里多出来的字段不该让整份配置作废
        assert_eq!(c.clipboard.actions[0].kind, ActionKind::Shell);
        assert_eq!(c.clipboard.actions[0].applies_to, [ClipKind::Text, ClipKind::Files]);
        assert_eq!(c.clipboard.actions[0].output, ActionOutput::Copy);
    }

    /// 坏掉的一条自定义操作不该带走整份配置（快捷键、设置都在里面）
    #[test]
    fn one_broken_entry_does_not_sink_the_file() {
        let json = r#"{
            "tray_icon": false,
            "clipboard": { "actions": [
                { "id": "ok", "name": "好的", "kind": "url", "template": "https://x",
                  "applies_to": ["text"] },
                { "id": "bad", "name": "坏的", "kind": "telepathy", "template": "?",
                  "applies_to": ["text"] }
            ]}
        }"#;
        let c: AppConfig = serde_json::from_str(json).unwrap();
        assert!(!c.tray_icon, "其余配置必须保住");
        assert_eq!(c.clipboard.actions.len(), 1);
        assert_eq!(c.clipboard.actions[0].id, "ok");
    }

    #[test]
    fn update_is_visible_to_later_readers() {
        let path = std::env::temp_dir().join("wtools-config-test").join("config.json");
        let _ = fs::remove_file(&path);
        let store = ConfigStore::at(path.clone());
        let before = store.get();
        store.update(|c| c.tray_icon = false).unwrap();
        assert!(before.tray_icon, "已经拿到手的那份不会被改掉");
        assert!(!store.get().tray_icon);
        // 落盘的内容能再读回来
        assert!(!ConfigStore::at(path).get().tray_icon);
    }
}
