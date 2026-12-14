//! GitHub 最新版本查询与版本比较。
//!
//! 只在用户点「检查更新」或启动 2 秒后由前端触发，绝不阻塞启动；
//! 校内网络到 GitHub 常常不通，失败文案必须如实，不能显示成「已是最新版」。

const API: &str = "https://api.github.com/repos/qzhengpyuan/gzhmubox/releases/latest";
const REPO_PAGE: &str = "https://github.com/qzhengpyuan/gzhmubox";
const NOTES_MAX: usize = 2000;

#[derive(serde::Serialize)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub has_update: bool,
    pub tag: String,
    pub name: String,
    pub page_url: String,
    pub notes: String,
    pub published_at: String,
}

pub fn fetch(current: &str) -> Result<UpdateInfo, String> {
    let client = crate::http::blocking()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(6))
        .user_agent(format!("gzhmubox/{current}"))
        .build()
        .map_err(|e| format!("检查更新失败：连不上 GitHub（{e}）"))?;
    let resp = client
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("检查更新失败：连不上 GitHub（{e}）"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("检查更新失败：GitHub 返回 HTTP {}", status.as_u16()));
    }
    let body = resp
        .text()
        .map_err(|e| format!("检查更新失败：连不上 GitHub（{e}）"))?;
    parse_release(&body, current).map_err(|_| "检查更新失败：返回内容无法解析".to_string())
}

pub fn parse_release(body: &str, current: &str) -> Result<UpdateInfo, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("返回内容无法解析：{e}"))?;
    let tag = v
        .get("tag_name")
        .and_then(|t| t.as_str())
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "返回内容里没有 tag_name".to_string())?;
    let latest = tag.trim_start_matches(|c| c == 'v' || c == 'V').to_string();
    let page_url = v
        .get("html_url")
        .and_then(|u| u.as_str())
        .map(|u| u.trim())
        .filter(|u| !u.is_empty())
        .map(|u| u.to_string())
        .unwrap_or_else(|| format!("{REPO_PAGE}/releases/tag/{tag}"));
    let name = v
        .get("name")
        .and_then(|n| n.as_str())
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .unwrap_or(tag)
        .to_string();
    let notes: String = v
        .get("body")
        .and_then(|b| b.as_str())
        .unwrap_or("")
        .chars()
        .take(NOTES_MAX)
        .collect();
    let published_at = v
        .get("published_at")
        .and_then(|p| p.as_str())
        .unwrap_or("")
        .to_string();
    Ok(UpdateInfo {
        current: current.to_string(),
        latest: latest.clone(),
        has_update: compare_versions(&latest, current) == std::cmp::Ordering::Greater,
        tag: tag.to_string(),
        name,
        page_url,
        notes,
        published_at,
    })
}

/// 按点数逐段比；去前导 v，段里只取前导数字，认不出的按 0（事后缀不影响）。
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let pa = parts(a);
    let pb = parts(b);
    for i in 0..pa.len().max(pb.len()) {
        let x = *pa.get(i).unwrap_or(&0);
        let y = *pb.get(i).unwrap_or(&0);
        match x.cmp(&y) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    std::cmp::Ordering::Equal
}

fn parts(v: &str) -> Vec<u64> {
    let core = v.trim().trim_start_matches(|c| c == 'v' || c == 'V');
    let core = core.split(['-', '+']).next().unwrap_or(core);
    core.split('.')
        .map(|seg| {
            let digits: String = seg.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u64>().unwrap_or(0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn compare_versions_orders() {
        assert_eq!(compare_versions("0.3.1", "0.4.0"), Ordering::Less);
        assert_eq!(compare_versions("0.4.0", "0.4.0"), Ordering::Equal);
        assert_eq!(compare_versions("v0.4.0", "0.4.0"), Ordering::Equal);
        assert_eq!(compare_versions("0.10.0", "0.9.9"), Ordering::Greater);
        assert_eq!(compare_versions("0.3.1-beta.1", "0.3.1"), Ordering::Equal);
        assert_eq!(compare_versions("a.b.c", "0.0.0"), Ordering::Equal);
        assert_eq!(compare_versions("", "0.0.1"), Ordering::Less);
    }

    const SAMPLE: &str = r#"{
      "tag_name": "v0.4.0",
      "name": "v0.4.0",
      "html_url": "https://github.com/qzhengpyuan/gzhmubox/releases/tag/v0.4.0",
      "body": "1. 日志页\n2. 检查更新",
      "published_at": "2026-12-14T10:00:00Z"
    }"#;

    #[test]
    fn parse_release_full() {
        let u = parse_release(SAMPLE, "0.3.1").unwrap();
        assert_eq!(u.current, "0.3.1");
        assert_eq!(u.latest, "0.4.0");
        assert!(u.has_update);
        assert_eq!(u.tag, "v0.4.0");
        assert_eq!(u.name, "v0.4.0");
        assert_eq!(u.notes, "1. 日志页\n2. 检查更新");
        assert_eq!(u.published_at, "2026-12-14T10:00:00Z");
        assert!(u.page_url.ends_with("/releases/tag/v0.4.0"));
    }

    #[test]
    fn parse_release_empty_body() {
        let body = r#"{"tag_name":"v0.3.1","html_url":"https://x/y","body":""}"#;
        let u = parse_release(body, "0.3.1").unwrap();
        assert_eq!(u.notes, "");
        assert!(!u.has_update);
    }

    #[test]
    fn parse_release_missing_html_url() {
        let u = parse_release(r#"{"tag_name":"v0.5.0"}"#, "0.3.1").unwrap();
        assert_eq!(u.page_url, "https://github.com/qzhengpyuan/gzhmubox/releases/tag/v0.5.0");
        assert_eq!(u.name, "v0.5.0");
    }

    #[test]
    fn parse_release_bad_json() {
        assert!(parse_release("", "0.3.1").is_err());
        assert!(parse_release("{", "0.3.1").is_err());
        assert!(parse_release("[]", "0.3.1").is_err());
        assert!(parse_release(r#"{"tag_name":""}"#, "0.3.1").is_err());
    }

    #[test]
    fn notes_cut_on_char_boundary() {
        let body = format!(r#"{{"tag_name":"v0.4.0","body":"{}"}}"#, "汉".repeat(2500));
        let u = parse_release(&body, "0.3.1").unwrap();
        assert_eq!(u.notes.chars().count(), 2000);
    }
}
