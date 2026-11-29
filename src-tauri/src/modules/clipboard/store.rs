//! 剪贴板历史存储：SQLite（系统自带 libsqlite3，不增加包体）
//! 图片原图与缩略图以 PNG 文件存放在同目录的 images/ 下，库里只存文件名。
//!
//! 数据目录可以放到网盘做多机同步：这时改用 DELETE 日志模式（不产生 -wal/-shm 文件），
//! 并在每次读取前检查数据库文件是否被同步工具整体替换（inode 变化），是则重新打开。

use crate::config::SearchScope;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Image,
    Files,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Image => "image",
            Kind::Files => "files",
        }
    }
    fn parse(s: &str) -> Kind {
        match s {
            "image" => Kind::Image,
            "files" => Kind::Files,
            _ => Kind::Text,
        }
    }
}

/// 列表筛选
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Kind(Kind),
    Favorite,
}

impl Filter {
    pub fn parse(s: &str) -> Filter {
        match s {
            "text" => Filter::Kind(Kind::Text),
            "image" => Filter::Kind(Kind::Image),
            "files" => Filter::Kind(Kind::Files),
            "favorite" => Filter::Favorite,
            _ => Filter::All,
        }
    }
}

/// 一条记录。`content`：文本原文 / 图片文件名（hash）/ 文件路径以换行分隔
#[derive(Debug, Clone)]
pub struct Clip {
    pub id: i64,
    pub kind: Kind,
    pub content: String,
    /// 图片为 "宽×高"，文本为字符数，文件为个数
    pub meta: String,
    pub source_app: Option<String>,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub used_at: i64,
    pub has_ocr: bool,
    /// 自己起的名字。有名字的收藏能按名字搜到，不用记内容里写了什么
    pub name: String,
    /// 粘贴前要不要展开占位符（见 `snippet`）。只有手动打开的才展开
    pub template: bool,
}

pub struct NewClip<'a> {
    pub kind: Kind,
    pub content: &'a str,
    pub hash: &'a str,
    pub meta: &'a str,
    pub source_app: Option<&'a str>,
    pub source_bundle: Option<&'a str>,
}

const COLUMNS: &str =
    "id, kind, content, meta, source_app, pinned, tags, used_at, ocr IS NOT NULL, name, template";

pub struct Store {
    conn: Connection,
    pub dir: PathBuf,
    pub images_dir: PathBuf,
    synced: bool,
    inode: u64,
}

impl Store {
    /// `synced`：数据目录位于网盘等同步目录
    pub fn open(dir: &Path, synced: bool) -> rusqlite::Result<Self> {
        let images_dir = dir.join("images");
        let _ = std::fs::create_dir_all(&images_dir);
        let db = dir.join("clipboard.db");
        let conn = Connection::open(&db)?;
        // busy_timeout 用 PRAGMA 设置：rusqlite 0.43 的 busy_timeout() 内部调用
        // sqlite3_set_clientdata（SQLite 3.47+ 新 API），系统自带 libsqlite3 没有该符号
        conn.execute_batch(if synced {
            "PRAGMA busy_timeout = 3000; PRAGMA journal_mode = DELETE;"
        } else {
            "PRAGMA busy_timeout = 3000; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;"
        })?;
        migrate(&conn)?;
        Ok(Self {
            inode: std::fs::metadata(&db).map_or(0, |m| m.ino()),
            conn,
            dir: dir.to_path_buf(),
            images_dir,
            synced,
        })
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join("clipboard.db")
    }

    /// 同步工具替换了数据库文件时重新打开，读到其他电脑的新记录
    fn ensure_fresh(&mut self) {
        let ino = std::fs::metadata(self.db_path()).map_or(0, |m| m.ino());
        if ino != 0 && ino != self.inode {
            if let Ok(fresh) = Store::open(&self.dir, self.synced) {
                *self = fresh;
            }
        }
    }

    /// 新增；内容相同（hash 相同）则只把它移到最前
    pub fn upsert(&mut self, c: &NewClip) -> rusqlite::Result<i64> {
        self.ensure_fresh();
        let t = now();
        self.conn.query_row(
            "INSERT INTO clips (kind, content, hash, meta, source_app, source_bundle, created_at, used_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(hash) DO UPDATE SET
               used_at = excluded.used_at,
               source_app = COALESCE(excluded.source_app, source_app),
               source_bundle = COALESCE(excluded.source_bundle, source_bundle)
             RETURNING id",
            params![
                c.kind.as_str(),
                c.content,
                c.hash,
                c.meta,
                c.source_app,
                c.source_bundle,
                t
            ],
            |r| r.get(0),
        )
    }

    /// 查询列表。`query` 匹配名字、文本内容、图片的 OCR 文字、文件路径、来源应用**和标签**
    /// （标签也是你给它起的名字，搜「数据库」就该找到打了这个标签的那些）。
    /// `hide_favorites` 让历史页把收藏过的排除掉（设置里可开，默认不开）。
    ///
    /// `scope` 限定**在多少条里找**，和 `limit`（返回几条）是两回事：
    /// 先按时间取出最近那一窗，再在窗内匹配。写成子查询就是为了这个顺序——
    /// 要是把条数限制放在匹配之后，那还是全表扫一遍，只是少返回几条而已
    pub fn list(
        &mut self,
        query: &str,
        filter: Filter,
        tag: Option<&str>,
        limit: u32,
        hide_favorites: bool,
        scope: SearchScope,
    ) -> rusqlite::Result<Vec<Clip>> {
        self.ensure_fresh();
        let q = escape_like(query.trim());
        let (kind, fav) = match filter {
            Filter::All => ("", 0),
            Filter::Kind(k) => (k.as_str(), 0),
            Filter::Favorite => ("", 1),
        };
        // 看收藏的时候这个开关不作数，否则就什么都看不到了
        let hide = (hide_favorites && fav == 0) as i32;
        let tag = tag.map(str::trim).unwrap_or("");
        // 子查询里要留着 ocr / ocr_text 这两列：外层的 COLUMNS 要用 ocr 算出
        // 「有没有 OCR」，匹配又要用 ocr_text
        let sql = format!(
            "SELECT {COLUMNS} FROM (
               SELECT id, kind, content, meta, source_app, pinned, tags, used_at, ocr, ocr_text,
                      name, template
                 FROM clips
                WHERE (?2 = '' OR kind = ?2)
                  AND (?3 = 0 OR pinned = 1)
                  AND (?4 = '' OR (',' || tags || ',') LIKE '%,' || ?4 || ',%')
                  AND (?6 = 0 OR pinned = 0)
                  AND (?7 = 0 OR used_at >= ?7)
                ORDER BY used_at DESC, id DESC
                LIMIT ?8
             )
             WHERE (?1 = '' OR (kind != 'image' AND content LIKE '%' || ?1 || '%' ESCAPE '\\')
                    OR ocr_text LIKE '%' || ?1 || '%' ESCAPE '\\'
                    OR source_app LIKE '%' || ?1 || '%' ESCAPE '\\'
                    OR tags LIKE '%' || ?1 || '%' ESCAPE '\\'
                    OR name LIKE '%' || ?1 || '%' ESCAPE '\\')
             ORDER BY used_at DESC, id DESC
             LIMIT ?5"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(
            params![q, kind, fav, tag, limit, hide, scope.since(now()), scope.scan_limit()],
            row_to_clip,
        )?;
        rows.collect()
    }

    /// 这段内容在不在库里（按内容哈希查）。导入时用来分清「新增」还是「已有」
    pub fn id_of_hash(&mut self, hash: &str) -> rusqlite::Result<Option<i64>> {
        self.ensure_fresh();
        self.conn
            .query_row("SELECT id FROM clips WHERE hash = ?1", params![hash], |r| r.get(0))
            .optional()
    }

    pub fn get(&mut self, id: i64) -> rusqlite::Result<Option<Clip>> {
        self.ensure_fresh();
        self.conn
            .query_row(&format!("SELECT {COLUMNS} FROM clips WHERE id = ?1"), [id], row_to_clip)
            .optional()
    }

    /// 收藏中出现过的全部标签
    pub fn tags(&mut self) -> rusqlite::Result<Vec<String>> {
        self.ensure_fresh();
        let mut stmt = self
            .conn
            .prepare("SELECT tags FROM clips WHERE pinned = 1 AND tags != ''")?;
        let mut all: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .filter_map(Result::ok)
            .flat_map(|t| split_tags(&t))
            .collect();
        all.sort();
        all.dedup();
        Ok(all)
    }

    /// 每个标签各有多少条收藏（设置页的标签管理用）
    pub fn tag_counts(&mut self) -> rusqlite::Result<Vec<(String, usize)>> {
        self.ensure_fresh();
        let mut stmt = self
            .conn
            .prepare("SELECT tags FROM clips WHERE pinned = 1 AND tags != ''")?;
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        for row in stmt.query_map([], |r| r.get::<_, String>(0))?.flatten() {
            for t in split_tags(&row) {
                *counts.entry(t).or_default() += 1;
            }
        }
        Ok(counts.into_iter().collect())
    }

    /// 改名 / 删除一个标签：扫一遍带这个标签的收藏，逐条重写它的标签串。
    ///
    /// `to` 为 None 表示删掉这个标签（记录本身留着，只是不再带它）。
    /// 改名撞上已有标签时合并成一个，不会出现 `a,a` 这种重复。
    /// 返回改动了多少条
    pub fn rename_tag(&mut self, from: &str, to: Option<&str>) -> rusqlite::Result<usize> {
        self.ensure_fresh();
        let from = from.trim();
        if from.is_empty() {
            return Ok(0);
        }
        let to = to.map(str::trim).filter(|t| !t.is_empty());
        let mut stmt = self
            .conn
            .prepare("SELECT id, tags FROM clips WHERE pinned = 1 AND tags != ''")?;
        let rows: Vec<(i64, String)> = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .flatten()
            .collect();
        drop(stmt);

        let mut changed = 0;
        for (id, raw) in rows {
            let old = split_tags(&raw);
            if !old.iter().any(|t| t == from) {
                continue;
            }
            let mut next: Vec<String> = Vec::with_capacity(old.len());
            for t in old {
                let t = if t == from {
                    match to {
                        Some(new) => new.to_string(),
                        None => continue,
                    }
                } else {
                    t
                };
                // 改名撞上本来就有的那个标签：合并，不重复
                if !next.contains(&t) {
                    next.push(t);
                }
            }
            self.conn.execute(
                "UPDATE clips SET tags = ?1 WHERE id = ?2",
                params![next.join(","), id],
            )?;
            changed += 1;
        }
        Ok(changed)
    }

    pub fn touch(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("UPDATE clips SET used_at = ?1 WHERE id = ?2", params![now(), id])
            .map(|_| ())
    }

    pub fn set_favorite(&self, id: i64, favorite: bool) -> rusqlite::Result<()> {
        self.conn
            .execute("UPDATE clips SET pinned = ?1 WHERE id = ?2", params![favorite, id])
            .map(|_| ())
    }

    /// 设置标签（会自动收藏，因为标签只用于收藏内容）
    pub fn set_tags(&self, id: i64, tags: &[String]) -> rusqlite::Result<()> {
        let mut clean: Vec<String> = tags
            .iter()
            .map(|t| t.replace(',', " ").trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        clean.dedup();
        self.conn
            .execute(
                "UPDATE clips SET tags = ?1, pinned = CASE WHEN ?1 != '' THEN 1 ELSE pinned END WHERE id = ?2",
                params![clean.join(","), id],
            )
            .map(|_| ())
    }

    /// 起名字、开关模板。和打标签一样会顺手收藏——名字只对留下来的东西有意义
    pub fn set_name(&self, id: i64, name: &str, template: bool) -> rusqlite::Result<()> {
        self.conn
            .execute(
                "UPDATE clips SET name = ?1, template = ?2, pinned = 1 WHERE id = ?3",
                params![name.trim(), template, id],
            )
            .map(|_| ())
    }

    /// 改一条文本记录的正文。内容变了哈希也跟着变；
    /// 撞上另一条已有记录时由调用方先查出来拦住，这里撞了就是唯一约束报错
    pub fn set_text(&self, id: i64, content: &str, hash: &str) -> rusqlite::Result<()> {
        self.conn
            .execute(
                "UPDATE clips SET content = ?1, hash = ?2, meta = ?3 WHERE id = ?4 AND kind = 'text'",
                params![content, hash, content.chars().count().to_string(), id],
            )
            .map(|_| ())
    }

    pub fn ocr(&self, id: i64) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row("SELECT ocr FROM clips WHERE id = ?1", [id], |r| r.get(0))
            .optional()
            .map(Option::flatten)
    }

    pub fn set_ocr(&self, id: i64, json: &str, text: &str) -> rusqlite::Result<()> {
        self.conn
            .execute(
                "UPDATE clips SET ocr = ?1, ocr_text = ?2 WHERE id = ?3",
                params![json, text, id],
            )
            .map(|_| ())
    }

    pub fn delete(&mut self, id: i64) -> rusqlite::Result<()> {
        if let Some(c) = self.get(id)? {
            self.remove_files(&[c]);
        }
        self.conn.execute("DELETE FROM clips WHERE id = ?1", [id]).map(|_| ())
    }

    /// 清理：超出条数上限、或超过保存天数的非收藏记录
    pub fn prune(&self, max_items: u32, max_days: u32) -> rusqlite::Result<()> {
        let mut old = self.collect(
            &format!(
                "SELECT {COLUMNS} FROM clips WHERE pinned = 0
                 ORDER BY used_at DESC, id DESC LIMIT -1 OFFSET ?1"
            ),
            max_items as i64,
        )?;
        if max_days > 0 {
            let before = now() - max_days as i64 * 86_400;
            old.extend(self.collect(
                &format!("SELECT {COLUMNS} FROM clips WHERE pinned = 0 AND used_at < ?1"),
                before,
            )?);
        }
        self.delete_all(old)
    }

    /// 清空全部非收藏记录
    pub fn clear(&self) -> rusqlite::Result<()> {
        let all = self.collect(
            &format!("SELECT {COLUMNS} FROM clips WHERE pinned = 0 AND ?1 = ?1"),
            0,
        )?;
        self.delete_all(all)
    }

    /// 完整复制到另一个目录（迁移数据目录时使用）
    pub fn copy_to(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir.join("images")).map_err(|e| e.to_string())?;
        let target = dir.join("clipboard.db");
        self.conn
            .execute("VACUUM INTO ?1", [target.to_string_lossy()])
            .map_err(|e| format!("复制数据库失败: {e}"))?;
        if let Ok(rd) = std::fs::read_dir(&self.images_dir) {
            for e in rd.flatten() {
                let _ = std::fs::copy(e.path(), dir.join("images").join(e.file_name()));
            }
        }
        Ok(())
    }

    fn collect(&self, sql: &str, arg: i64) -> rusqlite::Result<Vec<Clip>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([arg], row_to_clip)?;
        rows.collect()
    }

    fn delete_all(&self, mut clips: Vec<Clip>) -> rusqlite::Result<()> {
        if clips.is_empty() {
            return Ok(());
        }
        clips.sort_by_key(|c| c.id);
        clips.dedup_by_key(|c| c.id);
        let tx = self.conn.unchecked_transaction()?;
        for c in &clips {
            tx.execute("DELETE FROM clips WHERE id = ?1", [c.id])?;
        }
        tx.commit()?;
        self.remove_files(&clips);
        Ok(())
    }

    fn remove_files(&self, clips: &[Clip]) {
        for c in clips.iter().filter(|c| c.kind == Kind::Image) {
            let _ = std::fs::remove_file(self.images_dir.join(format!("{}.png", c.content)));
            let _ = std::fs::remove_file(self.images_dir.join(format!("{}_t.png", c.content)));
        }
    }
}

/// 数据库结构版本迁移（PRAGMA user_version）
fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS clips (
           id            INTEGER PRIMARY KEY,
           kind          TEXT    NOT NULL,
           content       TEXT    NOT NULL,
           hash          TEXT    NOT NULL UNIQUE,
           meta          TEXT    NOT NULL DEFAULT '',
           source_app    TEXT,
           source_bundle TEXT,
           pinned        INTEGER NOT NULL DEFAULT 0,
           created_at    INTEGER NOT NULL,
           used_at       INTEGER NOT NULL
         );",
    )?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 1 {
        // v1：收藏标签、OCR 结果缓存（ocr_text 参与搜索）；排序不再置顶收藏
        conn.execute_batch(
            "ALTER TABLE clips ADD COLUMN tags TEXT NOT NULL DEFAULT '';
             ALTER TABLE clips ADD COLUMN ocr TEXT;
             ALTER TABLE clips ADD COLUMN ocr_text TEXT;
             DROP INDEX IF EXISTS idx_clips_order;
             CREATE INDEX IF NOT EXISTS idx_clips_used ON clips (used_at DESC);
             CREATE INDEX IF NOT EXISTS idx_clips_fav ON clips (pinned, used_at DESC);
             PRAGMA user_version = 1;",
        )?;
    }
    if version < 2 {
        // v2：收藏可以起名字、可以当模板用。只加列，旧版本的 wtools 打开这份库照常能用
        conn.execute_batch(
            "ALTER TABLE clips ADD COLUMN name TEXT NOT NULL DEFAULT '';
             ALTER TABLE clips ADD COLUMN template INTEGER NOT NULL DEFAULT 0;
             PRAGMA user_version = 2;",
        )?;
    }
    Ok(())
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

fn split_tags(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn row_to_clip(r: &rusqlite::Row) -> rusqlite::Result<Clip> {
    Ok(Clip {
        id: r.get(0)?,
        kind: Kind::parse(&r.get::<_, String>(1)?),
        content: r.get(2)?,
        meta: r.get(3)?,
        source_app: r.get(4)?,
        favorite: r.get(5)?,
        tags: split_tags(&r.get::<_, String>(6)?),
        used_at: r.get(7)?,
        has_ocr: r.get(8)?,
        name: r.get(9)?,
        template: r.get(10)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("wtools-clip-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Store::open(&dir, false).unwrap()
    }

    fn text<'a>(s: &'a str, hash: &'a str) -> NewClip<'a> {
        NewClip {
            kind: Kind::Text,
            content: s,
            hash,
            meta: "",
            source_app: Some("Test"),
            source_bundle: None,
        }
    }

    /// 标签改名 / 删除：逐条重写标签串，撞名合并、删掉只摘标签不删记录
    #[test]
    fn renaming_a_tag_rewrites_every_entry() {
        let mut s = tmp_store("tag");
        let a = s.upsert(&text("一", "t1")).unwrap();
        let b = s.upsert(&text("二", "t2")).unwrap();
        let c = s.upsert(&text("三", "t3")).unwrap();
        s.set_tags(a, &["接口".into(), "常用".into()]).unwrap();
        s.set_tags(b, &["接口".into()]).unwrap();
        s.set_tags(c, &["别的".into()]).unwrap();
        assert_eq!(s.tag_counts().unwrap(), [("别的".into(), 1), ("常用".into(), 1), ("接口".into(), 2)]);

        // 改名：两条都跟着变，没带这个标签的不动
        assert_eq!(s.rename_tag("接口", Some("API")).unwrap(), 2);
        assert_eq!(s.tag_counts().unwrap(), [("API".into(), 2), ("别的".into(), 1), ("常用".into(), 1)]);

        // 改成已经有的名字：合并，不出现重复
        assert_eq!(s.rename_tag("API", Some("常用")).unwrap(), 2);
        assert_eq!(s.get(a).unwrap().unwrap().tags, vec!["常用".to_string()]);
        assert_eq!(s.tag_counts().unwrap(), [("别的".into(), 1), ("常用".into(), 2)]);

        // 删除标签：记录还在，只是不带它了，收藏状态也不变
        assert_eq!(s.rename_tag("常用", None).unwrap(), 2);
        assert_eq!(s.tag_counts().unwrap(), [("别的".into(), 1)]);
        assert_eq!(s.list("", Filter::Favorite, None, 10, false, SearchScope::ALL).unwrap().len(), 3);
    }

    /// 搜索范围限的是**在多少条里找**，不是返回几条。
    ///
    /// 这两件事很容易写混：把条数限制放在匹配之后，等于还是全表扫一遍、
    /// 只少返回几条，一点都没省
    #[test]
    fn scope_bounds_what_gets_scanned_not_what_comes_back() {
        let mut s = tmp_store("scope-items");
        // 从旧到新灌 5 条，想找的那条「目标」排在倒数第 4 新
        for (i, c) in ["目标", "b", "c", "d", "e"].iter().enumerate() {
            let id = s.upsert(&text(c, &format!("s{i}"))).unwrap();
            s.conn
                .execute("UPDATE clips SET used_at = ?1 WHERE id = ?2", params![now() - (5 - i as i64), id])
                .unwrap();
        }
        let scope = |n| SearchScope { max_items: n, max_days: 0 };

        // 窗口够大：找得到
        assert_eq!(s.list("目标", Filter::All, None, 10, false, scope(5)).unwrap().len(), 1);
        assert_eq!(s.list("目标", Filter::All, None, 10, false, SearchScope::ALL).unwrap().len(), 1);
        // 窗口只盖住最近 4 条：那条落在窗口外，就该找不到
        assert!(s.list("目标", Filter::All, None, 10, false, scope(4)).unwrap().is_empty());
        // 不是「返回几条」的限制：空查询下窗口 2 就只出 2 条，哪怕要 10 条
        assert_eq!(s.list("", Filter::All, None, 10, false, scope(2)).unwrap().len(), 2);
    }

    /// 时间窗：太久以前的不参与匹配
    #[test]
    fn scope_can_bound_by_age() {
        let mut s = tmp_store("scope-days");
        let old = s.upsert(&text("去年的密码", "o1")).unwrap();
        s.upsert(&text("今天的笔记", "n1")).unwrap();
        s.conn
            .execute("UPDATE clips SET used_at = ?1 WHERE id = ?2", params![now() - 40 * 86_400, old])
            .unwrap();
        let week = SearchScope { max_items: 0, max_days: 7 };

        assert_eq!(s.list("密码", Filter::All, None, 10, false, SearchScope::ALL).unwrap().len(), 1);
        assert!(s.list("密码", Filter::All, None, 10, false, week).unwrap().is_empty());
        // 窗口内的照常搜得到
        assert_eq!(s.list("笔记", Filter::All, None, 10, false, week).unwrap().len(), 1);
    }

    /// 「收藏过的不再出现在历史里」：只影响历史那边，收藏页自己不受影响，
    /// 否则一开这个开关收藏页就空了
    #[test]
    fn hiding_favorites_only_affects_the_history_side() {
        let mut s = tmp_store("hide");
        let a = s.upsert(&text("随手复制的", "h1")).unwrap();
        let fav = s.upsert(&text("留着的清单", "h2")).unwrap();
        s.set_favorite(fav, true).unwrap();

        // 不开：历史里两条都在
        assert_eq!(s.list("", Filter::All, None, 10, false, SearchScope::ALL).unwrap().len(), 2);
        // 开了：历史里只剩没收藏的那条
        let left = s.list("", Filter::All, None, 10, true, SearchScope::ALL).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, a);
        // 收藏页照常
        assert_eq!(s.list("", Filter::Favorite, None, 10, true, SearchScope::ALL).unwrap().len(), 1);
        // 类型筛选也跟着排除
        assert_eq!(s.list("", Filter::Kind(Kind::Text), None, 10, true, SearchScope::ALL).unwrap().len(), 1);
    }

    /// 起了名字的能按名字搜到；起名字顺带就收藏了
    #[test]
    fn a_name_makes_it_findable_and_favorite() {
        let mut s = tmp_store("name");
        let a = s.upsert(&text("ssh deploy@10.0.0.8", "n1")).unwrap();
        s.upsert(&text("别的", "n2")).unwrap();
        s.set_name(a, "  生产机  ", true).unwrap();
        let hit = s.list("生产", Filter::Favorite, None, 10, false, SearchScope::ALL).unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!((hit[0].id, hit[0].name.as_str(), hit[0].template), (a, "生产机", true));
    }

    /// 改正文：内容、字数一起变；撞上别的记录的哈希要报错而不是悄悄合并
    #[test]
    fn editing_text_updates_meta_and_refuses_duplicates() {
        let mut s = tmp_store("edit");
        let a = s.upsert(&text("旧", "e1")).unwrap();
        s.upsert(&text("另一条", "e2")).unwrap();
        s.set_text(a, "新内容", "e3").unwrap();
        let c = s.get(a).unwrap().unwrap();
        assert_eq!((c.content.as_str(), c.meta.as_str()), ("新内容", "3"));
        assert!(s.set_text(a, "另一条", "e2").is_err());
    }

    /// 上一版留下的库（user_version = 1，没有 name / template 列）打开后要能直接用
    #[test]
    fn a_v1_database_gains_the_new_columns() {
        let dir = std::env::temp_dir().join(format!("wtools-clip-v1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = Connection::open(dir.join("clipboard.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE clips (
                   id INTEGER PRIMARY KEY, kind TEXT NOT NULL, content TEXT NOT NULL,
                   hash TEXT NOT NULL UNIQUE, meta TEXT NOT NULL DEFAULT '', source_app TEXT,
                   source_bundle TEXT, pinned INTEGER NOT NULL DEFAULT 0,
                   created_at INTEGER NOT NULL, used_at INTEGER NOT NULL,
                   tags TEXT NOT NULL DEFAULT '', ocr TEXT, ocr_text TEXT);
                 INSERT INTO clips (kind, content, hash, pinned, created_at, used_at)
                   VALUES ('text', '老数据', 'old', 1, 1, 1);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let mut s = Store::open(&dir, false).unwrap();
        let all = s.list("", Filter::Favorite, None, 10, false, SearchScope::ALL).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].content.as_str(), all[0].name.as_str(), all[0].template), ("老数据", "", false));
        // 再开一次不能重复加列
        drop(s);
        assert!(Store::open(&dir, false).is_ok());
    }

    /// 标签也是搜索目标：给某条打了「数据库」，搜这三个字就该找得到它
    #[test]
    fn search_also_looks_at_tags() {
        let mut s = tmp_store("tagsearch");
        let a = s.upsert(&text("select * from orders", "q1")).unwrap();
        s.upsert(&text("毫不相干的一段", "q2")).unwrap();
        s.set_tags(a, &["数据库".into(), "常用".into()]).unwrap();

        let hit = s.list("数据库", Filter::All, None, 10, false, SearchScope::ALL).unwrap();
        assert_eq!(hit.len(), 1, "按标签名搜不到");
        assert_eq!(hit[0].id, a);
        // 收藏页里同样要能搜到
        assert_eq!(s.list("数据库", Filter::Favorite, None, 10, false, SearchScope::ALL).unwrap().len(), 1);
        // 没这个标签的不会被捎上
        assert!(s.list("数据库", Filter::All, None, 10, false, SearchScope::ALL).unwrap().iter().all(|c| c.id == a));
    }

    #[test]
    fn dedupe_search_favorite_prune() {
        let mut s = tmp_store("a");
        let a = s.upsert(&text("hello world", "h1")).unwrap();
        let b = s.upsert(&text("100% 完成", "h2")).unwrap();
        assert_eq!(s.upsert(&text("hello world", "h1")).unwrap(), a);
        assert_eq!(s.list("", Filter::All, None, 10, false, SearchScope::ALL).unwrap().len(), 2);
        // LIKE 通配符被转义
        assert_eq!(s.list("%", Filter::All, None, 10, false, SearchScope::ALL).unwrap().len(), 1);
        assert_eq!(s.list("完成", Filter::All, None, 10, false, SearchScope::ALL).unwrap()[0].id, b);
        // 收藏 + 标签
        s.set_tags(a, &["工作".into(), "常用".into()]).unwrap();
        // tags() 按 Unicode 排序：工(U+5DE5) < 常(U+5E38)
        assert_eq!(s.tags().unwrap(), vec!["工作".to_string(), "常用".to_string()]);
        assert_eq!(s.list("", Filter::Favorite, None, 10, false, SearchScope::ALL).unwrap().len(), 1);
        assert_eq!(s.list("", Filter::All, Some("工作"), 10, false, SearchScope::ALL).unwrap()[0].id, a);
        assert!(s.list("", Filter::All, Some("工"), 10, false, SearchScope::ALL).unwrap().is_empty());
        // 收藏不会被清理
        s.prune(0, 0).unwrap();
        let left = s.list("", Filter::All, None, 10, false, SearchScope::ALL).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, a);
    }

    #[test]
    fn ocr_text_is_searchable() {
        let mut s = tmp_store("b");
        let id = s
            .upsert(&NewClip { kind: Kind::Image, content: "abc", hash: "i1", meta: "1×1", source_app: None, source_bundle: None })
            .unwrap();
        s.upsert(&text("later", "t1")).unwrap();
        s.set_ocr(id, "{}", "发票号码 12345").unwrap();
        assert_eq!(s.list("发票", Filter::Kind(Kind::Image), None, 10, false, SearchScope::ALL).unwrap()[0].id, id);
        assert!(s.get(id).unwrap().unwrap().has_ocr);
    }

    #[test]
    fn prune_by_days() {
        let mut s = tmp_store("c");
        let id = s.upsert(&text("old", "o1")).unwrap();
        s.conn.execute("UPDATE clips SET used_at = ?1 WHERE id = ?2", params![now() - 10 * 86_400, id]).unwrap();
        s.upsert(&text("new", "n1")).unwrap();
        s.prune(1000, 7).unwrap();
        let left = s.list("", Filter::All, None, 10, false, SearchScope::ALL).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].content, "new");
    }
}

#[cfg(test)]
mod migrate_real {
    /// `WTOOLS_MIGRATE_DIR=<目录> cargo test migrate_real -- --ignored`
    #[test]
    #[ignore]
    fn migrate_real() {
        let dir = std::env::var("WTOOLS_MIGRATE_DIR").unwrap();
        let mut s = super::Store::open(std::path::Path::new(&dir), false).unwrap();
        let n = s
            .list("", super::Filter::All, None, 100, false, crate::config::SearchScope::ALL)
            .unwrap()
            .len();
        println!("迁移后读取 {n} 条");
    }
}
