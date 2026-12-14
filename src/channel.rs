//! 通道模式：自动 / 仅直连 / 仅 WebVPN。
//!
//! 切换要立刻生效，所以模式一变就清掉 sso 的直连探测缓存，否则最长 60 秒
//! 内仍按上一次探测结果走。

use std::path::Path;

pub const AUTO: &str = "auto";
pub const DIRECT: &str = "direct";
pub const VPN: &str = "vpn";
pub const MODES: [&str; 3] = [AUTO, DIRECT, VPN];

fn file(dir: &Path) -> std::path::PathBuf {
    dir.join("channel-mode.json")
}

pub fn mode() -> String {
    mode_in(&crate::paths::data_dir())
}

/// 缺文件、坏 JSON、取值不认识一律当 auto。
pub fn mode_in(dir: &Path) -> String {
    let Ok(text) = std::fs::read_to_string(file(dir)) else {
        return AUTO.to_string();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return AUTO.to_string();
    };
    match v.get("mode").and_then(|m| m.as_str()) {
        Some(m) if MODES.contains(&m) => m.to_string(),
        _ => AUTO.to_string(),
    }
}

pub fn set(mode: &str) -> Result<String, String> {
    set_in(&crate::paths::data_dir(), mode)
}

pub fn set_in(dir: &Path, mode: &str) -> Result<String, String> {
    if !MODES.contains(&mode) {
        return Err(format!("通道取值不对：{mode}"));
    }
    let p = file(dir);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("保存通道设置失败：{e}"))?;
    }
    let text = serde_json::json!({ "mode": mode }).to_string();
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("保存通道设置失败：{e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &p).map_err(|e| format!("保存通道设置失败：{e}"))?;
    crate::sso::invalidate_direct_cache();
    Ok(mode.to_string())
}

/// 这次请求走不走直连：direct 恒真、vpn 恒假、auto 看探测结果。
pub fn use_direct(mode: &str, direct: bool) -> bool {
    match mode {
        DIRECT => true,
        VPN => false,
        _ => direct,
    }
}

/// 这个地址发去哪里：直连发原地址，走 WebVPN 换成加密地址，没有加密地址就只能发原地址。
pub fn resolve_route(mode: &str, direct: bool, url: &str, vpn: Option<&str>) -> String {
    if use_direct(mode, direct) {
        url.to_string()
    } else {
        vpn.unwrap_or(url).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gzh-diag-ch-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn mode_defaults_to_auto() {
        let d = tmp_dir("mode");
        assert_eq!(mode_in(&d), "auto");
        std::fs::write(d.join("channel-mode.json"), "not json").unwrap();
        assert_eq!(mode_in(&d), "auto");
        std::fs::write(d.join("channel-mode.json"), r#"{"mode":"nope"}"#).unwrap();
        assert_eq!(mode_in(&d), "auto");
        std::fs::write(d.join("channel-mode.json"), r#"{"mode":"vpn"}"#).unwrap();
        assert_eq!(mode_in(&d), "vpn");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn set_writes_mode_with_600() {
        let d = tmp_dir("set");
        assert!(set_in(&d, "socks").is_err());
        assert_eq!(set_in(&d, DIRECT).unwrap(), "direct");
        assert_eq!(mode_in(&d), "direct");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.join("channel-mode.json")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn resolve_route_truth_table() {
        let url = "https://jwgl.gzhmu.edu.cn/x";
        let vpn = "https://webvpn.gzhmu.edu.cn/https/7772/x";
        let cases = [
            (AUTO, true, url),
            (AUTO, false, vpn),
            (DIRECT, true, url),
            (DIRECT, false, url),
            (VPN, true, vpn),
            (VPN, false, vpn),
        ];
        for (mode, direct, want) in cases {
            assert_eq!(resolve_route(mode, direct, url, Some(vpn)), want, "{mode}/{direct}");
        }
        assert_eq!(resolve_route(VPN, true, url, None), url);
    }
}