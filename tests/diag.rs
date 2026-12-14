//! 日志打码、版本比较、GitHub 发布解析、通道路由的对外接口测试。
//!
//! 只碰 `gzhmubox` 的 pub 接口与临时目录：不启动 Tauri、不联网、不改用户配置。

use gzhmubox::{channel, logs, update};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

const REPO: &str = "https://github.com/qzhengpyuan/gzhmubox";

/// 所有用例共用一个进程级根目录，各自开子目录，避免并行跑时撞同一个文件名。
fn tmp(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("gzh-diag-qa-{}", std::process::id()));
    let d = root.join(tag);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn done(d: &Path) {
    let _ = std::fs::remove_dir_all(d);
    let _ = std::fs::remove_dir(d.parent().unwrap_or(d));
}

// ---------- redact：凭证必须打掉，端口/时间戳/普通文本不许误伤 ----------

#[test]
fn redact_masks_password_family() {
    assert_eq!(logs::redact("password=abc123&user=x"), "password=***&user=x");
    assert_eq!(logs::redact("pwd=hunter2"), "pwd=***");
    assert_eq!(logs::redact("passwd=1qaz"), "passwd=***");
    assert_eq!(logs::redact("PASSWORD=Abc"), "PASSWORD=***");
}

#[test]
fn redact_masks_captcha_ticket_tgc_token_secret() {
    assert_eq!(logs::redact("captcha=9f2e"), "captcha=***");
    assert_eq!(logs::redact("ticket=ST-12345"), "ticket=***");
    assert_eq!(logs::redact("TGC=abc; path=/"), "TGC=***; path=/");
    assert_eq!(logs::redact("access_token=xyz"), "access_token=***");
    assert_eq!(logs::redact("secret=deadbeef"), "secret=***");
}

#[test]
fn redact_masks_query_param_code() {
    assert_eq!(logs::redact("https://jwgl/x?code=ab12&term=2026"), "https://jwgl/x?code=***&term=2026");
    // 只删到分号/空白/& 之前，后面的正常参数不能被牵连
    assert_eq!(logs::redact("code=ab12;term=2026"), "code=***;term=2026");
}

#[test]
fn redact_masks_student_id() {
    assert_eq!(logs::redact("学号 2024110001 登录"), "学号 20**** 登录");
    assert_eq!(logs::redact("20241234567"), "20****");
}

#[test]
fn redact_keeps_ports_and_timestamps() {
    assert_eq!(logs::redact("端口 8080 正常"), "端口 8080 正常");
    assert_eq!(logs::redact("弱网 2024 年"), "弱网 2024 年");
    let ts = "2026-12-15 01:20:03 I 启动";
    assert_eq!(logs::redact(ts), ts);
}

#[test]
fn redact_masks_whole_cookie_header() {
    assert_eq!(logs::redact("Cookie: JSESSIONID=abc; tgc=xyz"), "Cookie: ***");
    assert_eq!(logs::redact("cookie: a=b"), "Cookie: ***");
}

#[test]
fn redact_keeps_clean_text() {
    let s = "2026-12-15 01:20:03 I cmd_log_tail 3ms ok";
    assert_eq!(logs::redact(s), s);
    let u = "https://jwgl.gzhmu.edu.cn/api/grades?term=2026-2027-1";
    assert_eq!(logs::redact(u), u);
}

// ---------- compare_versions ----------

#[test]
fn compare_versions_minor_bump_is_greater() {
    assert_eq!(update::compare_versions("0.3.1", "0.4.0"), Ordering::Less);
    assert_eq!(update::compare_versions("0.4.0", "0.3.1"), Ordering::Greater);
}

#[test]
fn compare_versions_equal_ignores_v_prefix() {
    assert_eq!(update::compare_versions("0.4.0", "0.4.0"), Ordering::Equal);
    assert_eq!(update::compare_versions("v0.4.0", "0.4.0"), Ordering::Equal);
    assert_eq!(update::compare_versions("V0.4.0", "0.4.0"), Ordering::Equal);
    assert_eq!(update::compare_versions("0.4", "0.4.0"), Ordering::Equal);
}

#[test]
fn compare_versions_is_numeric_per_segment() {
    assert_eq!(update::compare_versions("0.10.0", "0.9.9"), Ordering::Greater);
    assert_eq!(update::compare_versions("1.0.0", "0.99.99"), Ordering::Greater);
    assert_eq!(update::compare_versions("0.0.2", "0.0.10"), Ordering::Less);
}

#[test]
fn compare_versions_ignores_prerelease_suffix() {
    assert_eq!(update::compare_versions("0.3.1-beta.1", "0.3.1"), Ordering::Equal);
    assert_eq!(update::compare_versions("0.4.0-rc1", "v0.4.0"), Ordering::Equal);
    assert_eq!(update::compare_versions("0.4.0+build7", "0.4.0"), Ordering::Equal);
    // 认不出的段一律当 0，不能 panic
    assert_eq!(update::compare_versions("a.b.c", "0.0.0"), Ordering::Equal);
}

// ---------- parse_release ----------

const SAMPLE: &str = r#"{
  "tag_name": "v0.4.0",
  "name": "v0.4.0",
  "html_url": "https://github.com/qzhengpyuan/gzhmubox/releases/tag/v0.4.0",
  "body": "1. 日志与诊断",
  "published_at": "2026-12-14T10:00:00Z"
}"#;

#[test]
fn parse_release_full_json() {
    let u = update::parse_release(SAMPLE, "0.3.1").unwrap();
    assert_eq!(u.current, "0.3.1");
    assert_eq!(u.latest, "0.4.0");
    assert!(u.has_update);
    assert_eq!(u.tag, "v0.4.0");
    assert_eq!(u.name, "v0.4.0");
    assert_eq!(u.page_url, REPO.to_string() + "/releases/tag/v0.4.0");
    assert_eq!(u.notes, "1. 日志与诊断");
    assert_eq!(u.published_at, "2026-12-14T10:00:00Z");
}

#[test]
fn parse_release_empty_body_has_no_notes() {
    let body = r#"{"tag_name":"v0.3.1","html_url":"https://x/y","body":""}"#;
    let u = update::parse_release(body, "0.3.1").unwrap();
    assert_eq!(u.notes, "");
    assert!(!u.has_update);
    assert_eq!(u.latest, "0.3.1");
}

#[test]
fn parse_release_missing_html_url_builds_default_page() {
    let u = update::parse_release(r#"{"tag_name":"v0.5.0"}"#, "0.3.1").unwrap();
    assert_eq!(u.page_url, REPO.to_string() + "/releases/tag/v0.5.0");
    assert_eq!(u.name, "v0.5.0");
    assert!(u.has_update);
    assert_eq!(u.published_at, "");
}

#[test]
fn parse_release_rejects_bad_json() {
    for body in ["", "{", "[]", "null", r#"{"tag_name":""}"#, r#"{"tag_name":"   "}"#] {
        assert!(update::parse_release(body, "0.3.1").is_err(), "不该接受：{body}");
    }
}

#[test]
fn parse_release_notes_cut_on_char_boundary() {
    let body = format!(r#"{{"tag_name":"v0.4.0","body":"{}"}}"#, "汉".repeat(2500));
    let u = update::parse_release(&body, "0.3.1").unwrap();
    assert_eq!(u.notes.chars().count(), 2000);
}

// ---------- use_direct / resolve_route ----------

#[test]
fn use_direct_truth_table_six_cells() {
    let cases = [
        (channel::AUTO, true, true),
        (channel::AUTO, false, false),
        (channel::DIRECT, true, true),
        (channel::DIRECT, false, true),
        (channel::VPN, true, false),
        (channel::VPN, false, false),
    ];
    for (mode, direct, want) in cases {
        assert_eq!(channel::use_direct(mode, direct), want, "{mode}/{direct}");
    }
    // 认不出的取值按自动处理
    assert_eq!(channel::use_direct("socks", true), true);
    assert_eq!(channel::use_direct("socks", false), false);
}

#[test]
fn resolve_route_on_campus_goes_direct() {
    let url = "https://jwgl.gzhmu.edu.cn/api/grades";
    let vpn = "https://webvpn.gzhmu.edu.cn/https/77726476706e69737468656265737421/grades";
    assert_eq!(channel::resolve_route(channel::AUTO, true, url, Some(vpn)), url);
    assert_eq!(channel::resolve_route(channel::DIRECT, true, url, Some(vpn)), url);
    assert_eq!(channel::resolve_route(channel::VPN, true, url, Some(vpn)), vpn);
}

#[test]
fn resolve_route_off_campus_uses_vpn() {
    let url = "https://jwgl.gzhmu.edu.cn/api/grades";
    let vpn = "https://webvpn.gzhmu.edu.cn/https/77726476706e69737468656265737421/grades";
    assert_eq!(channel::resolve_route(channel::AUTO, false, url, Some(vpn)), vpn);
    assert_eq!(channel::resolve_route(channel::VPN, false, url, Some(vpn)), vpn);
    assert_eq!(channel::resolve_route(channel::DIRECT, false, url, Some(vpn)), url);
    // 没有加密地址只能退回原地址
    assert_eq!(channel::resolve_route(channel::VPN, false, url, None), url);
}

// ---------- mode_in / set_in ----------

#[test]
fn mode_in_missing_file_is_auto() {
    let d = tmp("mode-missing");
    assert_eq!(channel::mode_in(&d), channel::AUTO);
    done(&d);
}

#[test]
fn mode_in_bad_json_is_auto() {
    let d = tmp("mode-bad");
    for bad in ["not json", "{}", r#"{"mode":"socks"}"#, r#"{"mode":1}"#, "[]"] {
        std::fs::write(d.join("channel-mode.json"), bad).unwrap();
        assert_eq!(channel::mode_in(&d), channel::AUTO, "不该接受：{bad}");
    }
    done(&d);
}

#[test]
fn set_in_roundtrips_all_modes() {
    let d = tmp("mode-set");
    for mode in channel::MODES {
        assert_eq!(channel::set_in(&d, mode).unwrap(), mode);
        assert_eq!(channel::mode_in(&d), mode);
        let text = std::fs::read_to_string(d.join("channel-mode.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["mode"], mode);
    }
    done(&d);
}

#[test]
fn set_in_rejects_unknown_mode() {
    let d = tmp("mode-reject");
    let e = channel::set_in(&d, "socks").unwrap_err();
    assert!(e.contains("通道取值不对"), "实际：{e}");
    assert!(!d.join("channel-mode.json").exists(), "非法取值不许落盘");
    assert!(channel::set_in(&d, "").unwrap_err().contains("通道取值不对"));
    done(&d);
}

#[test]
fn set_in_writes_600() {
    let d = tmp("mode-perm");
    channel::set_in(&d, channel::DIRECT).unwrap();
    #[cfg(all(unix, not(target_os = "android")))]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(d.join("channel-mode.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "通道设置里带着用户选择，不许同机别人可读");
    }
    #[cfg(any(not(unix), target_os = "android"))]
    {
        assert!(d.join("channel-mode.json").exists());
    }
    done(&d);
}

#[test]
fn set_in_creates_missing_dir() {
    let root = std::env::temp_dir().join(format!("gzh-diag-qa-{}", std::process::id()));
    let d = root.join("mode-nested").join("inner");
    let _ = std::fs::remove_dir_all(root.join("mode-nested"));
    assert!(!d.exists());
    assert_eq!(channel::set_in(&d, channel::VPN).unwrap(), channel::VPN);
    assert_eq!(channel::mode_in(&d), channel::VPN);
    let _ = std::fs::remove_dir_all(root.join("mode-nested"));
}
