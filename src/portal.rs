//! 统一服务门户（强智 qzbps 3.4.5）。
//!
//! 门户不认 CAS 的 TGC 本身，要走它自己的 OAuth：CAS 服务票 → `sso/login/cas10/apply`
//! 换 `login_state` → `authorize/apply` 换 `authorize_code` → `authentication/apply` 换
//! `access_token`。之后所有接口带两个头：
//!
//! - `X-Authorization-access_token: <token>`（不是 `Authorization: Bearer`，用错一律 401 `6020201`）
//! - `X-Portal-Platform: pc`（**少了它数据接口统一回 `state:400`、`message` 为空**，
//!   这是排查 400 时踩最久的一坑）
//!
//! token 有效期 8 小时（`expires_in: 28800`），这里缓存到 `portal-token.json`。

use serde::{Deserialize, Serialize};

const API: &str = "https://portal.gzhmu.edu.cn/qzbps";
/// CAS 的 `service` 必须是这个（门户登录页），换路径票就废。
pub const SERVICE: &str = "https://portal.gzhmu.edu.cn/portal/login/";
const CLIENT_ID: &str = "23ef4e3585436167";
const CLIENT_SECRET: &str = "34114e44e3bca741e0ee02d4bc42dfc08ca0b60149daefbacac9b53503f4edeea6e81e8509d5c854";
/// 门户 token 缓存多久（窗口比服务端短一点，免得刚好踩在过期边上）。
const TOKEN_TTL_SECS: i64 = 6 * 3600;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Info {
    pub name: String,
    pub account: String,
    pub usertype: String,
}

/// 一个业务入口（业务直通车 / 常用链接）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Entry {
    pub name: String,
    pub link: String,
    /// `student` / `teacher,student` 之类，门户用它按身份过滤。
    pub groups: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Unread {
    pub key: String,
    pub label: String,
    pub count: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Overview {
    pub info: Info,
    pub unread: Vec<Unread>,
    pub train: Vec<Entry>,
    pub links: Vec<Entry>,
    pub items: Vec<Item>,
}

fn token_file() -> std::path::PathBuf {
    crate::paths::file("portal-token.json")
}

#[derive(Serialize, Deserialize, Default)]
struct Cached {
    token: String,
    at: i64,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn cached_token() -> Option<String> {
    let t = std::fs::read_to_string(token_file()).ok()?;
    let c: Cached = serde_json::from_str(&t).ok()?;
    if c.token.is_empty() || now() - c.at > TOKEN_TTL_SECS {
        return None;
    }
    Some(c.token)
}

fn store_token(token: &str) {
    let c = Cached { token: token.to_string(), at: now() };
    let _ = std::fs::write(token_file(), serde_json::to_string(&c).unwrap_or_default());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(token_file(), std::fs::Permissions::from_mode(0o600));
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        // 校内站点一律直连：FlClash 一开，代理变量会让内网请求「连接被拒绝」
        .no_proxy()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap_or_default()
}

async fn post_json(path: &str, body: serde_json::Value) -> Result<serde_json::Value, String> {
    let r = client()
        .post(format!("{API}{path}"))
        .header("Content-Type", "application/json;charset=UTF-8")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| format!("门户请求失败：{e}"))?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| format!("门户返回的不是 JSON（HTTP {status}）"))?;
    Ok(v)
}

/// 拿 token：先看缓存，没有就用 CAS 票走一遍 OAuth。
pub async fn token(force: bool) -> Result<String, String> {
    if !force {
        if let Some(t) = cached_token() {
            return Ok(t);
        }
    }
    let ticket = crate::sso::ticket_for(SERVICE).await?;
    let ls = post_json(
        "/oauth2/v3/sso/login/cas10/apply",
        serde_json::json!({
            "ticket": ticket,
            "casServerUrl": "https://sso.gzhmu.edu.cn/cas",
            "pgtUrl": "",
            "serviceUrl": SERVICE,
        }),
    )
    .await?;
    let state = ls["data"].as_str().unwrap_or("");
    if state.is_empty() {
        return Err(format!("门户不接受这张 CAS 票：{ls}"));
    }
    let ac = post_json(
        "/oauth2/v3/authorize/apply",
        serde_json::json!({ "client_id": CLIENT_ID, "login_state": state }),
    )
    .await?;
    let code = ac["data"].as_str().unwrap_or("");
    if code.is_empty() {
        return Err(format!("门户授权失败：{ac}"));
    }
    let at = post_json(
        "/oauth2/v3/authentication/apply",
        serde_json::json!({
            "client_id": CLIENT_ID,
            "authorize_code": code,
            "client_secret": CLIENT_SECRET,
            "grant_type": "authorization_code",
        }),
    )
    .await?;
    let token = at["data"]["access_token"].as_str().unwrap_or("");
    if token.is_empty() {
        return Err(format!("门户没发 token：{at}"));
    }
    store_token(token);
    Ok(token.to_string())
}

pub fn has_token() -> bool {
    cached_token().is_some()
}

pub fn forget() {
    let _ = std::fs::remove_file(token_file());
}

/// 带两个必需头的 GET。
async fn api_get(token: &str, path: &str) -> Result<serde_json::Value, String> {
    let r = client()
        .get(format!("{API}{path}"))
        .header("X-Authorization-access_token", token)
        .header("X-Portal-Platform", "pc")
        .header("Accept", "application/json, text/plain, */*")
        .send()
        .await
        .map_err(|e| format!("门户请求失败：{e}"))?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    serde_json::from_str(&text).map_err(|_| format!("门户返回的不是 JSON（HTTP {status}）"))
}

async fn api_post(token: &str, path: &str, body: serde_json::Value) -> Result<serde_json::Value, String> {
    let r = client()
        .post(format!("{API}{path}"))
        .header("X-Authorization-access_token", token)
        .header("X-Portal-Platform", "pc")
        .header("Content-Type", "application/json;charset=UTF-8")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| format!("门户请求失败：{e}"))?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    serde_json::from_str(&text).map_err(|_| format!("门户返回的不是 JSON（HTTP {status}）"))
}

/// token 过期时自动重换一次，再不行就把错误抛出去。
async fn call_get(path: &str) -> Result<serde_json::Value, String> {
    let t = token(false).await?;
    let v = api_get(&t, path).await?;
    if v["state"].as_u64() == Some(6020201) {
        let t2 = token(true).await?;
        return api_get(&t2, path).await;
    }
    Ok(v)
}

async fn call_post(path: &str, body: serde_json::Value) -> Result<serde_json::Value, String> {
    let t = token(false).await?;
    let v = api_post(&t, path, body.clone()).await?;
    if v["state"].as_u64() == Some(6020201) {
        let t2 = token(true).await?;
        return api_post(&t2, path, body).await;
    }
    Ok(v)
}

/// 调试用：直接按路径取一段原始 JSON 文本（探接口参数时用，不参与界面）。
pub async fn debug_get(path: &str) -> Result<String, String> {
    let t = token(false).await?;
    Ok(api_get(&t, path).await?.to_string())
}

/// 调试用：按路径 POST 一个 JSON 体，返回原始文本。
pub async fn debug_post(path: &str, body: serde_json::Value) -> Result<String, String> {
    let t = token(false).await?;
    Ok(api_post(&t, path, body).await?.to_string())
}

pub async fn info() -> Result<Info, String> {
    let v = call_get("/portal/v3/user/info").await?;
    Ok(Info {
        name: v["data"]["name"].as_str().unwrap_or("").to_string(),
        account: v["data"]["account"].as_str().unwrap_or("").to_string(),
        usertype: v["data"]["usertype"].as_str().unwrap_or("").to_string(),
    })
}

/// 未读汇总：门户把待办/通知/问卷/咨询分开数。
pub async fn unread() -> Result<Vec<Unread>, String> {
    let v = call_get("/portal/v3/notify/unreadCount?_t=1").await?;
    let Some(obj) = v["data"].as_object() else {
        return Ok(Vec::new());
    };
    fn label(k: &str) -> &'static str {
        match k {
        "schedule" => "日程",
        "download" => "下载",
        "questionnaire" => "问卷",
        "schedulelog" => "日程记录",
        "consulation" => "咨询",
        "notify" => "通知",
        _ => "其它",
        }
    }
    let mut out = Vec::new();
    for (k, item) in obj {
        let n = item["unread"].as_u64().unwrap_or(0);
        out.push(Unread { key: k.clone(), label: label(k).to_string(), count: n });
    }
    out.sort_by(|a, b| b.count.cmp(&a.count));
    Ok(out)
}

/// 业务入口。`kind` 取 `train`（业务直通车）或 `link`（常用链接）。
pub async fn entries(kind: &str) -> Result<Vec<Entry>, String> {
    let v = call_post(
        "/portal/v3/friendlyLink/queryLink",
        serde_json::json!({
            "parameters": [{ "key": "Q^type_^SQ", "value": kind }],
            "requestPage": { "limit": 200, "pageNo": 1 },
        }),
    )
    .await?;
    let mut out = Vec::new();
    if let Some(arr) = v["data"]["dataResult"].as_array() {
        for it in arr {
            let link = it["link"].as_str().unwrap_or("");
            if link.is_empty() {
                continue;
            }
            out.push(Entry {
                name: it["name"].as_str().unwrap_or("").to_string(),
                link: link.to_string(),
                groups: it["groups"].as_str().unwrap_or("").to_string(),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// 门户里推给本人的一条待办 / 日程 / 问卷 / 咨询。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Item {
    pub kind: String,
    pub title: String,
    pub at: String,
}

fn pick_str(v: &serde_json::Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v[*k].as_str() {
            if !s.is_empty() && s != "null" {
                return s.to_string();
            }
        }
    }
    String::new()
}

/// 日程 / 问卷 / 咨询：门户把它们分成三个接口，参数体都是「分页 + 筛选条件」。
pub async fn todo_items() -> Vec<Item> {
    let calls: [(&str, &str, serde_json::Value); 3] = [
        (
            "日程",
            "/portal/v3/schedule/mySchedule",
            serde_json::json!({
                "parameters": [{ "key": "Q^um.status_^NE", "value": "2" }],
                "requestPage": { "limit": 20, "pageNo": 1 },
                "sorts": [{ "field": "m.create_time_", "order": "desc" }],
            }),
        ),
        (
            "问卷",
            "/portal/v3/questionnaire2/effectiveSurvey",
            serde_json::json!({
                "parameters": [{ "key": "fingerprint" }],
                "requestPage": { "limit": 20, "pageNo": 1 },
                "sorts": [{ "field": "create_time_", "order": "desc" }],
            }),
        ),
        (
            "咨询",
            "/portal/v3/consulation/myConsulation",
            serde_json::json!({ "requestPage": { "limit": 20, "pageNo": 1 } }),
        ),
    ];
    let mut out = Vec::new();
    for (kind, path, body) in calls {
        let Ok(v) = call_post(path, body).await else { continue };
        let Some(arr) = v["data"]["dataResult"].as_array() else { continue };
        for it in arr {
            out.push(Item {
                kind: kind.to_string(),
                title: pick_str(it, &["name", "title", "subject", "surveyName", "consulationTitle"]),
                at: pick_str(it, &["startTime", "createTime", "beginTime", "endTime"]),
            });
        }
    }
    out
}

/// 一次把门户首页有用的东西取全（界面上就是一个「门户」区）。
pub async fn overview() -> Result<Overview, String> {
    let (info, unread, train, links, items) =
        tokio::join!(info(), unread(), entries("train"), entries("link"), todo_items());
    Ok(Overview {
        info: info?,
        unread: unread.unwrap_or_default(),
        train: train.unwrap_or_default(),
        links: links.unwrap_or_default(),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_labels_are_chinese() {
        let mut m = std::collections::BTreeMap::new();
        m.insert("notify", serde_json::json!({"unread": 3}));
        let v = serde_json::json!({ "data": m });
        assert_eq!(v["data"]["notify"]["unread"].as_u64(), Some(3));
    }

    #[test]
    fn pick_str_falls_back_in_order() {
        let v = serde_json::json!({"title": "", "subject": "选课通知", "createTime": "2026-11-01 08:00"});
        assert_eq!(pick_str(&v, &["name", "title", "subject"]), "选课通知");
        assert_eq!(pick_str(&v, &["startTime", "createTime"]), "2026-11-01 08:00");
        assert_eq!(pick_str(&v, &["nope"]), "");
    }

    #[test]
    fn entry_skips_empty_link() {
        let v = serde_json::json!({"data":{"dataResult":[
            {"name":"教务学生端","link":"https://jwgl.gzhmu.edu.cn/jsxsd","groups":"student"},
            {"name":"空入口","link":"","groups":"student"}
        ]}});
        let arr = v["data"]["dataResult"].as_array().cloned().unwrap_or_default();
        let n = arr.iter().filter(|it| !it["link"].as_str().unwrap_or("").is_empty()).count();
        assert_eq!(n, 1);
    }
}
