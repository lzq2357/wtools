//! 收藏：剪贴板里被标星的内容，单独一个功能
//!
//! 和剪贴板历史共用同一份数据（标星就是一条记录上的一个字段），但在用的时候是两件事：
//! 历史是「刚才复制过什么」，收藏是「我特意留下来的那些」。拆成独立模块之后它能
//! 单独绑快捷键、单独出现在搜索结果和推荐里，不用先进历史再切栏。
//!
//! 界面仍是剪贴板那套列表（`ClipboardView` 的 favorite 模式），只是只看收藏、按标签筛。

use super::{CommandDef, Item, Module};
use crate::config::AppConfig;
use crate::matcher::{FuzzyMatcher, Query};
use crate::modules::clipboard::{self, VIEW_FAVORITES};
use crate::window;
use tauri::AppHandle;

pub struct Favorites;

const ID: &str = "fav";

impl Module for Favorites {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "收藏"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![CommandDef {
            key: "open",
            title: "收藏",
            subtitle: "只看收藏的内容，可按标签筛选",
            icon: "⭐",
            keywords: &["favorite", "star", "收藏", "shoucang", "标星", "标签", "biaoqian"],
            view: Some(VIEW_FAVORITES),
            hidden: false,
        }]
    }

    /// 开了「收藏」这个来源，收藏的内容才进主搜索框。
    /// 文件类的回车直接跳访达——常去的目录搜一下就到
    fn search(&self, query: &Query, _m: &mut FuzzyMatcher, cfg: &AppConfig) -> Vec<Item> {
        if !cfg.sources.favorites || query.text().chars().count() < 2 {
            return Vec::new();
        }
        let Some(svc) = clipboard::service() else { return Vec::new() };
        let hits = svc
            .search_clips(
                query.text(),
                clipboard::favorites_filter(),
                None,
                clipboard::SEARCH_HITS,
                false,
                cfg.favorites.search_scope,
            )
            .unwrap_or_default();
        hits.iter().enumerate().map(|(i, c)| clipboard::search_item(ID, c, i, true)).collect()
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        if let Some(id) = clipboard::parse_use(key) {
            return clipboard::use_clip(app, id);
        }
        match key {
            "open" => {
                window::show_launcher(app, VIEW_FAVORITES);
                Ok(())
            }
            _ => Err(format!("未知命令 {key}")),
        }
    }
}
