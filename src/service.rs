//! 业务层：把抓取、存储、订阅、检索串起来。
//!
//! 与 Python 版 AppService 对应，但这里做成无状态函数 + 共享 Store，
//! 由前端通过 Tauri 命令调用。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use chrono::{Local, NaiveDate};
use rusqlite::params_from_iter;
use rusqlite::types::Value;
use serde::Serialize;

use crate::article;
use crate::fetch::{fetch_all, is_maintenance};
use crate::keywords::{filter_items, load_groups, merged, parse_text, render_text, save_groups, save_keywords, Group, matches};
use crate::parser::Item;
use crate::sources::{all_sites, site_name};
use crate::store::Store;

/// 只对真正的「库坏了」做自愈；权限、磁盘满等错误原样返回，避免把好库挪走。
fn is_corrupt_db(e: &anyhow::Error) -> bool {
    e.chain().any(|c| match c.downcast_ref::<rusqlite::Error>() {
        Some(rusqlite::Error::SqliteFailure(err, _)) => matches!(
            err.code,
            rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase
        ),
        _ => false,
    })
}

/// 前端需要的条目视图（含显示用字段）
#[derive(Debug, Clone, Serialize)]
pub struct ItemView {
    pub url: String,
    pub site: String,
    pub site_name: String,
    pub title: String,
    pub day: String,
    pub day_sort: String,
    pub hits: Vec<String>,
    pub snip: String,
    pub has_body: bool,
}

impl ItemView {
    pub fn from_item(it: &Item, hits: Vec<String>, snip: String, has_body: bool) -> Self {
        let day = it.day_str();
        ItemView {
            url: it.url.clone(),
            site: it.site.clone(),
            site_name: site_name(&it.site).to_string(),
            title: it.title.clone(),
            day: day.clone(),
            day_sort: if it.day.is_some() { day } else { String::new() },
            hits,
            snip,
            has_body,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RefreshReport {
    pub fetched: usize,
    pub fresh: usize,
    pub total: usize,
    pub errors: Vec<String>,
    pub maintenance: Vec<String>,
    pub fetched_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BodyReport {
    pub written: usize,
    pub have: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub total: usize,
    pub today: usize,
    pub watched: usize,
    pub body_have: usize,
    pub body_total: usize,
    pub last_published: String,
    pub fetched_at: String,
    pub sites: usize,
}

/// 全应用共享的状态。
pub struct App {
    pub store: Arc<Mutex<Store>>,
    pub home: PathBuf,
    pub running: AtomicBool,
}

impl App {
    pub fn new(home: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&home)?;
        let db = home.join("items.db");
        let store = match Store::open(&db) {
            Ok(s) => s,
            Err(first) => {
                if !is_corrupt_db(&first) {
                    return Err(first);
                }
                // 库坏了不能让整个程序起不来：把旧库及 WAL/SHM/journal 挪走，重建空库。
                // 旧文件保留在数据目录里，用户还能拿回来。
                let stamp = Local::now().format("%Y%m%d-%H%M%S");
                let base = format!("items.db.corrupt-{stamp}");
                let mut moved = false;
                for suffix in ["", "-wal", "-shm", "-journal"] {
                    let src = home.join(format!("items.db{suffix}"));
                    if src.exists() {
                        let dst = home.join(format!("{base}{suffix}"));
                        if std::fs::rename(&src, &dst).is_ok() {
                            moved = true;
                        }
                    }
                }
                if !moved {
                    return Err(first);
                }
                eprintln!(
                    "[store] items.db 打不开（{first}），已改名为 {}，重建空库",
                    home.join(&base).display()
                );
                Store::open(&db).map_err(|e| {
                    anyhow::anyhow!(
                        "重建数据库失败：{e}（旧库已挪到 {}）",
                        home.join(&base).display()
                    )
                })?
            }
        };
        Ok(App {
            store: Arc::new(Mutex::new(store)),
            home,
            running: AtomicBool::new(false),
        })
    }

    pub fn keyword_file(&self) -> PathBuf {
        self.home.join("keywords.json")
    }

    /// 订阅词分组。文件里没有就返回一个「默认」组，内容是内置的默认词。
    pub fn kw_groups(&self) -> Vec<Group> {
        let g = load_groups(&self.keyword_file());
        if g.is_empty() {
            vec![Group::new("默认", default_keywords())]
        } else {
            g
        }
    }

    /// 所有启用组里的词（匹配用）。
    pub fn keywords(&self) -> Vec<String> {
        let k = merged(&self.kw_groups());
        if k.is_empty() {
            default_keywords()
        } else {
            k
        }
    }

    /// 分组的文本形态，界面直接编辑这段。
    pub fn kw_text(&self) -> String {
        render_text(&self.kw_groups())
    }

    pub fn set_kw_groups(&self, groups: &[Group]) -> Result<()> {
        save_groups(&self.keyword_file(), groups)?;
        Ok(())
    }

    pub fn set_kw_text(&self, text: &str) -> Result<()> {
        save_groups(&self.keyword_file(), &parse_text(text))?;
        Ok(())
    }

    /// 抓取全部站点并入库。
    pub fn refresh(&self) -> Result<RefreshReport> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err(anyhow::anyhow!("正在刷新，请稍候"));
        }
        struct Reset<'a>(&'a AtomicBool);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let _reset = Reset(&self.running);
        let outcome = fetch_all();
        let store = self.store.lock().unwrap();
        let fresh = store.save_items(&outcome.items)?;
        let now = Local::now().format("%Y-%m-%d %H:%M").to_string();
        store.set_state("fetched_at", &now)?;
        let total = store.total_items()?;

        let maint_sites: Vec<String> = outcome
            .maintenance
            .iter()
            .filter_map(|u| u.split('/').nth(2).map(|h| h.to_string()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();

        Ok(RefreshReport {
            fetched: outcome.items.len(),
            fresh: fresh.len(),
            total,
            errors: outcome.errors.iter().map(|(u, e)| format!("{u} —— {e}")).collect(),
            maintenance: maint_sites,
            fetched_at: now,
        })
    }

    /// 按条件查询条目。
    /// 列表查询。`scope` 决定搜索范围：
    /// - `"title"`（默认）：只搜标题
    /// - `"full"`：标题 + 正文一起搜，正文里命中的会带出上下文片段
    pub fn query(
        &self,
        site: &str,
        days: i64,
        text: &str,
        limit: usize,
        scope: &str,
    ) -> Result<Vec<ItemView>> {
        let full_text = scope == "full";
        let store = self.store.lock().unwrap();
        let kws = self.keywords();
        let today = Local::now().date_naive();
        let cutoff = if days > 0 {
            Some(today - chrono::Duration::days(days - 1))
        } else {
            None
        };

        // 过滤条件必须在 LIMIT 之前进 SQL。原来先取 limit 条再在 Rust 里筛，
        // 库里的条目一多，旧日期/非当前站点就会被挤出 limit 而永远查不到。
        // SQLite 的 lower() 只折叠 ASCII，这与原来的 Rust 侧行为在中文上一致；
        // 非 ASCII 的大小写变体属于极少数，不为此引入自定义 SQL 函数。
        let needle = text.to_lowercase();
        let mut sql =
            String::from("SELECT url, site, title, day, body IS NOT NULL FROM items WHERE 1=1");
        let mut args: Vec<Value> = Vec::new();
        if let Some(c) = cutoff {
            sql.push_str(" AND day >= ?");
            args.push(Value::Text(c.format("%Y-%m-%d").to_string()));
        }
        if !site.is_empty() {
            sql.push_str(" AND site = ?");
            args.push(Value::Text(site.to_string()));
        }
        if !needle.is_empty() {
            if full_text {
                sql.push_str(
                    " AND (instr(lower(title), ?) > 0 OR instr(lower(COALESCE(body, '')), ?) > 0)",
                );
                args.push(Value::Text(needle.clone()));
                args.push(Value::Text(needle.clone()));
            } else {
                sql.push_str(" AND instr(lower(title), ?) > 0");
                args.push(Value::Text(needle.clone()));
            }
        }
        sql.push_str(" ORDER BY day DESC, first_seen DESC LIMIT ?");
        args.push(Value::Integer(limit as i64));

        let mut stmt = store.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, bool>(4)?,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows.flatten() {
            let (url, s, title, day, has_body) = row;
            let d = day.and_then(|x| NaiveDate::parse_from_str(&x, "%Y-%m-%d").ok());
            let mut snip = String::new();
            if !needle.is_empty() && !title.to_lowercase().contains(&needle) {
                // 能走到这里说明 SQL 命中的是正文；正文一定有，取出来做片段。
                let body: Option<String> = store
                    .conn
                    .query_row("SELECT body FROM items WHERE url=?", [&url], |r| r.get(0))
                    .ok()
                    .flatten();
                if let Some(b) = body {
                    snip = crate::store::snippet(&b, text);
                } else {
                    continue;
                }
            }
            let it = Item { site: s, title, url, day: d };
            let hits = matches(&it.title, &kws);
            out.push(ItemView::from_item(&it, hits, snip, has_body));
        }
        Ok(out)
    }

    /// 今天发布的条目（严格只认今天）。
    pub fn today(&self) -> Result<Vec<ItemView>> {
        let store = self.store.lock().unwrap();
        let kws = self.keywords();
        let today = Local::now().date_naive();
        let mut stmt = store.conn.prepare(
            "SELECT url, site, title, body IS NOT NULL FROM items WHERE day=? \
             ORDER BY first_seen DESC",
        )?;
        let rows = stmt.query_map([today.format("%Y-%m-%d").to_string()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            let (url, s, title, has_body) = row;
            let it = Item { site: s, title, url, day: Some(today) };
            let hits = matches(&it.title, &kws);
            out.push(ItemView::from_item(&it, hits, String::new(), has_body));
        }
        Ok(out)
    }

    /// 我的订阅：标题命中关键词的条目。
    pub fn watched(&self, days: i64, limit: usize) -> Result<Vec<ItemView>> {
        let store = self.store.lock().unwrap();
        let kws = self.keywords();
        let today = Local::now().date_naive();
        let cutoff = if days > 0 {
            Some(today - chrono::Duration::days(days - 1))
        } else {
            None
        };
        let mut stmt = store.conn.prepare(
            "SELECT url, site, title, day, body IS NOT NULL FROM items \
             ORDER BY day DESC, first_seen DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, bool>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            let (url, s, title, day, has_body) = row;
            let d = day.and_then(|x| NaiveDate::parse_from_str(&x, "%Y-%m-%d").ok());
            if let Some(c) = cutoff {
                match d {
                    Some(d) if d >= c => {}
                    _ => continue,
                }
            }
            let it = Item { site: s, title, url, day: d };
            let hits = matches(&it.title, &kws);
            if hits.is_empty() {
                continue;
            }
            out.push(ItemView::from_item(&it, hits, String::new(), has_body));
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    /// 全文检索。
    pub fn search(&self, q: &str, limit: usize) -> Result<Vec<ItemView>> {
        let store = self.store.lock().unwrap();
        let kws = self.keywords();
        let hits = store.search_bodies(q, limit)?;
        Ok(hits
            .into_iter()
            .map(|(it, snip)| {
                let h = matches(&it.title, &kws);
                ItemView::from_item(&it, h, snip, true)
            })
            .collect())
    }

    /// 取单条正文；库里没有就现抓一次并入库。
    pub fn body(&self, url: &str) -> Result<String> {
        {
            let store = self.store.lock().unwrap();
            let existing: Option<String> = store
                .conn
                .query_row("SELECT body FROM items WHERE url=?", [url], |r| r.get(0))
                .ok()
                .flatten();
            if let Some(b) = existing {
                if !b.trim().is_empty() {
                    // 旧版本入库时没解实体，库里的正文可能还留着 &nbsp;，显示前统一解一次。
                    return Ok(crate::parser::unescape_html(&b));
                }
            }
        }
        let cli = crate::fetch::client();
        let text = article::fetch_article(&cli, url);
        if !text.trim().is_empty() {
            let store = self.store.lock().unwrap();
            store.save_bodies(&[(url.to_string(), text.clone())])?;
        }
        Ok(text)
    }

    /// 批量抓正文。只抓还没有正文的条目。
    pub fn fetch_bodies(&self, limit: usize, progress: Option<Arc<dyn Fn(usize, usize) + Send + Sync>>) -> Result<BodyReport> {
        let urls: Vec<String> = {
            let store = self.store.lock().unwrap();
            store.urls_without_body(limit)?
        };
        if urls.is_empty() {
            let store = self.store.lock().unwrap();
            let (have, total) = store.body_stats()?;
            return Ok(BodyReport { written: 0, have, total });
        }
        let urls: Vec<String> = urls;
        let res = article::fetch_many(&urls, 8, progress);
        let store = self.store.lock().unwrap();
        let written = store.save_bodies(&res)?;
        let (have, total) = store.body_stats()?;
        Ok(BodyReport { written, have, total })
    }


    /// 只抓指定的一批 URL（用于"抓选中的那几条"）。
    /// 已经在库里的正文会被 save_bodies 覆盖成新抓到的，没抓到的保持原样。
    pub fn fetch_bodies_for(
        &self,
        urls: &[String],
        progress: Option<Arc<dyn Fn(usize, usize) + Send + Sync>>,
    ) -> Result<BodyReport> {
        if urls.is_empty() {
            let store = self.store.lock().unwrap();
            let (have, total) = store.body_stats()?;
            return Ok(BodyReport { written: 0, have, total });
        }
        let res = article::fetch_many(urls, 8, progress);
        let store = self.store.lock().unwrap();
        let written = store.save_bodies(&res)?;
        let (have, total) = store.body_stats()?;
        Ok(BodyReport { written, have, total })
    }

    pub fn stats(&self) -> Result<Stats> {
        let store = self.store.lock().unwrap();
        let (have, total) = store.body_stats()?;
        let today_n: i64 = store.conn.query_row(
            "SELECT COUNT(*) FROM items WHERE day=?",
            [Local::now().date_naive().format("%Y-%m-%d").to_string()],
            |r| r.get(0),
        )?;
        let last = store
            .last_published_day()?
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let all = self.query_all_locked(&store)?;
        let kws = self.keywords();
        let watched = filter_items(&all, &kws).len();
        Ok(Stats {
            total,
            today: today_n as usize,
            watched,
            body_have: have,
            body_total: total,
            last_published: last,
            fetched_at: store.get_state("fetched_at", "从未抓取"),
            sites: all_sites().len(),
        })
    }

    fn query_all_locked(&self, store: &Store) -> Result<Vec<Item>> {
        let mut stmt = store
            .conn
            .prepare("SELECT url, site, title, day FROM items")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        Ok(rows
            .flatten()
            .map(|(url, site, title, day)| Item {
                site,
                title,
                url,
                day: day.and_then(|x| NaiveDate::parse_from_str(&x, "%Y-%m-%d").ok()),
            })
            .collect())
    }


    /// 取某条通知的附件列表（现抓页面，不缓存——附件会变）
    pub fn attachments(&self, url: &str) -> Result<Vec<crate::article::Attachment>> {
        let cli = crate::fetch::client();
        let Ok(resp) = cli
            .get(url)
            .header("Accept-Language", "zh-CN,zh;q=0.9")
            .send()
        else {
            return Ok(Vec::new());
        };
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let ctype = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let Ok(bytes) = resp.bytes() else {
            return Ok(Vec::new());
        };
        let html = crate::fetch::decode(&bytes, ctype.as_deref());
        if crate::fetch::is_maintenance(&html) {
            return Ok(Vec::new());
        }
        Ok(crate::article::extract_attachments(&html, url))
    }

    /// 下载附件到 `dir`，返回保存路径
    pub fn download_attachment(
        &self,
        url: &str,
        name: &str,
        dir: &str,
    ) -> Result<String, String> {
        let cli = crate::fetch::client();
        let save_dir = std::path::PathBuf::from(dir);
        crate::article::download_attachment(&cli, url, &save_dir, name)
            .map(|p| p.to_string_lossy().to_string())
    }

    /// 默认下载目录：~/下载/广医信息盒
    pub fn default_download_dir(&self) -> String {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        std::path::PathBuf::from(home)
            .join("下载")
            .join("广医信息盒")
            .to_string_lossy()
            .to_string()
    }

    /// 扁平接口（手机端在用）：整体覆盖成单一「未分组」组。
    pub fn set_keywords(&self, kws: &[String]) -> Result<()> {
        if load_groups(&self.keyword_file()).is_empty() {
            save_keywords(&self.keyword_file(), kws)?;
        } else {
            save_groups(&self.keyword_file(), &[Group::new("未分组", kws.to_vec())])?;
        }
        Ok(())
    }

    pub fn sites_json(&self) -> Vec<(String, String)> {
        all_sites()
            .iter()
            .map(|s| (s.key.to_string(), s.name.to_string()))
            .collect()
    }
}

/// 第一次运行时给一套学生常用词。
pub fn default_keywords() -> Vec<String> {
    ["推免", "保研", "奖学金", "选课", "重修", "考试", "招聘"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// 维护状态判断（供前端提示用）
pub fn looks_like_maintenance(text: &str) -> bool {
    is_maintenance(text)
}

#[cfg(test)]
mod bench {
    use super::*;

    #[test]
    fn stats_is_fast() {
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap())
            .join(".config").join("gzhmubox");
        let app = App::new(home).unwrap();
        let t0 = std::time::Instant::now();
        let st = app.stats().unwrap();
        let d = t0.elapsed();
        println!("stats 耗时 {:?} → total={} watched={}", d, st.total, st.watched);
        assert!(d.as_millis() < 500, "stats 太慢: {:?}", d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn temp_home(tag: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "gzhmubox-{tag}-{}-{stamp}",
            std::process::id()
        ))
    }

    fn insert(
        store: &Store,
        url: &str,
        site: &str,
        title: &str,
        day: &str,
        first_seen: &str,
    ) {
        store
            .conn
            .execute(
                "INSERT INTO items(url, site, title, day, first_seen) VALUES (?,?,?,?,?)",
                params![url, site, title, day, first_seen],
            )
            .unwrap();
    }

    #[test]
    fn query_filters_site_before_limit() {
        let home = temp_home("query-site");
        let app = App::new(home.clone()).unwrap();
        {
            let store = app.store.lock().unwrap();
            // 先插目标站点（first_seen 更旧），再插 50 条别的站点；
            // 旧实现先 LIMIT 10 只会拿到后 50 条，site=b 永远筛不到。
            insert(&store, "https://b/1", "b", "旧站点消息", "2026-12-01", "2026-11-30T00:00:00");
            for i in 0..50 {
                insert(
                    &store,
                    &format!("https://a/{i}"),
                    "a",
                    &format!("新消息 {i}"),
                    "2026-12-01",
                    &format!("2026-12-01T00:00:{i:02}"),
                );
            }
        }
        let got = app.query("b", 0, "", 10, "title").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].url, "https://b/1");
        drop(app);
        std::fs::remove_dir_all(home).ok();
    }

    #[test]
    fn query_filters_text_before_limit() {
        let home = temp_home("query-text");
        let app = App::new(home.clone()).unwrap();
        {
            let store = app.store.lock().unwrap();
            insert(&store, "https://b/1", "b", "目标旧消息", "2026-12-01", "2026-11-30T00:00:00");
            for i in 0..50 {
                insert(
                    &store,
                    &format!("https://a/{i}"),
                    "a",
                    &format!("普通消息 {i}"),
                    "2026-12-01",
                    &format!("2026-12-01T00:00:{i:02}"),
                );
            }
        }
        let got = app.query("", 0, "目标", 10, "title").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].url, "https://b/1");
        drop(app);
        std::fs::remove_dir_all(home).ok();
    }

    #[test]
    fn query_full_text_finds_body_and_snippets() {
        let home = temp_home("query-full");
        let app = App::new(home.clone()).unwrap();
        {
            let store = app.store.lock().unwrap();
            insert(&store, "https://a/1", "a", "普通标题", "2026-12-01", "2026-12-01T00:00:00");
            let body = "开头".repeat(30) + "目标词" + &"结尾".repeat(30);
            store.save_bodies(&[("https://a/1".into(), body)]).unwrap();
        }
        let got = app.query("", 0, "目标词", 10, "full").unwrap();
        assert_eq!(got.len(), 1);
        assert!(got[0].snip.contains("目标词"));
        assert!(app.query("", 0, "目标词", 10, "title").unwrap().is_empty());
        drop(app);
        std::fs::remove_dir_all(home).ok();
    }

    #[test]
    fn body_decodes_legacy_entities() {
        let home = temp_home("body-entities");
        let app = App::new(home.clone()).unwrap();
        {
            let store = app.store.lock().unwrap();
            insert(&store, "https://a/1", "a", "通知", "2026-12-01", "2026-12-01T00:00:00");
            store
                .save_bodies(&[("https://a/1".into(), "正文&nbsp;A&amp;B&nbsp;结束".into())])
                .unwrap();
        }
        let text = app.body("https://a/1").unwrap();
        assert!(!text.contains("&nbsp;") && !text.contains("&amp;"), "got: {text}");
        assert!(text.contains("A&B"), "got: {text}");
        drop(app);
        std::fs::remove_dir_all(home).ok();
    }

    #[test]
    fn corrupt_db_is_moved_and_rebuilt() {
        let home = temp_home("corrupt");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("items.db"), b"definitely not a sqlite database").unwrap();
        let app = App::new(home.clone()).unwrap();
        assert_eq!(app.store.lock().unwrap().total_items().unwrap(), 0);
        let names: Vec<String> = std::fs::read_dir(&home)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("items.db.corrupt-")),
            "旧库应被改名保留: {names:?}"
        );
        drop(app);
        std::fs::remove_dir_all(home).ok();
    }
}
