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

/// 插件在没有触发词时，输入取自哪里
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginInput {
    #[default]
    None,
    Clipboard,
}

/// 剪贴板记录的内容类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipKind {
    Text,
    Image,
    Files,
}

/// 剪贴板视图的默认布局
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Single,
    #[default]
    Dual,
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
            Err(e) => eprintln!("[config] 跳过一条无法解析的配置: {e}"),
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
    /// 进入功能视图（剪贴板等）后，切换到别的应用不自动收起搜索框。
    /// 纯搜索框仍然一失焦就收起——那是启动器该有的样子
    pub keep_open_in_view: bool,
    /// 呼出搜索框、还没输入时推荐哪些功能，按这里的顺序排。
    /// 元素是命令 ID（`模块ID:命令key`），认不出来的会被忽略
    pub launcher_defaults: Vec<String>,
    pub clipboard: ClipboardConfig,
    pub bookmarks: BookmarksConfig,
    /// 用户自定义插件（声明式：一条配置就是一个命令）
    #[serde(deserialize_with = "lenient_vec")]
    pub plugins: Vec<PluginDef>,
    /// 工具窗口上次的大小和位置，关掉再开还是原样
    pub windows: BTreeMap<String, WindowBox>,
    /// 服务控制台的 host.py 路径；None 表示按惯例自动找
    pub services_host: Option<String>,
    /// 上次导入 RSA 私钥的配置文件路径（只记路径，私钥在钥匙串里）
    pub rsa_import_path: Option<String>,
    pub enhance: crate::enhance::EnhanceConfig,
}

/// 工具窗口记住的几何信息（逻辑像素）。位置可能因为外接屏拔掉而失效，
/// 用的时候要和当前屏幕核对一遍，见 `window::restore_box`
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WindowBox {
    pub width: f64,
    pub height: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

/// 一个自定义插件。匹配走主程序的索引，执行时才开网址 / 跑脚本
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginDef {
    /// 唯一标识，命令 ID 为 `plugin:<id>`
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default = "default_plugin_icon")]
    pub icon: String,
    /// 额外的搜索关键词
    #[serde(default)]
    pub keywords: Vec<String>,
    /// 触发词：输入 `<prefix> 内容` 时把「内容」作为输入；为空则只能按标题搜索
    #[serde(default)]
    pub prefix: Option<String>,
    /// 没有触发词时输入取自哪里
    #[serde(default)]
    pub input: PluginInput,
    pub kind: ActionKind,
    /// url：网址模板，{text} / {file} 会被替换并做 URL 编码；
    /// shell：命令，内容通过标准输入和环境变量 WTOOLS_TEXT / WTOOLS_FILE 传入
    pub template: String,
    /// shell 输出怎么处理（插件没有弹窗，`show` 等同于 `copy`）
    #[serde(default = "default_plugin_output")]
    pub output: ActionOutput,
}

/// 开箱即用的推荐功能：覆盖最常用的几件事，用户可以在设置里改
fn default_launcher_items() -> Vec<String> {
    ["clipboard:open", "screenshot:capture", "json:format", "codec:base64", "qr:make-clipboard"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn default_plugin_icon() -> String {
    "🔌".into()
}

fn default_plugin_output() -> ActionOutput {
    ActionOutput::None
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
    /// 默认布局：双栏为剪贴板 + 收藏
    pub layout: Layout,
    /// 列表中每条最多显示的行数，超出需展开查看
    pub max_lines: u32,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: 1000,
            max_days: 0,
            data_dir: None,
            actions: default_actions(),
            layout: Layout::Dual,
            max_lines: 4,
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
            keep_open_in_view: false,
            launcher_defaults: default_launcher_items(),
            clipboard: ClipboardConfig::default(),
            bookmarks: BookmarksConfig::default(),
            plugins: Vec::new(),
            windows: BTreeMap::new(),
            services_host: None,
            rsa_import_path: None,
            enhance: Default::default(),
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
                    eprintln!("[config] 解析失败，使用默认配置: {e}");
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
                { "id": "g", "title": "搜", "kind": "url", "template": "https://x/{text}",
                  "input": "clipboard", "output": "paste" }
            ]
        }"#;
        let c: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(c.clipboard.layout, Layout::Single);
        assert_eq!(c.clipboard.actions[0].kind, ActionKind::Shell);
        assert_eq!(c.clipboard.actions[0].applies_to, [ClipKind::Text, ClipKind::Files]);
        assert_eq!(c.clipboard.actions[0].output, ActionOutput::Copy);
        assert_eq!(c.plugins[0].input, PluginInput::Clipboard);
        assert_eq!(c.plugins[0].output, ActionOutput::Paste);
    }

    /// 坏掉的一条插件不该带走整份配置（快捷键、设置都在里面）
    #[test]
    fn one_broken_entry_does_not_sink_the_file() {
        let json = r#"{
            "tray_icon": false,
            "plugins": [
                { "id": "ok", "title": "好的", "kind": "url", "template": "https://x" },
                { "id": "bad", "title": "坏的", "kind": "telepathy", "template": "?" }
            ]
        }"#;
        let c: AppConfig = serde_json::from_str(json).unwrap();
        assert!(!c.tray_icon, "其余配置必须保住");
        assert_eq!(c.plugins.len(), 1);
        assert_eq!(c.plugins[0].id, "ok");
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
