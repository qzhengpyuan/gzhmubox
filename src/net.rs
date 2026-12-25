//! 校园网（eportal）相关功能。
//!
//! 原则：只操作**本人**账号，不查询任何他人信息。
//! 接口来自学校认证网关 `/eportal/portal/*`，与开源项目 gzhmu-api 用的是同一组：
//!   login   GET  /eportal/portal/login?lang=en&user_account=,0,<账号>&user_password=<密码>
//!   logout  GET  /eportal/portal/logout
//!   devices GET  /eportal/portal/mac/find?user_account=<账号>
//!   unbind  GET  /eportal/portal/mac/unbind?user_account=<账号>&wlan_user_mac=<mac>
//!   config  GET  /eportal/portal/page/loadConfig            -> program_index / page_index
//!   info    GET  /eportal/portal/page/loadUserInfo?...       -> 余额、已用/剩余流量（只能查自己）
//!   record  GET  /eportal/portal/page/loadOnlineRecord?...   -> 上线记录
//!
//! 这些请求必须在校园网内网里发，校外发会连不上（192.168.12.3 是内网地址）。

use std::time::Duration;

/// 认证网关地址。gzhmu-api 里写死的是这个。
pub const GATEWAY: &str = "http://192.168.12.3:801";

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

/// 一台在线设备。
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct OnlineDevice {
    pub mac: String,
    pub ip: String,
    pub online_time: String,
    /// 是否本机所在 IP
    pub is_owner: bool,
    /// 给界面直接显示的摘要文字
    pub detail: String,
    pub label: String,
}

/// 校园网状态。
#[derive(serde::Serialize, Clone, Debug, Default)]
pub struct NetStatus {
    pub online: bool,
    pub account: String,
    pub ip: String,
    pub message: String,
    /// 当前连着的 WiFi 名字（帮用户判断是不是连错网了）
    pub ssid: String,
    /// 是否有一张带 IPv4 的无线网卡；Android 上没有 nmcli，用它给界面一个可读的兜底
    pub wifi: bool,
    /// 三种状态之一：off_campus（不在校园网）/ unauthed（在校内网未认证）/ online
    pub phase: String,
}


/// 页面的 program_index / page_index，查流量与记录都先要它。
#[derive(serde::Serialize, Clone, Debug, PartialEq, Default)]
pub struct PageConfig {
    pub program_index: String,
    pub page_index: String,
    pub page_name: String,
}

/// 本人账户信息（只能查自己）。
#[derive(serde::Serialize, Clone, Debug, PartialEq, Default)]
pub struct AccountInfo {
    pub account: String,
    pub name: String,
    /// 账号状态，如 `Normal`
    pub state: String,
    /// 资金余额，原文形如 `0 Yuan`
    pub balance: String,
    /// 本期已用流量，原文形如 `12.34GB`
    pub use_flow: String,
    /// 可用流量，原文形如 `88.66GB`
    pub available_flow: String,
    /// 流量已用百分比（0~100）
    pub progress: f64,
}

/// 一条上线记录。
#[derive(serde::Serialize, Clone, Debug, PartialEq, Default)]
pub struct OnlineRecord {
    pub login_time: String,
    pub login_ip: String,
    pub mac: String,
}

/// 保存下来的校园网账号（存在用户目录里，权限 600）。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct NetSaved {
    pub account: String,
    pub password: String,
    pub remember: bool,
}

pub(crate) fn client() -> Result<reqwest::blocking::Client, String> {
    crate::http::blocking()
        .timeout(Duration::from_secs(6))
        .no_proxy()
        .user_agent(UA)
        .build()
        .map_err(|e| e.to_string())
}

/// 登录结果：`ret_code` 1=密码错误 2=已在线；`result` 1=成功。
#[derive(Debug, PartialEq)]
pub struct LoginOutcome {
    pub ok: bool,
    pub message: String,
}

/// 解析登录接口返回。
///
/// 返回形如 `dr1003({"result":"1","msg":"..."})` 或 `({"result":0,"ret_code":1,"msg":"..."})`。
/// 中间有 JSONP 包裹时剥掉。
pub fn parse_login_response(raw: &str) -> LoginOutcome {
    let body = unwrap_jsonp(raw);
    let v: serde_json::Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => {
            return LoginOutcome {
                ok: false,
                message: format!("无法解析返回内容：{}", raw.chars().take(120).collect::<String>()),
            }
        }
    };
    let result = scalar(&v, "result");
    let ret_code = scalar(&v, "ret_code");
    let msg = v
        .get("msg")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();

    // ret_code 2 = 该 IP 已在线，对用户而言等于"已经连上了"，不该报失败。
    if ret_code == "2" {
        return LoginOutcome {
            ok: true,
            message: "校园网已经在线，无需重复登录".to_string(),
        };
    }
    if result == "1" {
        return LoginOutcome {
            ok: true,
            message: if msg.is_empty() {
                "登录成功".to_string()
            } else {
                msg
            },
        };
    }
    let text = match ret_code.as_str() {
        "1" => "账号或密码错误",
        "2" => "该账号已经在线",
        _ if !msg.is_empty() => msg.as_str(),
        _ => "登录失败",
    };
    LoginOutcome {
        ok: false,
        message: text.to_string(),
    }
}

/// 网关的 `result` / `ret_code` 有时是数字、有时是字符串，统一读成字符串。
fn scalar(v: &serde_json::Value, key: &str) -> String {
    match v.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// 去掉 JSONP 外壳 `dr1003(...)`。
fn unwrap_jsonp(raw: &str) -> String {
    let t = raw.trim();
    if let (Some(a), Some(b)) = (t.find('('), t.rfind(')')) {
        if a < b && !t.starts_with('{') {
            return t[a + 1..b].trim().to_string();
        }
    }
    t.to_string()
}

/// 解析在线设备列表。
///
/// 网关返回 `{"result":"1","data":[{"online_ip":"...","online_mac":"...","online_time":"...","downlink_bytes":"...","is_owner_ip":"1"}]}`
pub fn parse_devices(raw: &str) -> Vec<OnlineDevice> {
    let body = unwrap_jsonp(raw);
    let v: serde_json::Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    // 真实网关用 `list`，文档/旧版用 `data`，两个都认。
    let arr = match v
        .get("list")
        .or_else(|| v.get("data"))
        .and_then(|d| d.as_array())
    {
        Some(a) => a.clone(),
        None => return Vec::new(),
    };
    arr.iter()
        .map(|d| {
            let get = |k: &str| {
                d.get(k)
                    .map(|x| match x {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default()
            };
            let mac = get("online_mac");
            let ip = get("online_ip");
            let online_time = get("online_time");
            let down = get("downlink_bytes");
            let is_owner = get("is_owner_ip") == "1";
            let down_txt = human_bytes(down.parse::<u64>().unwrap_or(0));
            let detail = format!(
                "{}{}",
                if online_time.is_empty() {
                    String::new()
                } else {
                    format!("上线 {online_time} · ")
                },
                format!("已用 {down_txt}")
            );
            OnlineDevice {
                label: if ip.is_empty() { mac.clone() } else { ip.clone() },
                mac,
                ip,
                online_time,
                is_owner,
                detail,
            }
        })
        .collect()
}

/// 字节数转成人看的单位。
pub fn human_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    let f = n as f64;
    if f < KB {
        return format!("{n} B");
    }
    if f < KB * KB {
        return format!("{:.1} KB", f / KB);
    }
    if f < KB * KB * KB {
        return format!("{:.1} MB", f / (KB * KB));
    }
    format!("{:.2} GB", f / (KB * KB * KB))
}

fn get_with(c: &reqwest::blocking::Client, url: &str) -> Result<String, String> {
    let r = c
        .get(url)
        .send()
        .map_err(|e| format!("请求失败（是否连着校园网？）：{e}"))?;
    r.text().map_err(|e| e.to_string())
}

fn get(url: &str) -> Result<String, String> {
    let c = client()?;
    get_with(&c, url)
}

/// 登录。
pub fn login(account: &str, password: &str) -> Result<LoginOutcome, String> {
    let c = client()?;
    login_with_client(&c, account, password)
}

pub(crate) fn login_with_client(
    c: &reqwest::blocking::Client,
    account: &str,
    password: &str,
) -> Result<LoginOutcome, String> {
    let url = format!(
        "{GATEWAY}/eportal/portal/login?lang=en&user_account=,0,{}&user_password={}",
        urlencode(account),
        urlencode(password)
    );
    let raw = get_with(c, &url)?;
    Ok(parse_login_response(&raw))
}

/// 断开。
pub fn logout() -> Result<String, String> {
    get(&format!("{GATEWAY}/eportal/portal/logout"))
}

/// 查在线设备（只查自己）。
pub fn devices(account: &str) -> Result<Vec<OnlineDevice>, String> {
    let c = client()?;
    devices_with_client(&c, account)
}

fn devices_with_client(
    c: &reqwest::blocking::Client,
    account: &str,
) -> Result<Vec<OnlineDevice>, String> {
    let url = format!(
        "{GATEWAY}/eportal/portal/mac/find?user_account={}",
        urlencode(account)
    );
    let raw = get_with(c, &url)?;
    let mut list = parse_devices(&raw);
    // 网关的 is_owner_ip 经常给 0，靠自己网卡上的 IP 认更准。
    let mine = local_ips();
    for d in list.iter_mut() {
        d.is_owner = d.is_owner || mine.contains(&d.ip);
    }
    // 本机排第一条，其余按网关返回的顺序
    list.sort_by(|a, b| b.is_owner.cmp(&a.is_owner));
    Ok(list)
}

/// 解绑某个 MAC。
pub fn unbind(account: &str, mac: &str) -> Result<(bool, String), String> {
    let url = format!(
        "{GATEWAY}/eportal/portal/mac/unbind?user_account={}&mac={}",
        urlencode(account),
        urlencode(mac)
    );
    Ok(parse_unbind(&get(&url)?))
}


/// 去网关的那张网卡（用于判断"连的是哪个 WiFi"）。
pub fn campus_iface() -> Option<String> {
    let out = ip_command()
        .args(["route", "get", "192.168.12.3"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let words: Vec<&str> = text.split_whitespace().collect();
    words
        .iter()
        .position(|w| *w == "dev")
        .and_then(|i| words.get(i + 1).map(|s| s.to_string()))
}

/// 去网关的那张网卡当前连着的 WiFi / 连接名。
pub fn current_ssid() -> String {
    let Some(iface) = campus_iface() else {
        return String::new();
    };
    let Ok(o) = std::process::Command::new("nmcli")
        .args(["-t", "-f", "GENERAL.CONNECTION", "device", "show", &iface])
        .output()
    else {
        return String::new();
    };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("GENERAL.CONNECTION:"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// 无线网卡名：桌面端 wlp*/wlan*、手机端 wlan0，别把 rmnet/ccmni 当 WiFi。
fn is_wireless_iface(name: &str) -> bool {
    let n = name.trim();
    n.starts_with("wl") || n.starts_with("wifi") || n.starts_with("ap")
}

/// `ip -4 -o addr show` 里有没有带 IPv4 的无线网卡。
/// Android 上 `ip route show default` 会被 netd 拦成 Permission denied，
/// 但 wlan0 的地址读得到，所以用地址判断“有没有连上 WiFi”比看默认路由可靠。
fn has_wireless_ipv4(text: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        let _idx = words.next();
        let iface = words.next().unwrap_or("");
        line.contains(" inet ") && is_wireless_iface(iface)
    })
}

fn has_wireless_route(text: &str) -> bool {
    text.lines().skip(1).any(|line| {
        let iface = line.split_whitespace().next().unwrap_or("");
        is_wireless_iface(iface)
    })
}

/// Android 的 app 进程 PATH 里不一定有 `ip`，优先用绝对路径；桌面端没有这个路径。
fn ip_command() -> std::process::Command {
    let bin = if std::path::Path::new("/system/bin/ip").exists() {
        "/system/bin/ip"
    } else {
        "ip"
    };
    std::process::Command::new(bin)
}

/// 直接问 libc 要网卡列表；Android 的 app 域不允许执行 `ip`，但 getifaddrs 可用。
#[cfg(unix)]
fn ifaddrs_ipv4() -> Vec<(String, String)> {
    use std::ffi::CStr;
    let mut out = Vec::new();
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return out;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_name.is_null()
                && !ifa.ifa_addr.is_null()
                && (*ifa.ifa_addr).sa_family == libc::AF_INET as libc::sa_family_t
            {
                let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().to_string();
                let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                if !ip.is_loopback() {
                    out.push((name, ip.to_string()));
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    out
}

#[cfg(unix)]
fn wifi_connected_by_ifaddrs() -> bool {
    ifaddrs_ipv4()
        .iter()
        .any(|(name, _)| is_wireless_iface(name))
}

fn wifi_connected() -> bool {
    #[cfg(unix)]
    if wifi_connected_by_ifaddrs() {
        return true;
    }
    if let Ok(o) = ip_command().args(["-4", "-o", "addr", "show"]).output() {
        if o.status.success() && has_wireless_ipv4(&String::from_utf8_lossy(&o.stdout)) {
            return true;
        }
    }
    // 连执行 ip 都被 SELinux 拦住时，/proc/self/net/route 仍能读到本进程网络命名空间里的路由。
    std::fs::read_to_string("/proc/self/net/route")
        .map(|t| has_wireless_route(&t))
        .unwrap_or(false)
}

/// 本机所有 IPv4 地址。用来判断在线设备里哪台是自己。
pub fn local_ips() -> Vec<String> {
    #[cfg(unix)]
    {
        let list: Vec<String> = ifaddrs_ipv4().into_iter().map(|(_, ip)| ip).collect();
        if !list.is_empty() {
            return list;
        }
    }
    let mut out = Vec::new();
    let Ok(o) = ip_command()
        .args(["-4", "-o", "addr", "show"])
        .output()
    else {
        return out;
    };
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        if let Some(pos) = line.find("inet ") {
            let rest = &line[pos + 5..];
            let ip = rest.split('/').next().unwrap_or("").trim();
            if !ip.is_empty() && ip != "127.0.0.1" {
                out.push(ip.to_string());
            }
        }
    }
    out
}

/// 界面上「本机 IP」用：优先无线网卡，其次任意非环回 IPv4。
fn local_ipv4() -> Option<String> {
    #[cfg(unix)]
    {
        let list = ifaddrs_ipv4();
        if let Some((_, ip)) = list.iter().find(|(name, _)| is_wireless_iface(name)) {
            return Some(ip.clone());
        }
        if let Some((_, ip)) = list.first() {
            return Some(ip.clone());
        }
    }
    None
}

/// 是否在校园网内：只看认证网关能不能到，不要求已经认证。
///
/// 手机上连着校园 WiFi 但还没在门户认证时，教务直连探测会拿到认证页而失败；
/// 这个判据能把“人在校内网”和“在校外”分开，别把校内误判成校外去走 WebVPN。
pub fn inside_campus() -> bool {
    gateway_reachable()
}

/// 网关是否可达（2.5 秒超时，够快也够稳）。
pub fn gateway_reachable() -> bool {
    let Ok(c) = crate::http::blocking()
        .timeout(Duration::from_millis(2500))
        .no_proxy()
        .user_agent(UA)
        .build()
    else {
        return false;
    };
    gateway_reachable_with(&c)
}

fn gateway_reachable_with(c: &reqwest::blocking::Client) -> bool {
    c.get(format!("{GATEWAY}/eportal/"))
        .timeout(Duration::from_millis(2500))
        .send()
        .is_ok()
}

/// 校园网三态：不在校园网 / 在校园网但没认证 / 已认证在线。
pub const PHASE_OFF_CAMPUS: &str = "off_campus";
pub const PHASE_UNAUTHED: &str = "unauthed";
pub const PHASE_ONLINE: &str = "online";

pub fn status(account: &str) -> NetStatus {
    let Ok(c) = client() else {
        return NetStatus {
            account: account.to_string(),
            ip: local_ipv4().unwrap_or_default(),
            ssid: current_ssid(),
            wifi: wifi_connected(),
            phase: PHASE_OFF_CAMPUS.to_string(),
            message: "不在校园网：当前 WiFi 不是校园网，或认证网关不可达".to_string(),
            ..Default::default()
        };
    };
    status_with_client(account, &c)
}

pub(crate) fn status_with_client(
    account: &str,
    c: &reqwest::blocking::Client,
) -> NetStatus {
    let mut st = NetStatus {
        account: account.to_string(),
        ip: local_ipv4().unwrap_or_default(),
        ssid: current_ssid(),
        wifi: wifi_connected(),
        phase: PHASE_OFF_CAMPUS.to_string(),
        ..Default::default()
    };
    if !gateway_reachable_with(c) {
        st.message = if !st.ssid.is_empty() {
            format!("不在校园网：当前连的是「{}」", st.ssid)
        } else if st.wifi {
            "不在校园网：当前 WiFi 不是校园网，或认证网关不可达".to_string()
        } else {
            "不在校园网：当前没有连 WiFi，用的是移动数据或其他网络".to_string()
        };
        return st;
    }
    // 网关能通 = 在校园网内网里
    st.phase = PHASE_UNAUTHED.to_string();
    st.message = "在校园网，但还没认证，点「登录」".to_string();
    // 不先要求已经保存学号：没勾「记住」时也应能按本机出口 IP 认出在线身份。
    let mine = local_ips();
    if !account.is_empty() {
        match devices_with_client(c, account) {
            Ok(list) => {
                if let Some(me) = list.iter().find(|d| mine.contains(&d.ip)) {
                    st.online = true;
                    st.phase = PHASE_ONLINE.to_string();
                    st.ip = me.ip.clone();
                    st.message = format!("在线 · {}", me.detail);
                } else if !list.is_empty() {
                    st.message = format!(
                        "在校园网，但本机没认证（账号下另有 {} 台设备在线）",
                        list.len()
                    );
                }
            }
            Err(e) => {
                st.message = if e.contains("请求失败") {
                    "在校园网，但网关没响应".to_string()
                } else {
                    e
                };
            }
        }
    }

    // 兜底：loadUserInfo 按源 IP 认人，user_account 留空也能返回本机当前在线的账号。
    // 没记住学号、或设备列表没匹配上本机 IP 时靠它给出真实三态。
    if !st.online {
        if let Some(info) = online_info_by_ip_with_client(c) {
            st.online = true;
            st.phase = PHASE_ONLINE.to_string();
            st.account = info.account.clone();
            if st.ip.is_empty() {
                st.ip = mine.first().cloned().unwrap_or_default();
            }
            st.message = online_message(&info);
        }
    }
    st
}

/// 用空账号调 loadUserInfo，由服务端按源 IP 返回本机当前的在线身份。
/// 未认证或接口失败时返回 None，不把它当错误抛给界面。
fn online_info_by_ip_with_client(c: &reqwest::blocking::Client) -> Option<AccountInfo> {
    match user_info_with_client(c, "") {
        Ok(info) if !info.account.is_empty() => Some(info),
        _ => None,
    }
}

fn online_message(info: &AccountInfo) -> String {
    let mut detail = String::new();
    if !info.balance.is_empty() {
        detail.push_str("余额 ");
        detail.push_str(&info.balance);
    }
    if !info.available_flow.is_empty() {
        if !detail.is_empty() {
            detail.push_str(" · ");
        }
        detail.push_str("可用 ");
        detail.push_str(&info.available_flow);
    }
    if detail.is_empty() {
        "在线".to_string()
    } else {
        format!("在线 · {detail}")
    }
}

/// 解析解绑返回：`{"result":1,"msg":"解绑成功"}` 或 `{"result":0,"msg":"mac不存在"}`。
pub fn parse_unbind(raw: &str) -> (bool, String) {
    let body = unwrap_jsonp(raw);
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) else {
        return (false, format!("无法解析返回：{}", raw.chars().take(80).collect::<String>()));
    };
    let ok = scalar(&v, "result") == "1";
    let msg = v
        .get("msg")
        .and_then(|x| x.as_str())
        .unwrap_or(if ok { "已解绑" } else { "解绑失败" })
        .to_string();
    (ok, msg)
}


/// 解析 `loadConfig` 的返回。
pub fn parse_config(raw: &str) -> Result<PageConfig, String> {
    let body = unwrap_jsonp(raw);
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| format!("无法解析配置：{}", raw.chars().take(80).collect::<String>()))?;
    if scalar(&v, "code") != "1" {
        let msg = v.get("msg").and_then(|m| m.as_str()).unwrap_or("读取页面配置失败");
        return Err(msg.to_string());
    }
    let d = v.get("data").cloned().unwrap_or(serde_json::Value::Null);
    Ok(PageConfig {
        program_index: scalar(&d, "program_index"),
        page_index: scalar(&d, "page_index"),
        page_name: scalar(&d, "page_name"),
    })
}

/// 解析 `loadUserInfo` 的返回。
pub fn parse_user_info(raw: &str) -> Result<AccountInfo, String> {
    let body = unwrap_jsonp(raw);
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| format!("无法解析：{}", raw.chars().take(80).collect::<String>()))?;
    if scalar(&v, "code") != "1" {
        let msg = v.get("msg").and_then(|m| m.as_str()).unwrap_or("查询失败");
        return Err(friendly(msg));
    }
    let u = v.get("user_info").cloned().unwrap_or(serde_json::Value::Null);
    Ok(AccountInfo {
        account: scalar(&u, "account"),
        name: scalar(&u, "name"),
        state: scalar(&u, "user_state"),
        balance: scalar(&u, "balance"),
        use_flow: scalar(&u, "use_flow"),
        // 学校没维护「可用流量」时后端回的是「未设置」这类占位词，
        // 直接透到界面上就成了「剩余 未设置」，容易被误读成 0
        available_flow: normalize_flow_word(&scalar(&u, "available_flow")),
        progress: u
            .get("flow_progress")
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0),
    })
}

/// 把「未设置 / 未知 / null / -」这类占位词归一成空串，让界面显示破折号而不是假数字。
pub fn normalize_flow_word(raw: &str) -> String {
    let t = raw.trim();
    let low = t.to_ascii_lowercase();
    if t.is_empty()
        || matches!(low.as_str(), "null" | "none" | "undefined" | "nan")
        || matches!(t, "未设置" | "未启用" | "未知" | "无限" | "不限" | "-" | "--" | "—")
    {
        String::new()
    } else {
        t.to_string()
    }
}

/// 解析 `loadOnlineRecord` 的返回。
pub fn parse_records(raw: &str) -> Result<Vec<OnlineRecord>, String> {
    let body = unwrap_jsonp(raw);
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| format!("无法解析：{}", raw.chars().take(80).collect::<String>()))?;
    if scalar(&v, "code") != "1" {
        let msg = v.get("msg").and_then(|m| m.as_str()).unwrap_or("查询失败");
        return Err(friendly(msg));
    }
    let arr = v
        .get("records")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(arr
        .iter()
        .map(|r| OnlineRecord {
            login_time: scalar(r, "login_time"),
            login_ip: scalar(r, "login_ip"),
            mac: scalar(r, "mac_address"),
        })
        .collect())
}

/// 取页面索引（查流量、查记录前的必要一步）。
pub fn load_config() -> Result<PageConfig, String> {
    let c = client()?;
    load_config_with_client(&c)
}

fn load_config_with_client(c: &reqwest::blocking::Client) -> Result<PageConfig, String> {
    parse_config(&get_with(c, &format!("{GATEWAY}/eportal/portal/page/loadConfig"))?)
}

/// 查本人账户信息（余额、流量）。未认证时会返回「获取用户在线信息数据为空」。
pub fn user_info(account: &str) -> Result<AccountInfo, String> {
    let c = client()?;
    user_info_with_client(&c, account)
}

fn user_info_with_client(
    c: &reqwest::blocking::Client,
    account: &str,
) -> Result<AccountInfo, String> {
    let cfg = load_config_with_client(c)?;
    parse_user_info(&get_with(c, &user_info_url(&cfg, account))?)
}

/// 查本人上线记录。
pub fn online_records(account: &str) -> Result<Vec<OnlineRecord>, String> {
    let cfg = load_config()?;
    parse_records(&get(&records_url(&cfg, account))?)
}

/// `loadUserInfo` 的完整地址（WebVPN 与内网共用）。
pub fn user_info_url(cfg: &PageConfig, account: &str) -> String {
    format!(
        "{GATEWAY}/eportal/portal/page/loadUserInfo?lang=en&program_index={}&page_index={}&wlan_user_ip=&wlan_user_mac=&jsVersion=&user_account={}",
        urlencode(&cfg.program_index),
        urlencode(&cfg.page_index),
        urlencode(account)
    )
}

/// `loadOnlineRecord` 的完整地址。
pub fn records_url(cfg: &PageConfig, account: &str) -> String {
    format!(
        "{GATEWAY}/eportal/portal/page/loadOnlineRecord?lang=en&program_index={}&page_index={}&wlan_user_ip=&wlan_user_mac=&start_time=0&end_time=0&start_rn=1&end_rn=20&jsVersion=&user_account={}",
        urlencode(&cfg.program_index),
        urlencode(&cfg.page_index),
        urlencode(account)
    )
}

/// `loadConfig` 的完整地址。
pub fn config_url() -> String {
    format!("{GATEWAY}/eportal/portal/page/loadConfig")
}

/// `mac/find` 的完整地址。
pub fn devices_url(account: &str) -> String {
    format!(
        "{GATEWAY}/eportal/portal/mac/find?user_account={}",
        urlencode(account)
    )
}

/// 校外（WebVPN）一次拉回来的四块数据。
#[derive(serde::Serialize, Clone, Debug, Default)]
pub struct VpnBundle {
    pub info: AccountInfo,
    pub devices: Vec<OnlineDevice>,
    pub records: Vec<OnlineRecord>,
}

/// 把网关的英文/生硬提示翻成人能看懂的话。
fn friendly(msg: &str) -> String {
    if msg.contains("获取用户在线信息数据为空") {
        "还没认证：校园网登录后才能查".to_string()
    } else {
        msg.to_string()
    }
}

/// 极简 URL 编码/// 极简 URL 编码：只处理会破坏 URL 的字符。
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // 下面几条 payload 按网关真实返回的字段结构写（数据已脱敏），
    // 不要改回"文档里的样子"——网关的 result/ret_code 是数字，设备列表键名是 list。

    #[test]
    fn login_success() {
        let r = parse_login_response(
            r#"jsonpReturn({"result":1,"msg":"Portal protocol authentication succeeded!"});"#,
        );
        assert!(r.ok, "{}", r.message);
        assert_eq!(r.message, "Portal protocol authentication succeeded!");
    }

    #[test]
    fn login_wrong_password() {
        let r = parse_login_response(r#"jsonpReturn({"result":0,"ret_code":1,"msg":"密码错误"});"#);
        assert!(!r.ok);
        assert_eq!(r.message, "账号或密码错误");
    }

    #[test]
    fn login_already_online() {
        let r = parse_login_response(
            r#"jsonpReturn({"result":0,"msg":"IP: 10.0.0.88 已经在线！","ret_code":2});"#,
        );
        assert!(r.ok, "已经在线不该当失败");
        assert!(r.message.contains("已经在线"));
    }

    #[test]
    fn login_garbage() {
        let r = parse_login_response("<html>not json</html>");
        assert!(!r.ok);
        assert!(r.message.contains("无法解析"));
    }

    #[test]
    fn devices_parse() {
        let raw = r#"jsonpReturn({"result":1,"msg":"查询MAC地址成功！","list":[{"online_session":12345,"online_time":"2026-01-02 03:04:05","online_ip":"10.0.0.88","online_mac":"001122334455","time_long":"117","uplink_bytes":"0","downlink_bytes":"0","dhcp_host":"","device_alias":"","nas_ip":"34449600","user_account":"2024000001","is_owner_ip":"0"}],"total":1});"#;
        let d = parse_devices(raw);
        assert_eq!(d.len(), 1, "真实网关用 list 键，解析不到就是设备列表永远空白");
        assert_eq!(d[0].ip, "10.0.0.88");
        assert_eq!(d[0].mac, "001122334455");
        assert_eq!(d[0].detail, "上线 2026-01-02 03:04:05 · 已用 0 B");
    }

    #[test]
    fn devices_accepts_legacy_data_key() {
        let raw = r#"{"result":"1","data":[{"online_ip":"10.1.2.3","online_mac":"aabb","downlink_bytes":"1073741824","is_owner_ip":"1"}]}"#;
        let d = parse_devices(raw);
        assert_eq!(d.len(), 1);
        assert!(d[0].is_owner);
        assert_eq!(d[0].detail, "已用 1.00 GB");
    }

    #[test]
    fn devices_empty() {
        assert!(parse_devices(r#"{"result":"0"}"#).is_empty());
    }

    #[test]
    fn flow_word_placeholders_become_empty() {
        for w in ["未设置", "未知", "null", " - ", "", "—"] {
            assert_eq!(normalize_flow_word(w), "", "{w} 应归一成空串");
        }
        for w in ["88.66GB", "12G", "0"] {
            assert_eq!(normalize_flow_word(w), w);
        }
    }

    #[test]
    fn scalar_reads_numbers_and_strings() {
        let v: serde_json::Value = serde_json::from_str(r#"{"a":1,"b":"2"}"#).unwrap();
        assert_eq!(scalar(&v, "a"), "1");
        assert_eq!(scalar(&v, "b"), "2");
        assert_eq!(scalar(&v, "c"), "");
    }

    #[test]
    fn wireless_ipv4_detection() {
        let phone = "26: wlan0    inet 192.168.179.218/24 brd 192.168.179.255 scope global wlan0\\       valid_lft forever preferred_lft forever\n";
        assert!(has_wireless_ipv4(phone));
        let ethernet = "2: eth0    inet 192.168.1.5/24 brd 192.168.1.255 scope global eth0\n";
        assert!(!has_wireless_ipv4(ethernet));
        let no_ip = "26: wlan0    inet6 fe80::1/64 scope link\n";
        assert!(!has_wireless_ipv4(no_ip));

        let route = "Iface\tDestination\tGateway\tFlags\nwlan0\t00B3A8C0\t00000000\t0001\n";
        assert!(has_wireless_route(route));
        assert!(!has_wireless_route("Iface\tDestination\neth0\t00000000\n"));
    }

    #[test]
    fn wireless_iface_names() {
        for n in ["wlan0", "wlp0s20f3", "wifi0", "ap0"] {
            assert!(is_wireless_iface(n), "{n} 应认成无线网卡");
        }
        for n in ["eth0", "enp0s31f6", "rmnet_data0", "ccmni0", "tun0"] {
            assert!(!is_wireless_iface(n), "{n} 不是无线网卡");
        }
    }

    #[test]
    fn unbind_parsing() {
        assert_eq!(
            parse_unbind(r#"jsonpReturn({"result":0,"msg":"mac不存在"});"#),
            (false, "mac不存在".to_string())
        );
        let (ok, m) = parse_unbind(r#"jsonpReturn({"result":1,"msg":"解绑成功"});"#);
        assert!(ok);
        assert_eq!(m, "解绑成功");
    }

    // 下面三条同样是按真实返回的字段结构写（数据已脱敏），字段名别照文档改。

    #[test]
    fn page_config_parses() {
        let raw = r#"jsonpReturn({"code":1,"msg":"加载页面设置信息成功！","data":{"program_index":"u7abhz1627029029","page_index":"HYG6eX1745487870","page_name":"new20250424","find_mac":"0","un_bind_mac":"0","en_perceive":"0"}});"#;
        let body = unwrap_jsonp(raw);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(scalar(&v, "code"), "1");
        let d = v.get("data").unwrap();
        assert_eq!(scalar(d, "program_index"), "u7abhz1627029029");
        assert_eq!(scalar(d, "page_index"), "HYG6eX1745487870");
    }

    #[test]
    fn account_info_parses() {
        let raw = r#"jsonpReturn({"code":1,"msg":"读取User basic info成功!","user_info":{"account":"2024000001","user_state":"Normal","invalid_date":"","balance":"0 Yuan","use_flow":"12.34GB","available_flow":"88.66GB","name":"张三","progress_type":1,"flow_progress":12.2}});"#;
        let body = unwrap_jsonp(raw);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let u = v.get("user_info").unwrap();
        assert_eq!(scalar(u, "name"), "张三");
        assert_eq!(scalar(u, "balance"), "0 Yuan");
        assert_eq!(scalar(u, "available_flow"), "88.66GB");
        assert_eq!(u.get("flow_progress").and_then(|x| x.as_f64()), Some(12.2));
    }

    #[test]
    fn account_info_not_authenticated() {
        // 未认证时网关给的是这句话，翻成人话再给界面
        let raw = r#"jsonpReturn({"code":0,"msg":"获取用户在线信息数据为空!"});"#;
        let body = unwrap_jsonp(raw);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let msg = v.get("msg").and_then(|m| m.as_str()).unwrap();
        assert!(friendly(msg).contains("还没认证"));
    }

    #[test]
    fn online_records_parse() {
        let raw = r#"jsonpReturn({"code":1,"msg":"Read User online record successful!","count":1,"records":[{"login_time":"2026-01-02 03:15:00","login_ip":"10.0.0.88","mac_address":"001122334455","play_button":""}]});"#;
        let body = unwrap_jsonp(raw);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let arr = v.get("records").and_then(|r| r.as_array()).unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(scalar(&arr[0], "login_time"), "2026-01-02 03:15:00");
        assert_eq!(scalar(&arr[0], "mac_address"), "001122334455");
    }

    #[test]
    fn bytes_format() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(2048), "2.0 KB");
        assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn encode() {
        assert_eq!(urlencode("a b@c"), "a%20b%40c");
    }
}

// ---------------------------------------------------------------------------
// 网络体检：解释「自助服务为什么连得上/连不上」
// ---------------------------------------------------------------------------

/// 体检结果。每一项都是现测的，不是配置里读的。
#[derive(serde::Serialize, Clone, Debug, Default)]
pub struct NetDiag {
    pub host: String,
    /// 系统 DNS 给自助服务域名解析出的地址
    pub system_ip: String,
    /// 该地址是不是内网地址（10./172.16-31./192.168.）
    pub is_private: bool,
    /// 去这个地址走的网关与网卡
    pub route_via: String,
    pub route_dev: String,
    /// 去认证网关的网卡（一般就是连校园网的那张）与它自己的地址
    pub campus_iface: String,
    pub campus_ip: String,
    /// 认证网关通不通
    pub gateway_ok: bool,
    /// 公共 DNS 给出的公网地址
    pub public_ip: String,
    /// 直接访问自助服务是否成功、耗时多少毫秒（-1 表示没通）
    pub self_ok: bool,
    pub self_ms: i64,
    /// 人话结论
    pub hint: String,
}

/// 从 `ip route get` 的输出里取网关和网卡。
fn parse_route(text: &str) -> (String, String) {
    let w: Vec<&str> = text.split_whitespace().collect();
    let via = w
        .iter()
        .position(|x| *x == "via")
        .and_then(|i| w.get(i + 1))
        .map(|s| s.to_string())
        .unwrap_or_default();
    let dev = w
        .iter()
        .position(|x| *x == "dev")
        .and_then(|i| w.get(i + 1))
        .map(|s| s.to_string())
        .unwrap_or_default();
    (via, dev)
}

fn iface_ip(name: &str) -> String {
    let Ok(o) = ip_command()
        .args(["-4", "-o", "addr", "show", "dev", name])
        .output()
    else {
        return String::new();
    };
    String::from_utf8_lossy(&o.stdout)
        .split_whitespace()
        .find(|t| t.contains('.'))
        .map(|t| t.split('/').next().unwrap_or("").to_string())
        .unwrap_or_default()
}

pub fn diag() -> NetDiag {
    let host = "self.gzhmu.edu.cn";
    let mut d = NetDiag { host: host.to_string(), ..Default::default() };

    // 1. 系统 DNS 解析
    if let Ok(addrs) = std::net::ToSocketAddrs::to_socket_addrs(&(host, 443)) {
        if let Some(a) = addrs.into_iter().next() {
            d.system_ip = a.ip().to_string();
            d.is_private = match a.ip() {
                std::net::IpAddr::V4(v4) => v4.is_private(),
                std::net::IpAddr::V6(v6) => v6.is_loopback(),
            };
        }
    }

    // 2. 这个地址实际走哪张网卡
    if !d.system_ip.is_empty() {
        if let Ok(o) = ip_command()
            .args(["route", "get", &d.system_ip])
            .output()
        {
            let (via, dev) = parse_route(&String::from_utf8_lossy(&o.stdout));
            d.route_via = via;
            d.route_dev = dev;
        }
    }

    // 3. 去认证网关的网卡
    d.campus_iface = campus_iface().unwrap_or_default();
    if !d.campus_iface.is_empty() {
        d.campus_ip = iface_ip(&d.campus_iface);
    }
    d.gateway_ok = gateway_reachable();

    // 4. 公网地址
    d.public_ip = crate::selfsvc::public_ip_for(host)
        .map(|ip| ip.to_string())
        .unwrap_or_default();

    // 5. 直连自助服务（一次请求，6 秒超时）
    if let Ok(cli) = crate::http::blocking()
        .timeout(Duration::from_secs(6))
        .connect_timeout(Duration::from_secs(4))
        .no_proxy()
        .user_agent(UA)
        .build()
    {
        let t0 = std::time::Instant::now();
        match cli.get(format!("https://{host}/login/?302=LI")).send() {
            Ok(r) => {
                d.self_ok = r.status().as_u16() < 400;
                d.self_ms = t0.elapsed().as_millis() as i64;
            }
            Err(_) => d.self_ms = -1,
        }
    }

    let in_campus_path = !d.campus_iface.is_empty() && d.route_dev == d.campus_iface;
    d.hint = if d.self_ok {
        if in_campus_path && d.is_private {
            format!("校园网内直连正常，{} 毫秒。", d.self_ms)
        } else if d.is_private {
            format!(
                "域名解析到校内地址 {}，但出口是 {}，直连走不通；应用会自动改走公网入口（较慢）。",
                d.system_ip, d.route_dev
            )
        } else {
            format!("经公网入口访问正常，{} 毫秒（比校内慢）。", d.self_ms)
        }
    } else if d.is_private && !in_campus_path {
        format!(
            "解析到校内地址 {}，但出口是 {}，包出不去；公网入口也没成功。先确认是否已连校园网并完成认证。",
            d.system_ip, d.route_dev
        )
    } else if !d.gateway_ok {
        "认证网关不可达，现在多半不在校园网内；校外访问走 WebVPN 或公网入口。".to_string()
    } else {
        format!("直连与公网入口都不通（当前出口 {}，解析 {}）。", d.route_dev, d.system_ip)
    };

    d
}

