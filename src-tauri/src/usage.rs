//! 使用频率：记录每个结果被执行的次数与最近时间，用于搜索排序加权

use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Record {
    count: u32,
    last: u64,
}

pub struct Usage {
    path: PathBuf,
    records: Mutex<HashMap<String, Record>>,
}

/// 最多记多少条。应用卸载、插件删除、书签换地方之后，老 ID 会一直躺在文件里；
/// 超出就把最久没用过的丢掉——排序只看最近用过的那些，留着也没用
const MAX_RECORDS: usize = 800;

/// 超过上限时，把最久没用过的那些删掉（留 MAX_RECORDS 条）
fn prune(records: &mut HashMap<String, Record>) {
    if records.len() <= MAX_RECORDS {
        return;
    }
    let mut by_recency: Vec<(String, u64)> =
        records.iter().map(|(k, v)| (k.clone(), v.last)).collect();
    by_recency.sort_by_key(|(_, last)| std::cmp::Reverse(*last));
    for (id, _) in by_recency.into_iter().skip(MAX_RECORDS) {
        records.remove(&id);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Usage {
    pub fn load(path: PathBuf) -> Self {
        let records = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            records: Mutex::new(records),
        }
    }

    pub fn record(&self, id: &str) {
        let snapshot = {
            let mut r = self.records.lock().unwrap();
            let e = r.entry(id.to_string()).or_default();
            e.count = e.count.saturating_add(1);
            e.last = now();
            prune(&mut r);
            serde_json::to_string(&*r).ok()
        };
        // 落盘放到后台，不拖慢执行
        if let Some(data) = snapshot {
            let path = self.path.clone();
            std::thread::spawn(move || {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let tmp = path.with_extension("json.tmp");
                if std::fs::write(&tmp, data).is_ok() {
                    let _ = std::fs::rename(&tmp, &path);
                }
            });
        }
    }

    /// 条数超了就按「最近用过」淘汰
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.records.lock().unwrap().len()
    }

    /// 排序加分：次数取对数（避免常用项永远霸榜），最近 3 天用过的再额外加分
    pub fn boost(&self, id: &str) -> u32 {
        let r = self.records.lock().unwrap();
        let Some(rec) = r.get(id) else { return 0 };
        let freq = ((rec.count as f64).ln_1p() * 60.0) as u32;
        let recent = match now().saturating_sub(rec.last) {
            s if s < 3600 => 80,
            s if s < 86400 => 50,
            s if s < 3 * 86400 => 20,
            _ => 0,
        };
        freq + recent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_capped() {
        let path = std::env::temp_dir().join("wtools-usage-test").join("usage.json");
        let _ = std::fs::remove_file(&path);
        let u = Usage::load(path);
        for i in 0..MAX_RECORDS + 50 {
            u.record(&format!("codec:copy-{i}"));
        }
        assert_eq!(u.len(), MAX_RECORDS);
        // 最后记的那条一定还在
        assert!(u.boost(&format!("codec:copy-{}", MAX_RECORDS + 49)) > 0);
    }
}
