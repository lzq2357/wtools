//! 访达增强：复制绝对路径、新建文本文件（替代 Flicker）
//!
//! 两种用法，行为完全一致、都不弹任何对话框：
//! - **右键 → 服务**：在 Info.plist 里注册成 macOS 服务，Finder 右键菜单的「服务」子菜单里
//!   能看到「复制绝对路径」「新建文本文件」（真正的顶级右键项需要 FinderSync 扩展，
//!   那是独立的扩展 target，这里用系统服务实现）
//! - **wtools 命令**：出现在搜索框里，也可以在设置里绑全局快捷键，比翻子菜单快
//!
//! 取「选中了什么」「当前在哪个文件夹」走 AppleScript 问 Finder，
//! 首次使用系统会要一次「自动化」授权（系统弹的，不是 wtools 弹的）。

use super::{CommandDef, Item, Module};
use crate::config::AppConfig;
use crate::matcher::{FuzzyMatcher, Haystack, Query};
use crate::modules::clipboard::pasteboard::Content;
use crate::modules::clipboard::ClipboardService;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Manager};

pub struct Finder;

const ID: &str = "finder";

/// 访达的 bundle id
const FINDER_BUNDLE: &str = "com.apple.finder";

/// 复制绝对路径。
///
/// `hidden`：不进静态搜索索引——它只有在访达里才有意义，别的场合搜出来纯属噪音。
/// 改由 [`Module::context`]（还没输入那一屏）和 [`Module::search`]（输入之后）
/// 在人待在访达里时动态给出。快捷键不受影响，`bindable_commands` 不过滤 hidden
const COPY_PATH: CommandDef = CommandDef {
    key: "copy-path",
    title: "复制绝对路径",
    subtitle: "复制选中项的完整路径；没选中就复制当前文件夹",
    icon: "📎",
    keywords: &["copy path", "绝对路径", "fuzhilujing", "lujing", "path"],
    view: None,
    hidden: true,
};

/// 把访达里选中的东西收藏起来。
///
/// 和「复制绝对路径」一样 `hidden`：只有人待在访达里才有意义。
/// 收藏里存的就是路径，之后在收藏页回车直接跳回访达——
/// 常去的那几个目录不用每次从头点过去
const FAVORITE: CommandDef = CommandDef {
    key: "favorite",
    title: "收藏选中的文件",
    subtitle: "把选中的文件 / 目录存进收藏；没选中就收藏当前文件夹",
    icon: "⭐",
    keywords: &["favorite", "star", "收藏", "shoucang", "标星"],
    view: None,
    hidden: true,
};

/// 新建文本文件。没选中东西也能用（退回当前窗口、再退回桌面），所以不限定场合
const NEW_TEXT: CommandDef = CommandDef {
    key: "new-text",
    title: "新建文本文件",
    subtitle: "在访达当前文件夹里新建 .txt，不弹命名框",
    icon: "📄",
    keywords: &["new file", "新建文件", "xinjianwenben", "txt"],
    view: None,
    hidden: false,
};

/// 这次要复制哪些路径：选中了就用选中的，**什么都没选就用当前文件夹**。
///
/// 人在访达里按下这条命令，意图是明确的——要么是手上这几个文件的路径，
/// 要么就是「我现在待的这个目录」。为此报一句「没有选中任何文件」是没必要的刁难。
fn resolve_paths(
    selection: Vec<PathBuf>,
    folder: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<Vec<PathBuf>, String> {
    if selection.is_empty() {
        return folder().map(|d| vec![d]);
    }
    Ok(selection)
}

/// 按命令定义拼出一条搜索结果
fn item_of(def: &CommandDef, score: u32) -> Item {
    Item {
        id: format!("{ID}:{}", def.key),
        title: def.title.to_string(),
        subtitle: def.subtitle.to_string(),
        icon: def.icon.to_string(),
        score,
    }
}

/// 呼出 wtools 的时候，人是不是待在访达里。
///
/// 看的是**呼出那一刻**记下的前台应用（`window::front_app_at_show`），不是此刻的——
/// 面板亮起来之后再问就可能问到 wtools 自己。
///
/// 只问「在不在访达」、不问「到底选中了什么」：后者要跑一趟 AppleScript，
/// 实测两百多毫秒，而这条路一是呼出路径、二是按键路径（输入时每按一下都要重搜），
/// 都卡不起。选没选中留到执行时判断，那里会明确报错。
fn finder_is_front() -> bool {
    crate::window::front_app_at_show().as_deref() == Some(FINDER_BUNDLE)
}

/// 新建文本文件的默认名
const NEW_NAME: &str = "未命名";

/// Finder 里当前选中的文件 / 文件夹（没有选中时为空）
pub fn selection() -> Result<Vec<PathBuf>, String> {
    let script = r#"tell application "Finder"
    set out to ""
    repeat with i in (get selection)
        set out to out & POSIX path of (i as alias) & linefeed
    end repeat
    return out
end tell"#;
    Ok(crate::mac::osascript(script)?
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect())
}

/// Finder 最前面窗口所在的文件夹；没有打开窗口时用桌面
pub fn current_folder() -> Result<PathBuf, String> {
    let script = r#"tell application "Finder"
    if (count of windows) > 0 then
        return POSIX path of (target of front window as alias)
    else
        return POSIX path of (path to desktop folder)
    end if
end tell"#;
    let path = crate::mac::osascript(script)?;
    if path.is_empty() {
        return Err("没有找到访达窗口".into());
    }
    Ok(PathBuf::from(path))
}

/// 要在哪个目录里新建：选中了文件夹就用它，否则用当前窗口
fn target_dir() -> Result<PathBuf, String> {
    if let Ok(sel) = selection() {
        if let Some(dir) = sel.iter().find(|p| p.is_dir()) {
            return Ok(dir.clone());
        }
        // 选中的是文件 → 用它所在的目录
        if let Some(parent) = sel.first().and_then(|p| p.parent()) {
            return Ok(parent.to_path_buf());
        }
    }
    current_folder()
}

/// 在目录里找一个不冲突的文件名：未命名.txt、未命名 2.txt、未命名 3.txt……
pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..1000 {
        let p = dir.join(format!("{stem} {n}.{ext}"));
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{stem} {}.{ext}", std::process::id()))
}

/// 新建空文本文件（纯文件操作，不碰访达）
pub fn create_text_file(dir: &Path) -> Result<PathBuf, String> {
    if !dir.is_dir() {
        return Err(format!("不是文件夹: {}", dir.display()));
    }
    let path = unique_path(dir, NEW_NAME, "txt");
    std::fs::write(&path, "").map_err(|e| format!("新建失败: {e}"))?;
    Ok(path)
}

/// 新建并在访达里选中它（不弹命名框）
pub fn new_text_file(dir: &Path) -> Result<PathBuf, String> {
    let path = create_text_file(dir)?;
    let _ = crate::mac::reveal(&path);
    Ok(path)
}

/// 有没有东西可复制。选中为空时要给一句说得清的话——
/// 这条错误会被搜索框弹成轻提示，是用户唯一能看到的反馈
fn copy_paths_check(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("访达里没有选中任何文件或文件夹".into());
    }
    Ok(())
}

/// 把若干路径写进剪贴板（多个用换行分隔），并记进剪贴板历史
pub fn copy_paths(app: &AppHandle, paths: &[PathBuf]) -> Result<usize, String> {
    copy_paths_check(paths)?;
    let text = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n");
    let svc = app.state::<Arc<ClipboardService>>();
    svc.record_text(app, &text, "访达");
    svc.deliver(app, vec![Content::Text(text)], false)?;
    Ok(paths.len())
}

/// 把若干路径存进收藏。走的是批量导入那条路——那边已经认得出
/// 「这一行是本机真实存在的路径」，会按文件类型存，收藏页回车就跳访达
fn favorite_paths(app: &AppHandle, paths: &[PathBuf]) -> Result<(), String> {
    copy_paths_check(paths)?;
    let text = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n");
    let r = app.state::<Arc<ClipboardService>>().import_lines(&text, None, "访达");
    // 全都早就收藏过时也给个说法，否则按一下没任何反应，像是没生效
    if r.added + r.updated == 0 {
        return Err(format!("这 {} 项之前就收藏过了", paths.len()));
    }
    Ok(())
}

impl Module for Finder {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "访达"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![COPY_PATH, FAVORITE, NEW_TEXT]
    }

    /// 人在访达里时，还没输入就把这两条摆出来——
    /// 选中文件、呼出 wtools、回车，这条路上不该还要打字
    fn context(&self, _cfg: &AppConfig) -> Vec<Item> {
        if !finder_is_front() {
            return Vec::new();
        }
        vec![item_of(&COPY_PATH, 0), item_of(&FAVORITE, 0)]
    }

    /// 访达在前台时才把「复制绝对路径」放进结果里。
    ///
    /// 到底选没选中东西，要等真执行时才问得起（见 [`finder_is_front`] 的说明）；
    /// 那一步没选中会明确报「访达里没有选中任何文件」
    fn search(&self, query: &Query, m: &mut FuzzyMatcher, _cfg: &AppConfig) -> Vec<Item> {
        if !finder_is_front() {
            return Vec::new();
        }
        // 匹配串只跟静态定义有关，算一次就够（含拼音转换，不该每次按键都重算）
        static HAYS: OnceLock<[Haystack; 2]> = OnceLock::new();
        let hays = HAYS.get_or_init(|| {
            [
                Haystack::new(COPY_PATH.title, COPY_PATH.keywords),
                Haystack::new(FAVORITE.title, FAVORITE.keywords),
            ]
        });
        [&COPY_PATH, &FAVORITE]
            .iter()
            .zip(hays)
            .filter_map(|(def, hay)| m.score(query, hay).map(|s| item_of(def, s)))
            .collect()
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "copy-path" => {
                let paths = resolve_paths(selection()?, current_folder)?;
                copy_paths(app, &paths).map(|_| ())
            }
            "favorite" => {
                let paths = resolve_paths(selection()?, current_folder)?;
                favorite_paths(app, &paths)
            }
            "new-text" => new_text_file(&target_dir()?).map(|_| ()),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}



#[cfg(target_os = "macos")]
pub mod service;

/// 非 macOS 上没有系统服务这回事
#[cfg(not(target_os = "macos"))]
pub mod service {
    pub fn setup(_app: &tauri::AppHandle) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 「复制绝对路径」不进静态索引——它只有在访达里才有意义。
    /// 但必须仍然能绑快捷键（hidden 的定义就是「不出现在搜索结果里，只用于绑快捷键」）
    #[test]
    fn copy_path_is_context_only() {
        let defs = Finder.commands();
        let copy = defs.iter().find(|d| d.key == "copy-path").expect("命令还在");
        assert!(copy.hidden, "不该在任意场合都被搜出来");
        // 快捷键列表取的是 commands()，不过滤 hidden
        assert!(defs.iter().any(|d| d.key == "copy-path"));
    }

    /// 两条通道都得给：输入后搜得到（search），**还没输入时也要直接摆出来**（context）。
    /// 上一版只做了 search，于是「选中文件 → 呼出 → 回车」这条最常用的路径上它根本不出现
    #[test]
    fn copy_path_is_offered_on_both_channels() {
        let cfg = AppConfig::default();
        let m = &mut FuzzyMatcher::new();
        // 这台机器上访达在不在前台不确定，所以只断言两条通道口径一致
        let in_finder = super::finder_is_front();
        let from_context = !Finder.context(&cfg).is_empty();
        let from_search = !Finder.search(&Query::new("绝对路径"), m, &cfg).is_empty();
        assert_eq!(from_context, in_finder, "没输入时那一屏要跟着「人在不在访达里」走");
        assert_eq!(from_search, in_finder, "输入后搜不搜得到，口径要和上面一致");
    }

    /// 没选中任何东西时退回「当前文件夹」，而不是报错刁难
    #[test]
    fn nothing_selected_falls_back_to_the_current_folder() {
        let here = PathBuf::from("/tmp/here");
        let folder = || Ok(here.clone());
        assert_eq!(super::resolve_paths(vec![], folder).unwrap(), [here.clone()]);

        // 选中了就用选中的，不去问当前文件夹
        let picked = vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")];
        let boom = || Err("不该走到这里".to_string());
        assert_eq!(super::resolve_paths(picked.clone(), boom).unwrap(), picked);
    }

    /// 连访达窗口都没有时才轮到报错
    #[test]
    fn copying_nothing_is_an_error() {
        let err = super::copy_paths_check(&[]).unwrap_err();
        assert!(err.contains("没有选中"), "实际: {err}");
        let err = super::resolve_paths(vec![], || Err("没有找到访达窗口".into())).unwrap_err();
        assert_eq!(err, "没有找到访达窗口");
    }

    #[test]
    fn unique_path_avoids_collision() {
        let dir = std::env::temp_dir().join(format!("wtools-finder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = unique_path(&dir, "未命名", "txt");
        assert_eq!(a.file_name().unwrap(), "未命名.txt");
        std::fs::write(&a, "").unwrap();
        let b = unique_path(&dir, "未命名", "txt");
        assert_eq!(b.file_name().unwrap(), "未命名 2.txt");
        std::fs::write(&b, "").unwrap();
        let c = unique_path(&dir, "未命名", "txt");
        assert_eq!(c.file_name().unwrap(), "未命名 3.txt");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_text_file_creates_empty_file() {
        let dir = std::env::temp_dir().join(format!("wtools-finder-new-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = create_text_file(&dir).unwrap();
        assert!(p.exists());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "");
        // 再建一次不会覆盖
        let q = create_text_file(&dir).unwrap();
        assert_ne!(p, q);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_text_file_rejects_non_dir() {
        assert!(create_text_file(Path::new("/no/such/dir")).is_err());
    }

    #[test]
    #[ignore = "需要访达正在运行并允许自动化"]
    fn real_finder() {
        println!("当前文件夹: {:?}", current_folder());
        println!("选中: {:?}", selection());
    }
}
