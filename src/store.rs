//! 本地存储：SQLite 增量入库。
//!
//! 表设计：
//!   items —— 所有见过的条目（唯一键 = url），含正文
//!   body_fts —— 正文全文索引（FTS5，中文用 unicode61 分词）
//!   state —— 键值杂项（上次抓取时间等）
//!
//! 正文只在需要时抓取，抓到后写 items.body 并同步进 FTS 虚表。

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use chrono::{Local, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension};

use crate::parser::Item;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS items (
    url        TEXT PRIMARY KEY,
    site       TEXT NOT NULL,
    title      TEXT NOT NULL,
    day        TEXT,
    first_seen TEXT NOT NULL,
    body       TEXT,
    body_at    TEXT
);
CREATE INDEX IF NOT EXISTS idx_items_day  ON items(day);
CREATE INDEX IF NOT EXISTS idx_items_site ON items(site);

CREATE TABLE IF NOT EXISTS state (
    key   TEXT PRIMARY KEY,
    value TEXT
);
"#;

const FTS_SCHEMA: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS body_fts USING fts5(
    url UNINDEXED, title, body, tokenize="unicode61"
);
"#;

pub struct Store {
    pub conn: Connection,
    pub fts: bool,
}

impl Store {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(dir) = db_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(db_path)?;
        // 两个实例同时打开时，写锁最多等 5 秒再报 busy，而不是立刻失败。
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // WAL 让读写互不阻塞；个别文件系统不支持时退回默认 journal，不阻断启动。
        let _ = conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;");
        conn.execute_batch(SCHEMA)?;

        // 老库补列
        let mut cols: HashSet<String> = HashSet::new();
        {
            let mut stmt = conn.prepare("PRAGMA table_info(items)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            for c in rows {
                cols.insert(c?);
            }
        }
        for (col, decl) in [("body", "TEXT"), ("body_at", "TEXT")] {
            if !cols.contains(col) {
                conn.execute(&format!("ALTER TABLE items ADD COLUMN {col} {decl}"), [])?;
            }
        }

        // FTS5 可能不可用（少见），失败就降级为 LIKE 检索
        let fts = conn.execute_batch(FTS_SCHEMA).is_ok()
            && conn.query_row("SELECT count(*) FROM body_fts", [], |r| r.get::<_, i64>(0)).is_ok();
        let me = Store { conn, fts };
        me.set_state("fts", if fts { "1" } else { "0" })?;
        Ok(me)
    }

    /// 入库，返回本次【之前没见过】的条目。
    pub fn save_items(&self, items: &[Item]) -> Result<Vec<Item>> {
        let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let mut fresh = Vec::new();
        // 一次抓取几百条，逐条自动提交会让中间状态可见、也慢；整批一个事务。
        let tx = self.conn.unchecked_transaction()?;
        for it in items {
            let exists: Option<String> = tx
                .query_row("SELECT url FROM items WHERE url=?", params![it.url], |r| r.get(0))
                .optional()?;
            if exists.is_some() {
                // 老条目补日期
                if let Some(d) = it.day {
                    tx.execute(
                        "UPDATE items SET day=? WHERE url=? AND (day IS NULL OR day='')",
                        params![d.format("%Y-%m-%d").to_string(), it.url],
                    )?;
                }
                continue;
            }
            tx.execute(
                "INSERT INTO items(url, site, title, day, first_seen) VALUES (?,?,?,?,?)",
                params![
                    it.url,
                    it.site,
                    it.title,
                    it.day.map(|d| d.format("%Y-%m-%d").to_string()),
                    now
                ],
            )?;
            fresh.push(it.clone());
        }
        tx.commit()?;
        Ok(fresh)
    }

    /// 写入正文，并同步进全文索引。返回写入条数。
    pub fn save_bodies(&self, bodies: &[(String, String)]) -> Result<usize> {
        let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let mut n = 0;
        for (url, text) in bodies {
            if text.trim().is_empty() {
                continue;
            }
            let title: Option<String> = self
                .conn
                .query_row("SELECT title FROM items WHERE url=?", params![url], |r| r.get(0))
                .optional()?;
            let Some(title) = title else { continue };

            self.conn.execute(
                "UPDATE items SET body=?, body_at=? WHERE url=?",
                params![text, now, url],
            )?;
            if self.fts {
                self.conn
                    .execute("DELETE FROM body_fts WHERE url=?", params![url])?;
                self.conn
                    .execute(
                        "INSERT INTO body_fts(url, title, body) VALUES (?,?,?)",
                        params![url, title, text],
                    )?;
            }
            n += 1;
        }
        Ok(n)
    }

    pub fn urls_without_body(&self, limit: usize) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT url FROM items WHERE body IS NULL ORDER BY day DESC LIMIT ?",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// (已有正文条数, 总条数)
    pub fn body_stats(&self) -> Result<(usize, usize)> {
        let have: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM items WHERE body IS NOT NULL", [], |r| r.get(0))?;
        let total: i64 = self.conn.query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0))?;
        Ok((have as usize, total as usize))
    }

    pub fn total_items(&self) -> Result<usize> {
        let n: i64 = self.conn.query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// 全文检索，返回 [(条目, 命中片段)]。
    ///
    /// 中文没有空格分词，unicode61 把连续汉字当一个词，
    /// 因此 FTS 对人名/短语有效、对较长查询可能漏；这里 FTS 与 LIKE 取并集。
    pub fn search_bodies(&self, query: &str, limit: usize) -> Result<Vec<(Item, String)>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<(Item, String)> = Vec::new();

        let collect = |url: String, title: String, body: Option<String>,
                       seen: &mut HashSet<String>, out: &mut Vec<(Item, String)>| {
            if !seen.insert(url.clone()) || out.len() >= limit {
                return;
            }
            let day: Option<NaiveDate> = self
                .conn
                .query_row("SELECT day FROM items WHERE url=?", params![&url], |r| {
                    r.get::<_, Option<String>>(0)
                })
                .ok()
                .flatten()
                .and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok());
            let site: String = self
                .conn
                .query_row("SELECT site FROM items WHERE url=?", params![&url], |r| r.get(0))
                .unwrap_or_default();
            let text = body.unwrap_or_default();
            let snip = snippet(&text, q);
            out.push((
                Item { site, title, url, day },
                snip,
            ));
        };

        // 1) FTS
        if self.fts {
            let escaped = q.replace('"', " ");
            let sql = "SELECT url, title, body FROM body_fts WHERE body_fts MATCH ? LIMIT ?";
            if let Ok(mut stmt) = self.conn.prepare(sql) {
                let pat = format!("\"{escaped}\"");
                if let Ok(rows) = stmt.query_map(params![pat, limit as i64], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))
                }) {
                    for row in rows.flatten() {
                        collect(row.0, row.1, row.2, &mut seen, &mut out);
                    }
                }
            }
        }

        // 2) LIKE 兜底（保证召回）
        let sql = "SELECT url, site, title, day, body FROM items WHERE body LIKE ? LIMIT ?";
        if let Ok(mut stmt) = self.conn.prepare(sql) {
            let pat = format!("%{q}%");
            if let Ok(rows) = stmt.query_map(params![pat, limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            }) {
                for row in rows.flatten() {
                    let (url, site, title, day, body) = row;
                    if !seen.insert(url.clone()) || out.len() >= limit {
                        continue;
                    }
                    let d = day.and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok());
                    let snip = snippet(body.as_deref().unwrap_or(""), q);
                    out.push((Item { site, title, url, day: d }, snip));
                }
            }
        }

        Ok(out)
    }

    pub fn set_state(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO state(key,value) VALUES(?,?) \
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_state(&self, key: &str, default: &str) -> String {
        self.conn
            .query_row("SELECT value FROM state WHERE key=?", params![key], |r| {
                r.get::<_, String>(0)
            })
            .unwrap_or_else(|_| default.to_string())
    }

    /// 库内最近一次有发布的日期。
    pub fn last_published_day(&self) -> Result<Option<NaiveDate>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT MAX(day) FROM items WHERE day IS NOT NULL", [], |r| r.get(0))
            .optional()?
            .flatten();
        Ok(v.and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok()))
    }
}

/// 取命中词前后若干字作为片段。
pub fn snippet(text: &str, needle: &str) -> String {
    // 旧版本入库的正文没解实体，摘要里会露出 &nbsp;，这里先解再截。
    let text = crate::parser::unescape_html(text);
    let text = text.as_str();
    const RADIUS: usize = 40;
    let chars: Vec<char> = text.chars().collect();
    let needle_chars: Vec<char> = needle.chars().collect();
    if needle_chars.is_empty() || chars.len() < needle_chars.len() {
        return String::new();
    }
    // 小写化可能把一个字符展开成多个（İ -> i + 组合点）；记录每个小写字符
    // 对应的原字符下标，截取时回到原字符串，避免用展开后的下标切 chars。
    let mut lower: Vec<char> = Vec::new();
    let mut owner: Vec<usize> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        for lc in c.to_lowercase() {
            lower.push(lc);
            owner.push(i);
        }
    }
    let nl: Vec<char> = needle_chars.iter().flat_map(|c| c.to_lowercase()).collect();
    if nl.is_empty() || lower.len() < nl.len() {
        return chars.iter().take(RADIUS * 2).collect();
    }

    let pos = (0..=lower.len() - nl.len()).find(|&i| lower[i..i + nl.len()] == nl[..]);
    let Some(p) = pos else {
        return chars.iter().take(RADIUS * 2).collect();
    };
    let start = owner[p].saturating_sub(RADIUS);
    let end = (owner[p + nl.len() - 1] + 1 + RADIUS).min(chars.len());
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    s.extend(&chars[start..end]);
    if end < chars.len() {
        s.push('…');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Store {
        Store::open(Path::new(":memory:")).unwrap()
    }

    fn item(url: &str, title: &str, day: (i32, u32, u32)) -> Item {
        Item {
            site: "jwc".into(),
            title: title.into(),
            url: url.into(),
            day: NaiveDate::from_ymd_opt(day.0, day.1, day.2),
        }
    }

    #[test]
    fn dedupes_on_save() {
        let s = mem();
        let a = item("https://a/1", "选课通知", (2026, 11, 1));
        assert_eq!(s.save_items(std::slice::from_ref(&a)).unwrap().len(), 1);
        assert_eq!(s.save_items(std::slice::from_ref(&a)).unwrap().len(), 0);
        assert_eq!(s.total_items().unwrap(), 1);
    }

    #[test]
    fn saves_and_searches_body() {
        let s = mem();
        s.save_items(&[item("https://a/1", "重修考试安排", (2026, 11, 1))]).unwrap();
        s.save_bodies(&[("https://a/1".into(), "各学院：重修考试定于十二月中旬举行。".into())])
            .unwrap();
        let hits = s.search_bodies("重修考试", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].1.contains("重修考试"));
        assert_eq!(s.body_stats().unwrap(), (1, 1));
    }

    #[test]
    fn reports_missing_bodies() {
        let s = mem();
        s.save_items(&[
            item("https://a/1", "已抓", (2026, 11, 2)),
            item("https://a/2", "未抓", (2026, 11, 1)),
        ])
        .unwrap();
        s.save_bodies(&[("https://a/1".into(), "正文".into())]).unwrap();
        let missing = s.urls_without_body(10).unwrap();
        assert_eq!(missing, vec!["https://a/2".to_string()]);
    }

    #[test]
    fn snippet_has_ellipsis() {
        let text = "前面的文字".repeat(20) + "关键词在这里" + &"后面的文字".repeat(20);
        let s = snippet(&text, "关键词");
        assert!(s.contains("关键词"));
        assert!(s.starts_with('…'));
    }

    #[test]
    fn snippet_decodes_legacy_entities() {
        let text = "通知&nbsp;内容：A&amp;B&nbsp;请查收。".to_string() + &"补足".repeat(30);
        let s = snippet(&text, "通知");
        assert!(!s.contains("&nbsp;") && !s.contains("&amp;"), "got: {s}");
        assert!(s.contains("A&B"), "got: {s}");
    }

    #[test]
    fn snippet_handles_expanding_lowercase() {
        // U+0130 的 to_lowercase 会展开成两个字符，旧实现用展开后的下标切 chars 会越界。
        let text = "İ".repeat(60) + "关键词";
        let s = snippet(&text, "关键词");
        assert!(s.contains("关键词"));
    }
}
