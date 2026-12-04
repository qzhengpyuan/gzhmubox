//! 抓取层：并发拉取各站点列表页。
//!
//! 只读取公开页面，不登录、不携带任何凭据。

use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;

use crate::parser::{parse_listing, Item};
use crate::sources::{Site, SITES};

pub const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36";
pub const TIMEOUT_SECS: u64 = 8;

fn charset_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"(?i)charset=["']?([\w-]+)"#).unwrap())
}

/// 校内 CMS 普遍不发 Content-Type charset，直接按 utf-8 解会乱码。
/// 顺序：响应头 charset → 页面 meta 声明 → utf-8 → gb18030。
pub fn decode(bytes: &[u8], content_type: Option<&str>) -> String {
    let head = &bytes[..bytes.len().min(2048)];
    let head_str = String::from_utf8_lossy(head);
    let mut candidates: Vec<String> = Vec::new();

    if let Some(ct) = content_type {
        let ct = ct.to_ascii_lowercase();
        if let Some(pos) = ct.find("charset=") {
            let v = ct[pos + 8..].split(';').next().unwrap_or("").trim().to_string();
            candidates.push(v);
        }
    }
    if let Some(c) = charset_re().captures(&head_str) {
        candidates.push(c.get(1).unwrap().as_str().to_ascii_lowercase());
    }
    candidates.push("utf-8".to_string());
    candidates.push("gb18030".to_string());

    for enc in candidates {
        if matches!(enc.as_str(), "iso-8859-1" | "latin-1" | "ascii" | "") {
            continue;
        }
        if let Some(encoding) = encoding_rs::Encoding::for_label(enc.as_bytes()) {
            let (text, _, had_errors) = encoding.decode(bytes);
            if !had_errors {
                return text.into_owned();
            }
        }
    }
    encoding_rs::GB18030.decode(bytes).0.into_owned()
}

pub fn client() -> reqwest::blocking::Client {
    crate::http::blocking()
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .no_proxy()
        .user_agent(UA)
        .redirect(reqwest::redirect::Policy::limited(10))
        // 校内站点证书链偶尔不完整，但也不该默认放行；
        // 这里走系统根证书，失败时由调用方记录为错误。
        .build()
        .expect("构建 HTTP 客户端失败")
}

/// 判断是否是学校的「升级维护中」提示页。
pub fn is_maintenance(text: &str) -> bool {
    const MARKERS: [&str; 4] = ["网站升级维护中", "暂时无法访问", "网站维护中", "系统维护中"];
    MARKERS.iter().any(|m| text.contains(m))
}

#[derive(Debug)]
pub struct FetchOutcome {
    pub items: Vec<Item>,
    /// 抓取失败的站点与原因
    pub errors: Vec<(String, String)>,
    /// 站点处于维护状态的提示
    pub maintenance: Vec<String>,
}

/// 抓取单个列表页。返回 (条目, 状态说明)。
fn fetch_one(
    client: &reqwest::blocking::Client,
    site: &Site,
    list: &str,
) -> Result<Vec<Item>, (String, String)> {
    let url = if list.starts_with("http") {
        list.to_string()
    } else {
        format!("{}{}", site.base, list)
    };
    let resp = client
        .get(&url)
        .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
        .send()
        .map_err(|e| (url.clone(), format!("请求失败: {e}")))?;

    let status = resp.status();
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let bytes = resp
        .bytes()
        .map_err(|e| (url.clone(), format!("读取失败: {e}")))?;

    let html = decode(&bytes, ctype.as_deref());

    // 483 是学校自定义的「升级维护中」状态码
    if is_maintenance(&html) || status.as_u16() == 483 {
        return Err((url, "站点维护中".to_string()));
    }
    if !status.is_success() {
        return Err((url, format!("HTTP {}", status.as_u16())));
    }

    Ok(parse_listing(&html, site.key, &url))
}

/// 并发抓取全部站点列表页。
pub fn fetch_all() -> FetchOutcome {
    let n = 8; // 并发数：别把学校服务器打垮
    let client = client();
    let mut tasks: Vec<(&Site, &str)> = Vec::new();
    for s in SITES {
        for l in s.lists {
            tasks.push((s, l));
        }
    }

    let mut items: Vec<Item> = Vec::new();
    let mut errors: Vec<(String, String)> = Vec::new();
    let mut maintenance: Vec<String> = Vec::new();

    let queue = std::sync::Arc::new(std::sync::Mutex::new(tasks.into_iter()));
    let mut handles = Vec::new();
    for _ in 0..n {
        let client = client.clone();
        let queue = queue.clone();
        handles.push(std::thread::spawn(move || {
            let mut out: Vec<Result<Vec<Item>, (String, String)>> = Vec::new();
            loop {
                let next = { queue.lock().unwrap().next() };
                let Some((site, list)) = next else { break };
                let site: &'static Site = site;
                out.push(fetch_one(&client, site, list));
            }
            out
        }));
    }

    for h in handles {
        if let Ok(results) = h.join() {
            for r in results {
                match r {
                    Ok(v) => items.extend(v),
                    Err((u, why)) => {
                        if why.contains("维护") {
                            maintenance.push(u);
                        } else {
                            errors.push((u, why));
                        }
                    }
                }
            }
        }
    }

    // 去重：同一 URL 只留第一条（列表页可能有重复链接）
    let mut seen = std::collections::HashSet::new();
    items.retain(|i| seen.insert(i.url.clone()));
    items.sort_by(|a, b| b.day.cmp(&a.day).then_with(|| a.title.cmp(&b.title)));

    FetchOutcome { items, errors, maintenance }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_gbk() {
        let gbk = encoding_rs::GB18030.encode("广州医科大学通知");
        let out = decode(gbk.0.as_ref(), Some("text/html"));
        assert_eq!(out, "广州医科大学通知");
    }

    #[test]
    fn decodes_utf8() {
        let out = decode("广州医科大学".as_bytes(), Some("text/html; charset=utf-8"));
        assert_eq!(out, "广州医科大学");
    }

    #[test]
    fn spots_maintenance() {
        assert!(is_maintenance("网站升级维护中，暂时无法访问"));
        assert!(!is_maintenance("<title>关于开展选课的通知</title>"));
    }
}
