//! 宿舍电费（学校一卡通平台的「常工控电」，入口在微信小程序里）。
//!
//! 数据源是 tsm.gzhmu.edu.cn/wechat（新开普一卡通的微信 H5 后端）。
//! 它不给网页版登录，会话只能由微信 OAuth 建；这里复用本机微信小程序进程里
//! 已经登录的 JSESSIONID：从 WeChatAppEx 的内存里扫出来，再用它调查询接口。
//!
//! 会话是服务器端的，只要一直有请求就不会过期；拿不到就说明微信那边也没登录。

use std::fs;

use serde::{Deserialize, Serialize};

use crate::http;

pub const API: &str = "https://tsm.gzhmu.edu.cn/wechat";
pub const AID: &str = "0030000000002502";
const UA: &str = "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Mobile Safari/537.36 MicroMessenger/8.0.50";

/// 查哪一间宿舍。楼栋与房间由用户首次进入时选择并保存。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Config {
    pub area: String,
    pub areaname: String,
    pub building: String,
    pub buildingid: String,
    pub room: String,
    /// 学号（只用于显示与核对，查询本身靠微信会话）
    #[serde(default)]
    pub sno: String,
    /// 余额低于这个数（元）就标红提醒
    #[serde(default = "default_low")]
    pub low_threshold: f64,
}

fn default_low() -> f64 {
    10.0
}

impl Default for Config {
    fn default() -> Self {
        Self {
            area: "1".into(),
            areaname: "番禺校区".into(),
            building: String::new(),
            buildingid: String::new(),
            room: String::new(),
            sno: String::new(),
            low_threshold: default_low(),
        }
    }
}

/// 一次查询的结果。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Snapshot {
    /// 余额（元）
    pub balance: f64,
    /// 服务器原话，例如「当前剩余水/电费余额：35.74」
    pub message: String,
    /// 查询时间（本地，RFC3339）
    pub at: String,
    /// 这次是用了缓存的会话还是刚从微信内存里取的
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SavedSession {
    pub jsession: String,
    pub saved_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DayPoint {
    pub date: String,
    pub balance: f64,
}

fn session_file() -> std::path::PathBuf {
    crate::paths::file("power-session.json")
}

fn config_file() -> std::path::PathBuf {
    crate::paths::file("power.json")
}

fn history_file() -> std::path::PathBuf {
    crate::paths::file("power-history.json")
}

pub fn load_config() -> Config {
    fs::read_to_string(config_file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_config(c: &Config) -> Result<(), String> {
    let t = serde_json::to_string_pretty(c).map_err(|e| e.to_string())?;
    fs::write(config_file(), t).map_err(|e| format!("写配置失败：{e}"))
}

pub fn load_history() -> Vec<DayPoint> {
    fs::read_to_string(history_file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn append_history(balance: f64) -> Vec<DayPoint> {
    let mut h = load_history();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    if let Some(last) = h.last_mut() {
        if last.date == today {
            last.balance = balance;
            let _ = fs::write(history_file(), serde_json::to_string(&h).unwrap_or_default());
            return h;
        }
    }
    h.push(DayPoint {
        date: today,
        balance,
    });
    if h.len() > 400 {
        let drop = h.len() - 400;
        h.drain(0..drop);
    }
    let _ = fs::write(history_file(), serde_json::to_string(&h).unwrap_or_default());
    h
}

fn client() -> reqwest::blocking::Client {
    http::blocking()
        // 校内站点一律直连：FlClash 一开，代理变量会让内网请求「连接被拒绝」
        .no_proxy()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(UA)
        .build()
        .unwrap_or_default()
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn post(session: &str, path: &str, form: Vec<(&str, String)>) -> Result<String, String> {
    let body = form
        .iter()
        .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
        .collect::<Vec<_>>()
        .join("&");
    let r = client()
        .post(format!("{API}{path}"))
        .header("Cookie", format!("JSESSIONID={session}"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .map_err(|e| format!("请求电费接口失败：{e}"))?;
    let status = r.status();
    let text = r.text().map_err(|e| format!("读取电费响应失败：{e}"))?;
    if !status.is_success() {
        return Err(format!("电费接口返回 HTTP {status}"));
    }
    Ok(text)
}

fn area_json(c: &Config) -> String {
    format!(r#"{{"area":"{}","areaname":"{}"}}"#, c.area, c.areaname)
}

fn building_json(c: &Config) -> String {
    format!(r#"{{"building":"{}","buildingid":"{}"}}"#, c.building, c.buildingid)
}

fn room_json(c: &Config) -> String {
    format!(r#"{{"room":"","roomid":"{}"}}"#, c.room)
}

/// 用给定会话查一次余额。
pub fn query(c: &Config, session: &str) -> Result<Snapshot, String> {
    let text = post(
        session,
        "/basicQuery/queryElecRoomInfo.html",
        vec![
            ("aid", AID.to_string()),
            ("area", area_json(c)),
            ("building", building_json(c)),
            ("floor", r#"{"floorid":"","floor":""}"#.to_string()),
            ("room", room_json(c)),
        ],
    )?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("电费接口返回的不是 JSON：{text}"))?;
    let retcode = v["retcode"].as_str().unwrap_or("");
    let errmsg = v["errmsg"].as_str().unwrap_or("").to_string();
    if retcode != "0" {
        return Err(format!("{errmsg}（retcode={retcode}）"));
    }
    let mut balance = v["bal"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(f64::NAN);
    if balance.is_nan() {
        balance = extract_money(&errmsg).ok_or_else(|| format!("读不出余额：{errmsg}"))?;
    }
    Ok(Snapshot {
        balance,
        message: errmsg,
        at: chrono::Local::now().to_rfc3339(),
        source: String::new(),
    })
}

/// 从「当前剩余水/电费余额：35.74」里抠出数字。
fn extract_money(s: &str) -> Option<f64> {
    let (i, w) = match s.find('：') {
        Some(i) => (i, '：'.len_utf8()),
        None => (s.find(':')?, 1),
    };
    let tail = &s[i + w..];
    let num: String = tail
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    num.parse().ok()
}

/// 会话还能不能用（用最便宜的查询接口探一下）。
/// 服务器偶尔会抖一下（2026-12-03 01:29 那次连报两次 91001，五分钟后自己好了），
/// 所以判死之前隔半秒再试一次，免得把好好的会话当成过期。
pub fn session_alive(session: &str) -> bool {
    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        match post(
            session,
            "/basicQuery/queryApplist.html",
            vec![("apptype", "elec".into())],
        ) {
            Ok(t) if t.contains("\"retcode\":\"0\"") => return true,
            // 明确说会话过期，重试也没用
            Ok(t) if t.contains("91001") => return false,
            _ => continue,
        }
    }
    false
}

/// 从微信小程序进程的内存里扫出当前登录的 JSESSIONID。
/// 先扫出候选串，再逐个拿查询接口验一次，取第一个能用的。
pub fn harvest_session() -> Option<String> {
    for s in plat::candidate_sessions() {
        if session_alive(&s) {
            return Some(s);
        }
    }
    None
}

/// 平台差异都在这里：Linux 读 /proc/<pid>/mem，Windows 用 ReadProcessMemory。
#[cfg(target_os = "linux")]
use scan_linux as plat;
#[cfg(all(windows, target_pointer_width = "64"))]
use scan_win as plat;
#[cfg(target_os = "android")]
use scan_android as plat;
#[cfg(not(any(target_os = "linux", target_os = "android", all(windows, target_pointer_width = "64"))))]
use scan_none as plat;

#[cfg(any(target_os = "android", test))]
fn valid_jsession(v: &str) -> bool {
    v.len() == 32 && v.chars().all(|ch| ch.is_ascii_hexdigit())
}

#[cfg(any(target_os = "android", test))]
fn sessions_from_cookie_db(path: &std::path::Path, host: &str) -> Vec<String> {
    let conn = match rusqlite::Connection::open(path) {
        Ok(c) => c,
        Err(e) => {
            crate::logs::warn("power_root", format!("打开 {} 失败：{e}", path.display()));
            return Vec::new();
        }
    };
    let mut stmt = match conn.prepare(
        "SELECT name, value FROM cookies WHERE host_key = ?1 OR host_key = ?2 OR host_key LIKE ?3",
    ) {
        Ok(s) => s,
        Err(e) => {
            crate::logs::warn("power_root", format!("查询 {} 失败：{e}", path.display()));
            return Vec::new();
        }
    };
    let rows = match stmt.query_map(
        rusqlite::params![host, format!(".{host}"), format!("%{host}")],
        |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)),
    ) {
        Ok(r) => r,
        Err(e) => {
            crate::logs::warn("power_root", format!("取行 {} 失败：{e}", path.display()));
            return Vec::new();
        }
    };
    let mut out: Vec<String> = Vec::new();
    for row in rows.flatten() {
        let (Some(name), Some(value)) = row else { continue };
        if name == "JSESSIONID" && valid_jsession(&value) && !out.iter().any(|x| x == &value) {
            out.push(value);
        }
    }
    out
}

#[cfg(target_os = "linux")]
mod scan_linux {
    use std::fs;
    use std::io::{Read, Seek, SeekFrom};

    fn proc_pids() -> Vec<u32> {
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir("/proc") {
            for e in rd.flatten() {
                if let Some(name) = e.file_name().to_str() {
                    if let Ok(pid) = name.parse::<u32>() {
                        out.push(pid);
                    }
                }
            }
        }
        out
    }

    pub fn wechat_running() -> bool {
        proc_pids().into_iter().any(|pid| {
            fs::read_to_string(format!("/proc/{pid}/comm"))
                .map(|c| c.trim() == "WeChatAppEx")
                .unwrap_or(false)
        })
    }

    pub fn candidate_sessions() -> Vec<String> {
        let re = match regex::bytes::Regex::new(r"JSESSIONID[=:]\s*([0-9A-Fa-f]{32})") {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        let mut seen: Vec<String> = Vec::new();
        for pid in proc_pids() {
            let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
            if comm.trim() != "WeChatAppEx" {
                continue;
            }
            let maps = match fs::read_to_string(format!("/proc/{pid}/maps")) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let mut mem = match fs::File::open(format!("/proc/{pid}/mem")) {
                Ok(f) => f,
                Err(_) => continue,
            };
            for line in maps.lines() {
                let mut it = line.split_whitespace();
                let range = match it.next() { Some(r) => r, None => continue };
                let perms = match it.next() { Some(p) => p, None => continue };
                if !perms.starts_with('r') {
                    continue;
                }
                // 只扫匿名内存与堆；文件映射里不会有这个 cookie
                let path = it.nth(3).unwrap_or("");
                if !path.is_empty() && !path.starts_with('[') {
                    continue;
                }
                let (a, b) = match range.split_once('-') {
                    Some((a, b)) => (a, b),
                    None => continue,
                };
                let (start, end) = match (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) {
                    (Ok(x), Ok(y)) if y > x && y - x < 512 * 1024 * 1024 => (x, y),
                    _ => continue,
                };
                let mut off = start;
                while off < end {
                    let len = ((end - off).min(8 * 1024 * 1024)) as usize;
                    let mut buf = vec![0u8; len];
                    if mem.seek(SeekFrom::Start(off)).is_err() {
                        break;
                    }
                    let n = mem.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.truncate(n);
                    for cap in re.captures_iter(&buf) {
                        if let Some(m) = cap.get(1) {
                            let str_ = String::from_utf8_lossy(m.as_bytes()).to_string();
                            if !seen.contains(&str_) {
                                seen.push(str_);
                            }
                        }
                    }
                    off += len as u64;
                }
            }
        }
        seen
    }
}

/// Windows：WeChatAppEx.exe 里存着同一条 JSESSIONID，用 ReadProcessMemory 扫。
/// 只实现了 64 位（Windows 版 Tauri 打包默认就是 x64）。
#[cfg(all(windows, target_pointer_width = "64"))]
mod scan_win {
    use std::ffi::c_void;

    // 为了一个平台不拖新依赖，直接声明 kernel32 的这几个函数
    type Handle = isize;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    struct MemoryBasicInformation {
        base_address: usize,
        allocation_base: usize,
        allocation_protect: u32,
        partition_id: u16,
        region_size: usize,
        state: u32,
        protect: u32,
        region_type: u32,
    }

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_VM_READ: u32 = 0x0010;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_GUARD: u32 = 0x100;
    const PAGE_NOACCESS: u32 = 0x01;
    const INVALID_HANDLE_VALUE: Handle = -1;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
        fn Process32FirstW(snap: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snap: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(h: Handle) -> i32;
        fn ReadProcessMemory(
            h: Handle,
            base: *const c_void,
            buf: *mut c_void,
            size: usize,
            read: *mut usize,
        ) -> i32;
        fn VirtualQueryEx(
            h: Handle,
            addr: *const c_void,
            info: *mut MemoryBasicInformation,
            len: usize,
        ) -> usize;
    }

    /// 进程名小写后以 prefix 开头的进程号
    fn pids_of(prefix: &str) -> Vec<u32> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap == 0 {
                return out;
            }
            let mut entry: ProcessEntry32W = std::mem::zeroed();
            entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let end = entry
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.sz_exe_file.len());
                    let name = String::from_utf16_lossy(&entry.sz_exe_file[..end]).to_ascii_lowercase();
                    if name.starts_with(prefix) {
                        out.push(entry.th32_process_id);
                    }
                    entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        out
    }

    pub fn wechat_running() -> bool {
        !pids_of("wechatapp").is_empty()
    }

    pub fn candidate_sessions() -> Vec<String> {
        let re = match regex::bytes::Regex::new(r"JSESSIONID[=:]\s*([0-9A-Fa-f]{32})") {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        let mut seen: Vec<String> = Vec::new();
        for pid in pids_of("wechatapp") {
            let h = unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, 0, pid) };
            if h == 0 || h == INVALID_HANDLE_VALUE {
                continue;
            }
            let mut addr: usize = 0;
            loop {
                let mut info: MemoryBasicInformation = unsafe { std::mem::zeroed() };
                let got = unsafe {
                    VirtualQueryEx(
                        h,
                        addr as *const c_void,
                        &mut info,
                        std::mem::size_of::<MemoryBasicInformation>(),
                    )
                };
                if got == 0 || info.region_size == 0 {
                    break;
                }
                let readable = info.state == MEM_COMMIT
                    && (info.protect & (PAGE_GUARD | PAGE_NOACCESS)) == 0;
                // 太大的一段（比如整块堆保留区）跳过，免得扫几分钟
                if readable && info.region_size < 512 * 1024 * 1024 {
                    let end = info.base_address.saturating_add(info.region_size);
                    let mut off = info.base_address;
                    while off < end {
                        let len = (end - off).min(8 * 1024 * 1024);
                        let mut buf = vec![0u8; len];
                        let mut read: usize = 0;
                        let ok = unsafe {
                            ReadProcessMemory(
                                h,
                                off as *const c_void,
                                buf.as_mut_ptr() as *mut c_void,
                                len,
                                &mut read,
                            )
                        };
                        if ok == 0 || read == 0 {
                            break;
                        }
                        buf.truncate(read);
                        for cap in re.captures_iter(&buf) {
                            if let Some(m) = cap.get(1) {
                                let str_ = String::from_utf8_lossy(m.as_bytes()).to_string();
                                if !seen.contains(&str_) {
                                    seen.push(str_);
                                }
                            }
                        }
                        off += len;
                    }
                }
                match info.base_address.checked_add(info.region_size) {
                    Some(next) if next > addr => addr = next,
                    _ => break,
                }
            }
            unsafe { CloseHandle(h); }
        }
        seen
    }
}

#[cfg(target_os = "android")]
mod scan_android {
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    const BASE: &str = "http://127.0.0.1:8088";
    const WECHAT_DATA: &str = "/data/data/com.tencent.mm";
    static ROOT_OK: AtomicBool = AtomicBool::new(false);
    static ROOT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn http_get(url: &str) -> Option<String> {
        let client = crate::http::blocking()
            .no_proxy()
            .timeout(Duration::from_millis(1500))
            .build()
            .ok()?;
        let resp = client.get(url).send().ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.text().ok()
    }

    fn sh_quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\\''"))
    }

    fn su_bin() -> &'static Path {
        for p in ["/system/bin/su", "/system/xbin/su"] {
            let path = Path::new(p);
            if path.exists() {
                return path;
            }
        }
        Path::new("su")
    }

    fn root_shell(script: &str, timeout: Duration) -> Option<std::process::Output> {
        let su = su_bin();
        let mut child = match Command::new(su)
            // app 的挂载命名空间看不到微信数据，必须用 -M 进全局命名空间
            .arg("-M")
            .arg("-c")
            .arg(script)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                crate::logs::warn("power_root", format!("启动 su 失败（{}）：{e}", su.display()));
                return None;
            }
        };
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    let out = child.wait_with_output().ok();
                    if let Some(o) = &out {
                        if !o.status.success() || !o.stderr.is_empty() {
                            crate::logs::warn(
                                "power_root",
                                format!(
                                    "su 退出 {:?} stderr={}",
                                    o.status.code(),
                                    trim_log(&String::from_utf8_lossy(&o.stderr)),
                                ),
                            );
                        }
                    }
                    return out;
                }
                Ok(None) => {
                    if start.elapsed() >= timeout {
                        let _ = child.kill();
                        let _ = child.wait();
                        crate::logs::warn("power_root", format!("su 超时 {}ms", timeout.as_millis()));
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }

    fn root_cookie_sessions() -> Vec<String> {
        let _guard = ROOT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = crate::paths::data_dir().join("power-cookies");
        let q = sh_quote(&dir.to_string_lossy());
        // root 建的副本属主是 root、还丢了 app 的 MCS 类别；不改回 app 的属主和 context，app 读不到也删不掉
        let script = format!(
            "D={q}; rm -rf \"$D\"; mkdir -p \"$D\" && chmod 777 \"$D\" || exit 1; i=0; \
             for f in {WECHAT_DATA}/app_xweb_data/*/Cookies {WECHAT_DATA}/app_xweb_data/Cookies \
                      {WECHAT_DATA}/app_webview_com_tencent_mm/*/Cookies {WECHAT_DATA}/app_webview_com_tencent_mm/Cookies; do \
               [ -f \"$f\" ] || continue; \
               cp \"$f\" \"$D/db$i\" 2>/dev/null || continue; \
               cp \"$f-wal\" \"$D/db$i-wal\" 2>/dev/null || true; \
               cp \"$f-shm\" \"$D/db$i-shm\" 2>/dev/null || true; \
               chmod 666 \"$D/db$i\" \"$D/db$i-wal\" \"$D/db$i-shm\" 2>/dev/null || true; \
               i=$((i+1)); \
             done; \
             uid=$(stat -c %u \"$(dirname \"$D\")\" 2>/dev/null); [ -n \"$uid\" ] && chown -R \"$uid:$uid\" \"$D\" 2>/dev/null || true; ctx=$(stat -c %C \"$(dirname \"$D\")\" 2>/dev/null); \
             [ -n \"$ctx\" ] && chcon -R \"$ctx\" \"$D\" 2>/dev/null || true; \
             echo \"__OK__$i\""
        );
        let Some(out) = root_shell(&script, Duration::from_secs(10)) else {
            crate::logs::warn("power_root", "root 读取失败，无输出");
            let _ = std::fs::remove_dir_all(&dir);
            return Vec::new();
        };
        let stdout = String::from_utf8_lossy(&out.stdout);
        if !stdout.contains("__OK__") {
            crate::logs::warn("power_root", format!("root 输出无 __OK__：{}", trim_log(&stdout)));
            let _ = std::fs::remove_dir_all(&dir);
            return Vec::new();
        }
        ROOT_OK.store(true, Ordering::Relaxed);
        let mut files: Vec<_> = match std::fs::read_dir(&dir) {
            Ok(rd) => rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("db") && !n.ends_with("-wal") && !n.ends_with("-shm"))
                        .unwrap_or(false)
                })
                .collect(),
            Err(e) => {
                crate::logs::warn("power_root", format!("读目录失败：{e:?}"));
                Vec::new()
            }
        };
        files.sort();
        let mut out: Vec<String> = Vec::new();
        for f in &files {
            for s in super::sessions_from_cookie_db(f, "tsm.gzhmu.edu.cn") {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        if files.is_empty() {
            crate::logs::warn("power_root", "root 没复制到微信 Cookie 库");
        } else if out.is_empty() {
            crate::logs::warn("power_root", "微信 Cookie 库里没有可用的会话");
        } else {
            crate::logs::info("power_root", format!("从微信 Cookie 读到 {} 条会话", out.len()));
        }
        out
    }

    fn trim_log(s: &str) -> String {
        let one = s.replace(['\r', '\n'], " ");
        let cut: String = one.chars().take(200).collect();
        cut
    }

    fn root_wechat_running() -> bool {
        if !ROOT_OK.load(Ordering::Relaxed) {
            return false;
        }
        let script = "p=$(pidof com.tencent.mm 2>/dev/null); if [ -z \"$p\" ]; then p=$(ps -A 2>/dev/null | grep -m1 'com.tencent.mm' | awk '{print $2}'); fi; echo \"__OK__$p\"";
        let Some(out) = root_shell(script, Duration::from_secs(2)) else {
            return false;
        };
        let s = String::from_utf8_lossy(&out.stdout);
        s.split_once("__OK__")
            .map(|(_, rest)| !rest.trim().is_empty())
            .unwrap_or(false)
    }

    pub fn wechat_running() -> bool {
        http_get(&format!("{BASE}/whoami")).is_some() || root_wechat_running()
    }

    pub fn candidate_sessions() -> Vec<String> {
        let mut out = root_cookie_sessions();
        let Some(text) = http_get(&format!("{BASE}/cookies?host=tsm.gzhmu.edu.cn")) else {
            return out;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return out;
        };
        for c in v["cookies"].as_array().into_iter().flatten() {
            if c["name"].as_str() != Some("JSESSIONID") {
                continue;
            }
            let Some(val) = c["value"].as_str() else {
                continue;
            };
            if super::valid_jsession(val) && !out.iter().any(|x| x.as_str() == val) {
                out.push(val.to_string());
            }
        }
        out
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", all(windows, target_pointer_width = "64"))))]
mod scan_none {
    pub fn wechat_running() -> bool {
        false
    }

    pub fn candidate_sessions() -> Vec<String> {
        Vec::new()
    }
}

fn save_session(session: &str) {
    let s = SavedSession {
        jsession: session.to_string(),
        saved_at: chrono::Local::now().to_rfc3339(),
    };
    let path = session_file();
    let _ = fs::write(&path, serde_json::to_string(&s).unwrap_or_default());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
}

fn session_saved_at() -> String {
    fs::read_to_string(session_file())
        .ok()
        .and_then(|t| serde_json::from_str::<SavedSession>(&t).ok())
        .map(|s| s.saved_at)
        .unwrap_or_default()
}

fn load_session() -> Option<String> {
    fs::read_to_string(session_file())
        .ok()
        .and_then(|t| serde_json::from_str::<SavedSession>(&t).ok())
        .map(|s| s.jsession)
        .filter(|s| !s.is_empty())
}

/// 一栋楼。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Building {
    pub building: String,
    pub buildingid: String,
}

/// 一卡通信息。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CardInfo {
    pub name: String,
    pub sno: String,
    pub cardno: String,
    /// 卡余额（元）
    pub balance: f64,
    /// 卡名，接口原话，如「正式卡」
    #[serde(default)]
    pub cardname: String,
    /// 有效期，接口原样 YYYYMMDD
    #[serde(default)]
    pub expdate: String,
    /// 挂失标志原值（0 未挂失 / 1 已挂失，按接口语义原样透出）
    #[serde(default)]
    pub lostflag: String,
    /// 冻结标志原值（0 正常 / 1 已冻结）
    #[serde(default)]
    pub freezeflag: String,
    /// 账户状态原值
    #[serde(default)]
    pub acc_status: String,
}

/// 微信是否可用：桌面上看 WeChatAppEx 进程，手机上优先 root 读 Cookie，回退 wxcode。
pub fn wechat_running() -> bool {
    plat::wechat_running()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SessionStatus {
    /// 微信进程在不在
    pub wechat: bool,
    /// 缓存里有会话
    pub cached: bool,
    /// 缓存会话现在还能用（会真发一次请求验证）
    pub alive: bool,
    /// 会话末 8 位，便于核对
    pub tail: String,
    pub saved_at: String,
    /// 这次操作顺带的说明（比如微信没开但沿用了旧会话）
    #[serde(default)]
    pub note: String,
}

pub fn session_status() -> SessionStatus {
    let cached = load_session();
    let alive = cached.as_deref().map(session_alive).unwrap_or(false);
    SessionStatus {
        wechat: wechat_running(),
        cached: cached.is_some(),
        alive,
        tail: cached
            .as_deref()
            .map(|s| s.chars().rev().take(8).collect::<String>().chars().rev().collect())
            .unwrap_or_default(),
        saved_at: session_saved_at(),
        note: String::new(),
    }
}

/// 强制从微信进程内存里重新取一次会话，验证可用后存盘。
pub fn connect() -> Result<SessionStatus, String> {
    let s = match harvest_session() {
        Some(s) => s,
        None => {
            // 微信没开（或没打开过小程序）时，只要存着的那条还能用就继续用
            if let Some(old) = load_session() {
                if session_alive(&old) {
                    let mut st = session_status();
                    st.note = "微信没在运行，沿用上次的会话".into();
                    return Ok(st);
                }
            }
            return Err(if wechat_running() {
                if cfg!(target_os = "android") {
                    "微信在运行，但还没读到会话。先在微信里打开「广州医科大电子校园卡」小程序看一眼电费，等约半分钟再点连接。".into()
                } else {
                    "微信在运行，但内存里没找到这条会话。请先在微信里打开「广州医科大电子校园卡」小程序，点进电费页面看一眼，再回来点连接。".into()
                }
            } else if cfg!(target_os = "android") {
                "没读到微信会话。确认微信正在运行并已打开过电子校园卡小程序；已 root 的设备首次请允许 gzhmubox 的 root 请求，或安装并启用 wxcode 模块。".into()
            } else {
                "没检测到微信进程。先打开微信，进入「广州医科大电子校园卡」小程序，打开一次校园卡或电费页面，再回来点连接。".into()
            });
        }
    };
    if !session_alive(&s) {
        return Err("取到的会话已经过期。请在微信里重新打开一次小程序电费页，再点连接。".into());
    }
    save_session(&s);
    Ok(session_status())
}

/// 拿一个能用的会话：先试存盘的，不行再从微信内存里抓。
fn ensure_session() -> Result<String, String> {
    if let Some(s) = load_session() {
        if session_alive(&s) {
            return Ok(s);
        }
    }
    match harvest_session() {
        Some(s) => {
            save_session(&s);
            Ok(s)
        }
        None => Err(if cfg!(target_os = "android") {
            "没找到可用的微信会话。先在微信里打开「广州医科大电子校园卡」看一眼电费，等约半分钟再点刷新；已 root 的设备请允许 root 请求（或启用 wxcode）。".into()
        } else {
            "没找到可用的微信会话。请在微信里打开「广州医科大电子校园卡」看一眼电费，再点刷新。".into()
        }),
    }
}

/// 某个校区的楼栋清单。
pub fn buildings(area: &str, areaname: &str) -> Result<Vec<Building>, String> {
    let s = ensure_session()?;
    let text = post(
        &s,
        "/basicQuery/queryElecBuilding.html",
        vec![
            ("aid", AID.to_string()),
            (
                "area",
                format!(r#"{{"area":"{area}","areaname":"{areaname}"}}"#),
            ),
        ],
    )?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("楼栋接口返回的不是 JSON：{text}"))?;
    if v["retcode"].as_str() != Some("0") {
        return Err(v["errmsg"].as_str().unwrap_or("查楼栋失败").to_string());
    }
    Ok(v["buildingtab"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|b| Building {
                    building: b["building"].as_str().unwrap_or("").to_string(),
                    buildingid: b["buildingid"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default())
}

/// 一卡通余额与身份信息。
pub fn card_info() -> Result<CardInfo, String> {
    let s = ensure_session()?;
    let text = post(&s, "/basicQuery/getCardInfo.html", vec![("aid", AID.to_string())])?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("一卡通接口返回的不是 JSON：{text}"))?;
    if v["retcode"].as_str() != Some("0") {
        return Err(v["errmsg"].as_str().unwrap_or("查一卡通失败").to_string());
    }
    let c = &v["card"][0];
    let fen = c["db_balance"].as_str().and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
    let raw = |k: &str| c[k].as_str().unwrap_or("").to_string();
    Ok(CardInfo {
        name: raw("name"),
        sno: raw("sno"),
        cardno: raw("yktno"),
        balance: fen / 100.0,
        cardname: raw("cardname"),
        expdate: raw("expdate"),
        lostflag: raw("lostflag"),
        freezeflag: raw("freezeflag"),
        acc_status: raw("acc_status"),
    })
}

/// 城市热点网络账号对应的缴费应用。
pub const NET_AID: &str = "0030000000000301";

// ---------- 与 H5 一致的密码加密（CryptoJS AES + OpenSSL 兼容格式） ----------
//
// common.js 里 encryptData 用 CryptoJS.AES.encrypt(data, "synjones@1234567")，
// 即 OpenSSL 的 Salted__ 格式：随机 8 字节盐，EVP_BytesToKey(MD5) 派生 key/iv，
// AES-256-CBC + PKCS7，最后 base64。

fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20,
        5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6,
        10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut msg = data.to_vec();
    let bitlen = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) =
        (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in msg.chunks(64) {
        let mut m = [0u32; 16];
        for (i, w) in chunk.chunks(4).enumerate() {
            m[i] = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            b = b.wrapping_add(
                a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]).rotate_left(S[i]),
            );
            a = tmp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

fn evp_bytes_to_key(pass: &[u8], salt: &[u8]) -> ([u8; 32], [u8; 16]) {
    let mut d = Vec::new();
    let mut prev: Vec<u8> = Vec::new();
    while d.len() < 48 {
        let mut input = prev.clone();
        input.extend_from_slice(pass);
        input.extend_from_slice(salt);
        prev = md5(&input).to_vec();
        d.extend_from_slice(&prev);
    }
    let mut key = [0u8; 32];
    let mut iv = [0u8; 16];
    key.copy_from_slice(&d[0..32]);
    iv.copy_from_slice(&d[32..48]);
    (key, iv)
}

/// 按 CryptoJS 默认参数加密一段文字（用于密码字段）。
pub fn encrypt_data(text: &str) -> String {
    use aes::cipher::{BlockEncrypt, KeyInit};
    use base64::Engine;
    use rand::RngCore;

    let mut salt = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut salt);
    let (key, iv) = evp_bytes_to_key(b"synjones@1234567", &salt);
    let cipher = aes::Aes256::new_from_slice(&key).expect("AES-256 key");

    let mut data = text.as_bytes().to_vec();
    let pad = 16 - data.len() % 16;
    data.extend(std::iter::repeat(pad as u8).take(pad));

    let mut prev = iv;
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        let mut block = [0u8; 16];
        for i in 0..16 {
            block[i] = chunk[i] ^ prev[i];
        }
        let mut ga = aes::cipher::generic_array::GenericArray::clone_from_slice(&block);
        cipher.encrypt_block(&mut ga);
        prev.copy_from_slice(&ga);
        out.extend_from_slice(&ga);
    }
    let mut buf = b"Salted__".to_vec();
    buf.extend_from_slice(&salt);
    buf.extend_from_slice(&out);
    base64::engine::general_purpose::STANDARD.encode(buf)
}

// ---------- 网费 ----------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct NetInfo {
    /// 缴费账号（学号）
    pub account: String,
    /// 余额（元）
    pub balance: f64,
    /// 计费时长（服务器原值）
    pub duration: String,
    pub start: String,
    pub status_time: String,
    pub message: String,
}

pub fn net_info(payacc: &str) -> Result<NetInfo, String> {
    let s = ensure_session()?;
    let text = post(
        &s,
        "/basicQuery/queryNetInfo.html",
        vec![
            ("aid", NET_AID.to_string()),
            ("payacc", payacc.to_string()),
        ],
    )?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("网费接口返回的不是 JSON：{text}"))?;
    if v["retcode"].as_str() != Some("0") {
        return Err(v["errmsg"].as_str().unwrap_or("查网费失败").to_string());
    }
    let n = &v["netacc"];
    let fen = n["bal"].as_str().and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
    Ok(NetInfo {
        account: payacc.to_string(),
        balance: fen / 100.0,
        duration: n["duration"].as_str().unwrap_or("").to_string(),
        start: n["starttime"].as_str().unwrap_or("").to_string(),
        status_time: n["statustime"].as_str().unwrap_or("").to_string(),
        message: v["errmsg"].as_str().unwrap_or("").to_string(),
    })
}

// ---------- 账单 ----------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Bill {
    pub time: String,
    pub name: String,
    /// 金额（元），支出为负
    pub amount: f64,
    /// 交易后卡余额（元）
    pub balance: f64,
    pub remark: String,
}

pub fn bills(start: &str, end: &str, page: u32, size: u32) -> Result<Vec<Bill>, String> {
    let s = ensure_session()?;
    let text = post(
        &s,
        "/basicQuery/queryHisTotal.html",
        vec![
            ("curpage", page.to_string()),
            ("pagesize", size.to_string()),
            ("acctype", "###".to_string()),
            ("query_start", start.to_string()),
            ("query_end", end.to_string()),
        ],
    )?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("账单接口返回的不是 JSON：{text}"))?;
    if v["retcode"].as_str() != Some("0") {
        return Err(v["errmsg"].as_str().unwrap_or("查账单失败").to_string());
    }
    Ok(v["total"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|b| {
                    let fen = b["sign_tranamt"]
                        .as_str()
                        .and_then(|x| x.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let bal = b["cardbal"]
                        .as_str()
                        .and_then(|x| x.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    Bill {
                        time: b["occtime"].as_str().unwrap_or("").to_string(),
                        name: b["tranname"].as_str().unwrap_or("").to_string(),
                        amount: fen / 100.0,
                        balance: bal / 100.0,
                        remark: b["remark"].as_str().unwrap_or("").to_string(),
                    }
                })
                .collect()
        })
        .unwrap_or_default())
}

// ---------- 月度消费汇总 ----------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MonthStat {
    pub month: String,
    pub count: u32,
    /// 元，支出为负
    pub amount: f64,
}

pub fn month_stat(month: &str) -> Result<MonthStat, String> {
    let s = ensure_session()?;
    let text = post(
        &s,
        "/basicQuery/queryGdcMonthStat.html",
        vec![("acctype", String::new()), ("month", month.to_string())],
    )?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("月统计接口返回的不是 JSON：{text}"))?;
    if v["retcode"].as_str() != Some("0") {
        return Err(v["errmsg"].as_str().unwrap_or("查月统计失败").to_string());
    }
    let row = &v["consume"][0];
    let fen = row["tranamt"]
        .as_str()
        .and_then(|x| x.parse::<f64>().ok())
        .unwrap_or(0.0);
    let cnt = row["trancount"]
        .as_str()
        .and_then(|x| x.parse::<u32>().ok())
        .unwrap_or(0);
    Ok(MonthStat { month: month.to_string(), count: cnt, amount: fen / 100.0 })
}

// ---------- 身份信息 ----------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Identity {
    pub name: String,
    pub sno: String,
    pub dept: String,
    pub phone: String,
    pub sex: String,
}

pub fn identity() -> Result<Identity, String> {
    let s = ensure_session()?;
    let text = post(&s, "/basicQuery/getIdInfo.html", vec![])?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("身份接口返回的不是 JSON：{text}"))?;
    if v["retcode"].as_str() != Some("0") {
        return Err(v["errmsg"].as_str().unwrap_or("查身份信息失败").to_string());
    }
    let i = &v["idinfo"][0];
    Ok(Identity {
        name: i["name"].as_str().unwrap_or("").to_string(),
        sno: i["sno"].as_str().unwrap_or("").to_string(),
        dept: i["deptname"].as_str().unwrap_or("").to_string(),
        phone: i["phone"].as_str().unwrap_or("").to_string(),
        sex: match i["sex"].as_str() { Some("male") => "男".to_string(), Some("female") => "女".to_string(), _ => String::new() },
    })
}

// ---------- 卡片操作（挂失 / 解挂 / 改密码） ----------

fn action(path: &str, form: Vec<(&str, String)>) -> Result<String, String> {
    let s = ensure_session()?;
    let text = post(&s, path, form)?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("卡片接口返回的不是 JSON：{text}"))?;
    let msg = v["errmsg"].as_str().unwrap_or("").to_string();
    if v["retcode"].as_str() != Some("0") {
        return Err(format!("{msg}（retcode={}）", v["retcode"].as_str().unwrap_or("")));
    }
    Ok(msg)
}

pub fn check_pwd(pwd: &str) -> Result<String, String> {
    action("/basicTransaction/checkPwd.html", vec![("pwd", encrypt_data(pwd))])
}

pub fn lost_card(pwd: &str) -> Result<String, String> {
    action("/basicTransaction/lostCard.html", vec![("password", encrypt_data(pwd))])
}

pub fn unlost_card(pwd: &str) -> Result<String, String> {
    action("/basicTransaction/unlostCard.html", vec![("password", encrypt_data(pwd))])
}

pub fn change_pwd(old: &str, new: &str) -> Result<String, String> {
    action(
        "/basicTransaction/modifyPwd.html",
        vec![
            ("password", encrypt_data(old)),
            ("newpwd", encrypt_data(new)),
        ],
    )
}

/// 小程序「应用中心」的全部条目。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppEntry {
    pub jkbh: String,
    pub name: String,
    pub group: String,
    /// 本程序支持的状态：ok=能查能显示，pay=只能在小程序里付，wx=依赖微信环境
    pub status: String,
}

pub fn apps() -> Vec<AppEntry> {
    let rows = [
        ("0001", "基本信息", "一卡通", "ok"),
        ("0009", "余额查询", "一卡通", "ok"),
        ("0010", "我的账单", "一卡通", "ok"),
        ("0002", "卡片充值", "一卡通", "pay"),
        ("0004", "挂失/解挂", "一卡通", "ok"),
        ("0005", "密码修改", "一卡通", "ok"),
        ("0008", "卡片解绑", "一卡通", "pay"),
        ("0025", "商户统计", "一卡通", "wx"),
        ("0014", "缴电费", "缴费", "ok"),
        ("0015", "缴网费", "缴费", "ok"),
        ("0016", "小钱包充值", "缴费", "pay"),
        ("0018", "付款码", "其他", "wx"),
        ("0019", "扫一扫", "其他", "wx"),
        ("0026", "领取校园卡", "其他", "wx"),
    ];
    rows.iter()
        .map(|(jkbh, name, group, status)| AppEntry {
            jkbh: jkbh.to_string(),
            name: name.to_string(),
            group: group.to_string(),
            status: status.to_string(),
        })
        .collect()
}

/// 服务区卡片一次要的数据：配置 + 历史。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Status {
    pub config: Config,
    pub history: Vec<DayPoint>,
}

pub fn status() -> Status {
    Status {
        config: load_config(),
        history: load_history(),
    }
}

/// 查一次余额：先试缓存的会话，失效就从微信内存里重新取。
pub fn refresh(cfg: &Config) -> Result<Snapshot, String> {
    let mut notes: Vec<String> = Vec::new();
    if let Some(s) = load_session() {
        match query(cfg, &s) {
            Ok(mut snap) => {
                snap.source = "缓存会话".into();
                append_history(snap.balance);
                return Ok(snap);
            }
            Err(e) => notes.push(format!("缓存会话失效：{e}")),
        }
    }
    match harvest_session() {
        Some(s) => {
            let mut snap = query(cfg, &s).map_err(|e| format!("{e}；{}", notes.join("；")))?;
            save_session(&s);
            snap.source = "微信内存".into();
            append_history(snap.balance);
            Ok(snap)
        }
        None => Err(format!(
            "没找到可用的微信会话。请在微信里打开「广州医科大电子校园卡」小程序看一眼电费，再点刷新。{}",
            notes.join("；")
        )),
    }
}

/// 预计还能用几天：用历史里最近几天的日均消耗推算。
pub fn days_left(history: &[DayPoint], balance: f64) -> Option<f64> {
    if history.len() < 2 {
        return None;
    }
    let n = history.len().min(8);
    let tail = &history[history.len() - n..];
    let first = tail.first()?.balance;
    let spent = first - balance;
    let days = (n - 1) as f64;
    if spent <= 0.0 || days <= 0.0 {
        return None;
    }
    let per_day = spent / days;
    if per_day <= 0.0 {
        return None;
    }
    Some(balance / per_day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("gzhmubox-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn reads_jsessionid_from_cookie_db() {
        let p = temp_db("cookie");
        {
            let conn = rusqlite::Connection::open(&p).unwrap();
            conn.execute_batch(
                "CREATE TABLE cookies (host_key TEXT, name TEXT, value TEXT);\
                 INSERT INTO cookies VALUES ('tsm.gzhmu.edu.cn', 'JSESSIONID', '0123456789abcdef0123456789abcdef');\
                 INSERT INTO cookies VALUES ('.tsm.gzhmu.edu.cn', 'JSESSIONID', 'ABCDEF0123456789abcdef0123456789');\
                 INSERT INTO cookies VALUES ('other.example', 'JSESSIONID', 'ffffffffffffffffffffffffffffffff');\
                 INSERT INTO cookies VALUES ('tsm.gzhmu.edu.cn', 'other', 'eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee');\
                 INSERT INTO cookies VALUES ('tsm.gzhmu.edu.cn', 'JSESSIONID', 'short');"
            ).unwrap();
        }
        let got = sessions_from_cookie_db(&p, "tsm.gzhmu.edu.cn");
        assert_eq!(
            got,
            vec![
                "0123456789abcdef0123456789abcdef".to_string(),
                "ABCDEF0123456789abcdef0123456789".to_string()
            ]
        );
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn missing_cookie_table_is_empty() {
        let p = temp_db("nocookie");
        rusqlite::Connection::open(&p).unwrap();
        assert!(sessions_from_cookie_db(&p, "tsm.gzhmu.edu.cn").is_empty());
        let _ = std::fs::remove_file(&p);
    }
}
