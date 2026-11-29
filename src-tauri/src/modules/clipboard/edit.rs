//! 手写新建、编辑收藏：名字、模板开关、文本正文。

use super::store::{Kind, NewClip};
use super::{hash_of, ClipboardService};

/// 两段文本算不算「没改」。只差在换行写法（`\r\n` 还是 `\n`）的算没改：
/// 编辑框会把换行统一成 `\n`，原文是 `\r\n` 的打开再原样保存，不该被当成改了正文
fn same_text(a: &str, b: &str) -> bool {
    a == b || a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
}

impl ClipboardService {
    /// 手写一条新收藏（`id` 为空），或者改已有的一条：名字、模板开关，文本类的还能改正文。
    /// 返回这条记录的 id
    pub fn save_snippet(
        &self,
        id: Option<i64>,
        name: &str,
        text: Option<&str>,
        template: bool,
    ) -> Result<i64, String> {
        let mut store = self.store.lock().unwrap();
        let err = |e: rusqlite::Error| e.to_string();
        let id = match id {
            None => {
                let body = text.filter(|t| !t.trim().is_empty()).ok_or("内容不能为空")?;
                // 库里已经有一模一样的内容时，upsert 会落到那一条上，等于给它补上名字
                store
                    .upsert(&NewClip {
                        kind: Kind::Text,
                        content: body,
                        hash: &hash_of("t", body.as_bytes()),
                        meta: &body.chars().count().to_string(),
                        source_app: Some("手写"),
                        source_bundle: None,
                    })
                    .map_err(err)?
            }
            Some(id) => {
                let clip = store.get(id).map_err(err)?.ok_or("记录不存在")?;
                if let Some(body) = text.filter(|t| clip.kind == Kind::Text && !same_text(t, &clip.content)) {
                    if body.trim().is_empty() {
                        return Err("内容不能为空".into());
                    }
                    let hash = hash_of("t", body.as_bytes());
                    if let Some(other) = store.id_of_hash(&hash).map_err(err)?.filter(|o| *o != id) {
                        // 新内容和库里另一条撞了。最常见的来路：先把要换上的内容复制了一份
                        // （于是历史里多了一条），再粘进编辑框——那条历史只是个副本，
                        // 让位给这条收藏就行。另一条也是收藏时才真的冲突
                        match store.get(other).map_err(err)? {
                            Some(dup) if dup.favorite => {
                                let what = if dup.name.is_empty() { "另一条收藏".to_string() } else { format!("收藏「{}」", dup.name) };
                                return Err(format!("{what}的内容和这个一模一样，没法存成两条"));
                            }
                            _ => store.delete(other).map_err(err)?,
                        }
                    }
                    store.set_text(id, body, &hash).map_err(err)?;
                }
                id
            }
        };
        store.set_name(id, name, template).map_err(err)?;
        Ok(id)
    }
}

#[cfg(test)]
#[cfg(test)]
mod snippet_tests {
    use super::super::*;
    use super::*;

    fn svc(name: &str) -> Arc<ClipboardService> {
        let dir = std::env::temp_dir().join(format!("wtools-snippet-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        ClipboardService::open(dir, None).unwrap()
    }

    /// 手写的一条：直接就是收藏，带着名字
    #[test]
    fn a_handwritten_entry_is_a_named_favorite() {
        let s = svc("new");
        let id = s.save_snippet(None, "问候", Some("你好"), false).unwrap();
        let c = s.get(id).unwrap();
        assert!(c.favorite);
        assert_eq!((c.name.as_str(), c.content.as_str(), c.template), ("问候", "你好", false));
        assert!(s.save_snippet(None, "空的", Some("  \n"), false).is_err());
        assert!(s.save_snippet(None, "没内容", None, false).is_err());
    }

    /// 手写的内容库里已经有了：落到那一条上，不多出一条
    #[test]
    fn writing_existing_content_names_the_existing_entry() {
        let s = svc("dup");
        let a = s.save_snippet(None, "", Some("同一段"), false).unwrap();
        let b = s.save_snippet(None, "后起的名字", Some("同一段"), true).unwrap();
        assert_eq!(a, b);
        assert_eq!(s.get(a).unwrap().name, "后起的名字");
    }

    /// 改正文不换 id；改成和别的记录一样要拦住，并且原样不动
    #[test]
    fn editing_keeps_the_entry_and_refuses_collisions() {
        let s = svc("edit");
        let a = s.save_snippet(None, "甲", Some("一"), false).unwrap();
        let b = s.save_snippet(None, "乙", Some("二"), false).unwrap();
        assert_eq!(s.save_snippet(Some(a), "甲改", Some("一点五"), true).unwrap(), a);
        let c = s.get(a).unwrap();
        assert_eq!((c.name.as_str(), c.content.as_str(), c.template), ("甲改", "一点五", true));
        assert!(s.save_snippet(Some(b), "乙", Some("一点五"), false).is_err());
        assert_eq!(s.get(b).unwrap().content, "二");
        // 原样存回去（哪怕换行被编辑框统一过）不算改正文
        let c = s.save_snippet(None, "丙", Some("第一行\r\n第二行"), false).unwrap();
        s.save_snippet(Some(c), "丙改", Some("第一行\n第二行"), false).unwrap();
        assert_eq!(s.get(c).unwrap().content, "第一行\r\n第二行");
        // 不传正文就是只改名字
        s.save_snippet(Some(b), "乙改", None, false).unwrap();
        let c = s.get(b).unwrap();
        assert_eq!((c.name.as_str(), c.content.as_str()), ("乙改", "二"));
    }

    /// 改成的内容正好是历史里刚复制的那一条：历史那条让位，收藏照常保存
    #[test]
    fn a_history_copy_gives_way_to_the_favorite() {
        let s = svc("absorb");
        let fav = s.save_snippet(None, "地址", Some("旧地址"), false).unwrap();
        s.save(&Content::Text("新地址".into()), Some("备忘录"), None, 1000, 0).unwrap();
        let copy = s.store.lock().unwrap().id_of_hash(&hash_of("t", "新地址".as_bytes())).unwrap().unwrap();
        assert_ne!(copy, fav);
        s.save_snippet(Some(fav), "地址", Some("新地址"), false).unwrap();
        assert_eq!(s.get(fav).unwrap().content, "新地址");
        assert!(s.get(copy).is_err(), "历史里那条副本应该已经并掉了");
    }

    /// 只有开了模板的才展开；没开的哪怕写着占位符也原样出去
    #[test]
    fn only_templates_are_expanded() {
        let s = svc("render");
        let plain = s.save_snippet(None, "", Some("原样 {date}"), false).unwrap();
        let tpl = s.save_snippet(None, "", Some("[{date}]{cursor}尾"), true).unwrap();
        let text = |id| match s.render(&s.get(id).unwrap()).unwrap() {
            (Content::Text(t), back) => (t, back),
            _ => panic!("应该是文本"),
        };
        assert_eq!(text(plain), ("原样 {date}".to_string(), 0));
        let (out, back) = text(tpl);
        assert_eq!(back, 1);
        assert!(out.starts_with("[20") && out.ends_with("]尾"), "{out}");
    }

    /// 拿真实数据库的副本试：每条文本收藏原样保存一遍都不该报错
    /// `WTOOLS_CLIP_DIR=<目录> cargo test resave_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn resave_real() {
        let dir = std::env::var("WTOOLS_CLIP_DIR").unwrap();
        let s = ClipboardService::open(dir.into(), None).unwrap();
        let all = s.store.lock().unwrap().list("", Filter::Favorite, None, 5000, false, SearchScope::ALL).unwrap();
        let mut bad = 0;
        for c in all.iter().filter(|c| c.kind == Kind::Text) {
            if let Err(e) = s.save_snippet(Some(c.id), &c.name, Some(&c.content), c.template) {
                bad += 1;
                println!("原样保存失败 id={} len={}: {e}", c.id, c.content.len());
            }
            // 模拟 textarea：\r\n 归一成 \n
            let norm = c.content.replace("\r\n", "\n").replace('\r', "\n");
            if norm != c.content {
                println!("id={} 含回车，归一后保存：{:?}", c.id, s.save_snippet(Some(c.id), &c.name, Some(&norm), c.template));
            }
        }
        println!("共 {} 条文本收藏，{bad} 条原样保存失败", all.len());
    }

    /// 主搜索框里：起了名字的拿名字当标题，内容进副标题
    #[test]
    fn named_entries_show_their_name_in_search() {
        let s = svc("item");
        let id = s.save_snippet(None, "生产机", Some("ssh deploy@10.0.0.8"), false).unwrap();
        let item = search_item("fav", &s.get(id).unwrap(), 0, true);
        assert_eq!(item.title, "生产机");
        assert!(item.subtitle.contains("ssh deploy@10.0.0.8"), "{}", item.subtitle);
    }
}
