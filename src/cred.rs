//! 账号密码的唯一存放点：`credentials.json`（600）。
//!
//! 只存「账号 + 密码 + 是否记住」，不存 cookie / ticket：会话动不动就过期，
//! 各自放在自己的文件里重写（portal-session.json、webvpn.json、self-session.json…），
//! 混进来会互相覆盖。
//!
//! 旧版本把账号密码分散写在 portal.json（门户）与 net.json（校园网）里，
//! 这里在第一次读取时把它们并进来，并把旧文件改名成 *.migrated 留底，不删。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// 服务键 → 中文名。键写进 JSON，改名要兼顾旧数据。
pub const SERVICES: [(&str, &str); 2] = [
    ("edu", "统一身份认证"),
    ("net", "校园网 / 自助服务"),
];

pub fn label(service: &str) -> &'static str {
    SERVICES
        .iter()
        .find(|(k, _)| *k == service)
        .map(|(_, v)| *v)
        .unwrap_or("未知服务")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cred {
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub password: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    services: BTreeMap<String, Cred>,
}

/// 给前端看的一条：只有掩码后的账号，密码永远不出这层。
#[derive(Debug, Serialize)]
pub struct CredInfo {
    pub service: String,
    pub label: String,
    pub account: String,
    pub saved: bool,
}

fn dir() -> PathBuf {
    // 测试用环境变量换个目录，正常运行时读 paths 的统一定位
    if let Some(d) = std::env::var_os("GZHMUBOX_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    crate::paths::data_dir()
}

fn file(name: &str) -> PathBuf {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    d.join(name)
}

pub fn path() -> PathBuf {
    file("credentials.json")
}

fn read_store() -> Store {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(store: &Store) -> Result<(), String> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("建目录失败：{e}"))?;
    }
    let mut s = Store {
        version: 1,
        services: store.services.clone(),
    };
    // 空壳不留着，下次读到就是干净的
    s.services.retain(|_, c| !c.account.trim().is_empty() || !c.password.is_empty());
    let text = serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?;
    // 先写临时文件再改名：中途被打断也不会留下半截 JSON
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("写账号文件失败：{e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &p).map_err(|e| format!("保存账号文件失败：{e}"))?;
    Ok(())
}

fn read_legacy(name: &str) -> Option<Cred> {
    #[derive(Deserialize)]
    struct Legacy {
        #[serde(default)]
        account: String,
        #[serde(default)]
        password: String,
    }
    let p = file(name);
    let text = std::fs::read_to_string(p).ok()?;
    let l: Legacy = serde_json::from_str(&text).ok()?;
    let account = l.account.trim().to_string();
    if account.is_empty() || l.password.is_empty() {
        return None;
    }
    Some(Cred { account, password: l.password })
}

/// 把旧的 portal.json / net.json 并进 credentials.json，成功后旧文件改名留底。
fn migrate(store: &mut Store) -> bool {
    let mut changed = false;
    for (name, service) in [("portal.json", "edu"), ("net.json", "net")] {
        if store.services.contains_key(service) {
            continue;
        }
        if let Some(c) = read_legacy(name) {
            store.services.insert(service.to_string(), c);
            changed = true;
        }
    }
    if !changed {
        return false;
    }
    if save(store).is_err() {
        // 写不进去就别动旧文件，下次还有机会
        return false;
    }
    for name in ["portal.json", "net.json"] {
        let p = file(name);
        if p.exists() {
            let _ = std::fs::rename(&p, p.with_extension("json.migrated"));
        }
    }
    true
}

fn load() -> Store {
    let mut store = read_store();
    migrate(&mut store);
    store
}

/// 取某服务的账号密码；没有或残缺返回 None。
pub fn get(service: &str) -> Option<Cred> {
    load().services.get(service).and_then(|c| {
        if c.account.trim().is_empty() || c.password.is_empty() {
            None
        } else {
            Some(c.clone())
        }
    })
}

/// 第一次记住的账号密码；登录成功后调用。
pub fn remember(service: &str, account: &str, password: &str) -> Result<(), String> {
    let account = account.trim();
    if account.is_empty() || password.is_empty() {
        return Err("账号或密码为空，不保存".to_string());
    }
    let mut store = load();
    store.services.insert(
        service.to_string(),
        Cred { account: account.to_string(), password: password.to_string() },
    );
    save(&store)
}

/// 用户取消「记住」：把这条清掉（不保留账号）。
pub fn forget(service: &str) -> Result<(), String> {
    let mut store = load();
    if store.services.remove(service).is_some() {
        save(&store)?;
    }
    Ok(())
}

pub fn clear_all() -> Result<(), String> {
    let mut store = load();
    store.services.clear();
    save(&store)
}

fn mask(account: &str) -> String {
    let n = account.chars().count();
    if n <= 4 {
        return "*".repeat(n.max(1));
    }
    let head: String = account.chars().take(4).collect();
    let tail = n.saturating_sub(4);
    format!("{head}{}", "*".repeat(tail.min(4)))
}

/// 设置页要显示的一览：每条服务的账号（掩码）与是否已保存。
pub fn list() -> Vec<CredInfo> {
    let store = load();
    SERVICES
        .iter()
        .map(|(k, label)| {
            let c = store.services.get(*k);
            CredInfo {
                service: (*k).to_string(),
                label: (*label).to_string(),
                account: c.map(|c| mask(&c.account)).unwrap_or_default(),
                saved: c.map(|c| !c.password.is_empty()).unwrap_or(false),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_dir(tag: &str) -> (std::sync::MutexGuard<'static, ()>, PathBuf) {
        let g = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = tmp_dir(tag);
        unsafe { std::env::set_var("GZHMUBOX_CONFIG_DIR", &d) };
        (g, d)
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gzh-cred-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn mask_keeps_head_only() {
        assert_eq!(mask("2024110001"), "2024****");
        assert_eq!(mask("1234"), "****");
        assert_eq!(mask("12"), "**");
    }

    #[test]
    fn remember_and_forget() {
        let (_g, _d) = with_dir("rw");
        remember("net", "2024110001", "pw").unwrap();
        let got = get("net").unwrap();
        assert_eq!(got.account, "2024110001");
        assert_eq!(got.password, "pw");
        let infos = list();
        assert_eq!(infos.len(), 2);
        let net = infos.iter().find(|i| i.service == "net").unwrap();
        assert!(net.saved && net.account.starts_with("2024"));
        let edu = infos.iter().find(|i| i.service == "edu").unwrap();
        assert!(!edu.saved);
        forget("net").unwrap();
        assert!(get("net").is_none());
        unsafe { std::env::remove_var("GZHMUBOX_CONFIG_DIR") };
    }

    #[test]
    fn legacy_files_are_imported_once() {
        let (_g, d) = with_dir("migrate");
        std::fs::write(
            d.join("portal.json"),
            r#"{"account":"2024000001","password":"p1","remember":true}"#,
        )
        .unwrap();
        std::fs::write(d.join("net.json"), r#"{"account":"2024000001","password":"p2"}"#).unwrap();
        assert_eq!(get("edu").unwrap().password, "p1");
        assert_eq!(get("net").unwrap().password, "p2");
        // 旧文件改名留底，不再被读
        assert!(d.join("portal.json.migrated").exists());
        assert!(d.join("net.json.migrated").exists());
        assert!(!d.join("portal.json").exists());
        unsafe { std::env::remove_var("GZHMUBOX_CONFIG_DIR") };
    }
}
