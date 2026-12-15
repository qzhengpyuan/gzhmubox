//! 自助服务系统（self.gzhmu.edu.cn，广州热点 Dr.COM）。
//!
//! 站点的事实（2026-11-18 实测，见 /tmp/pm/selfsvc-notes.md）：
//!   - 登录：`GET /login/?302=LI` 拿表单 `action`（带 `;jsessionid=`）和隐藏域 `checkcode`；
//!     `GET /login/randomCode?t=<rand>` 拿验证码 PNG；`POST <action>` 提交
//!     `account/password/code/checkcode/foo/bar`（`foo`/`bar` 是蜜罐，必须留空）。
//!     成功 302 到 `/dashboard`，失败回 `/login/` 且页面里带 `})('验证码错误！');` 这类提示。
//!   - 会话：只有 `JSESSIONID`。进程内缓存一份，同时落盘 `~/.config/gzhmubox/self-session.json`（600）。
//!   - csrftoken：每个页面渲染时都不同，必须现抓。两种写法：
//!     `var AJAXCSRFTOKEN = '…'`（办理类页面）、`csrftoken: '…'` / 隐藏输入框（账单、设置类页面）。
//!
//! 所有请求一律 `.no_proxy()`：本机有 Clash 代理，校内请求走代理会连不上/被换证书。
//!
//! 写操作（报停/复通/换购/改密码/改密保/绑邮箱/解绑）的报文拼装都抽成了纯函数
//! （`stop_req` 等），单测直接断言 URL 与字段，不需要真提交。

use std::io::Read;
use std::net::ToSocketAddrs as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine as _;
use chrono::TimeZone as _;
use serde::Deserialize;

pub const BASE: &str = "https://self.gzhmu.edu.cn";

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// 单次请求超时（秒）。站点维护刚结束时会慢到 20–40 秒，默认放宽到 30，
/// 可用 `GZHMUBOX_SELF_TIMEOUT=60` 覆盖（合法范围 5–120）。
fn timeout_secs() -> u64 {
    std::env::var("GZHMUBOX_SELF_TIMEOUT")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| (5..=120).contains(v))
        .unwrap_or(30)
}

const LOGIN_PAGE: &str = "/login/?302=LI";

// ---------------------------------------------------------------------------
// 契约里的数据结构（字段名/顺序按 /tmp/pm/contract.md，冻结）
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfStatus {
    pub account: String,
    pub user_name: String,
    pub state: String,
    pub plan_name: String,
    pub bill_style: String,
    pub next_bill_date: String,
    pub month_minutes: i64,
    pub month_flow_mb: f64,
    pub balance_yuan: f64,
    pub email: String,
    pub has_password_question: bool,
    /// `已设置` / `未设置` / `未知`。站点不回显时不再武断报「未设置」。
    pub question_state: String,
    pub logged_in: bool,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfPage<T> {
    pub total: i64,
    pub rows: Vec<T>,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfOnline {
    pub login_at: String,
    pub logout_at: String,
    pub minutes: i64,
    pub flow_mb: f64,
    pub up_mb: f64,
    pub down_mb: f64,
    pub mac: String,
    pub nas_ip: String,
    pub money: f64,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfBillSummary {
    pub use_time_min: f64,
    pub use_flow_mb: f64,
    pub use_money: f64,
    pub base_money: f64,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfBillRow {
    pub start: String,
    pub end: String,
    pub plan: String,
    pub money: f64,
    pub minutes: f64,
    pub flow_mb: f64,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfBills {
    pub summary: SelfBillSummary,
    pub rows: Vec<SelfBillRow>,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfOpLog {
    pub total: i64,
    pub rows: Vec<SelfOpRow>,
}

/// 一条业务办理记录。站点每行是混合类型数组：
/// `[毫秒时间, "业务描述", "9999", 9999, "备注"]`，第 4 列是整型编号。
#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfOpRow {
    pub time: String,
    pub time_ms: i64,
    pub action: String,
    pub note: String,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfPayment {
    pub at: String,
    pub amount: f64,
    pub way: String,
    pub note: String,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfDevice {
    pub mac: String,
    pub comment: String,
    pub bind_at: String,
    pub ip: String,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfPlan {
    pub serid: String,
    pub name: String,
    pub price_yuan: f64,
    pub flow_mb: f64,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfBillsAll {
    pub summary: SelfBillSummary,
    pub rows: Vec<SelfBillRow>,
    pub years_ok: Vec<i64>,
    pub years_failed: Vec<String>,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfExchange {
    pub ok: bool,
    pub need_captcha: bool,
    pub captcha_png: Option<String>,
    pub message: String,
}

#[derive(serde::Serialize, Clone, Debug, Default, PartialEq)]
pub struct SelfLogin {
    pub ok: bool,
    pub need_captcha: bool,
    pub captcha_png: Option<String>,
    pub message: String,
    pub status: Option<SelfStatus>,
}

// ---------------------------------------------------------------------------
// 会话：cookie 在进程内缓存 + 落盘
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Session {
    jar: Vec<(String, String)>,
    loaded: bool,
}

static SESSION: Mutex<Session> = Mutex::new(Session { jar: Vec::new(), loaded: false });

fn config_dir() -> PathBuf {
    crate::paths::data_dir()
}

pub fn session_file() -> PathBuf {
    config_dir().join("self-session.json")
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct SavedSession {
    cookies: Vec<(String, String)>,
    /// 旧版本/手写的会话文件可能没有这个字段，缺了也要能读，
    /// 否则解析失败会被当成「没有会话」，白白触发一次自动重登。
    #[serde(default)]
    saved_at: i64,
}

fn load_saved_jar() -> Vec<(String, String)> {
    std::fs::read_to_string(session_file())
        .ok()
        .and_then(|t| serde_json::from_str::<SavedSession>(&t).ok())
        .map(|s| s.cookies)
        .unwrap_or_default()
}

fn save_jar(jar: &[(String, String)]) {
    if jar.is_empty() {
        return;
    }
    let dir = config_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let saved = SavedSession {
        cookies: jar.to_vec(),
        saved_at: chrono::Local::now().timestamp(),
    };
    let Ok(text) = serde_json::to_string_pretty(&saved) else { return };
    let path = session_file();
    if std::fs::write(&path, text).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }
}

/// 读本机已保存的账号密码：先校园网那条，再统一身份认证那条（自助服务与校园网同账号）。
///
/// 只在运行时读，不落代码、不进日志。probe 也要用，所以是 pub。
pub fn saved_credentials() -> Result<(String, String), String> {
    for service in ["net", "edu"] {
        if let Some(c) = crate::cred::get(service) {
            return Ok((c.account, c.password));
        }
    }
    Err("还没保存过学号密码：先在「校园网」里登录一次并勾选「记住」".to_string())
}

// ---------------------------------------------------------------------------
// HTTP：自己管 cookie，绕开代理
// ---------------------------------------------------------------------------

struct Page {
    body: String,
    url: String,
}

/// 不跟随重定向的原始响应。
struct RawResp {
    status: u16,
    location: String,
    bytes: Vec<u8>,
    /// 这次请求用的地址（跳转时算相对 Location 要用）
    url: String,
}

impl RawResp {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).to_string()
    }
}

/// 从 URL 里取主机名（BASE 是 https://self.gzhmu.edu.cn）。
fn host_of(url: &str) -> &str {
    url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or(url)
}

/// 用公共 DNS 的 DoH 接口把域名解析成公网地址。
/// 为什么要自己做：家里 Wi-Fi 与校园网 USB 网卡同时在线时，校园 DNS 会把校内域名
/// 解析成 10.168.x.x，而默认路由走家用路由器，这个地址根本走不出去，表现为「连不上」。
pub fn public_ip_for(host: &str) -> Option<std::net::IpAddr> {
    if std::env::var("GZHMUBOX_SELF_PUBLIC_DNS").ok().as_deref() == Some("0") {
        return None;
    }
    let cli = crate::http::blocking()
        .timeout(Duration::from_secs(6))
        .no_proxy()
        .build()
        .ok()?;
    let endpoints = ["https://dns.alidns.com/resolve", "https://doh.pub/dns-query"];
    for ep in endpoints {
        let url = format!("{ep}?name={host}&type=A");
        let Ok(resp) = cli
            .get(url)
            .header(reqwest::header::ACCEPT, "application/dns-json")
            .send()
        else {
            continue;
        };
        let body = resp.text().unwrap_or_default();
        if let Some(ip) = parse_doh_answer(&body) {
            return Some(ip);
        }
    }
    None
}

/// 解析 DoH 的 JSON 应答，只取 A 记录（CNAME 链里会混着 type=5）。
pub fn parse_doh_answer(body: &str) -> Option<std::net::IpAddr> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    v.get("Answer")?
        .as_array()?
        .iter()
        .filter(|a| a.get("type").and_then(|t| t.as_u64()) == Some(1))
        .find_map(|a| {
            a.get("data")
                .and_then(|d| d.as_str())
                .and_then(|s| s.trim().parse::<std::net::IpAddr>().ok())
        })
}

/// 校内 DNS：手机开着 VPN 时系统解析会被 VPN 的 DNS 接管，把校内域名答成公网地址。
const CAMPUS_DNS: [&str; 2] = ["10.168.188.22", "10.158.211.22"];

fn is_intranet(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => v6.is_loopback(),
    }
}

/// 系统 DNS 给的地址不是校内地址时，直接向校内 DNS 问 A 记录。
/// 不在校内网时 UDP 查询超时返回 None，继续走原来的链路。
fn campus_ip_for(host: &str) -> Option<std::net::IpAddr> {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
    let id: u16 = rand::random();
    let mut q = Vec::with_capacity(64);
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in host.split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    for srv in CAMPUS_DNS {
        let Ok(addr) = srv.parse::<Ipv4Addr>() else { continue };
        if sock.send_to(&q, SocketAddr::new(IpAddr::V4(addr), 53)).is_err() {
            continue;
        }
        let deadline = std::time::Instant::now() + Duration::from_millis(700);
        loop {
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            let _ = sock.set_read_timeout(Some(deadline - now));
            let mut buf = [0u8; 512];
            let Ok((n, from)) = sock.recv_from(&mut buf) else { break };
            if from.ip() != IpAddr::V4(addr) {
                continue;
            }
            match parse_dns_answer(&buf[..n], id) {
                Some(ip) if is_intranet(ip) => return Some(ip),
                _ => break,
            }
        }
    }
    None
}

/// 从 DNS 应答里取第一条 A 记录（CNAME 链后面的那条）。
fn parse_dns_answer(buf: &[u8], id: u16) -> Option<std::net::IpAddr> {
    use std::net::{IpAddr, Ipv4Addr};
    if buf.len() < 12 || u16::from_be_bytes([buf[0], buf[1]]) != id {
        return None;
    }
    if buf[2] & 0x80 == 0 {
        return None;
    }
    let qd = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let an = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let mut pos = 12;
    for _ in 0..qd {
        pos = skip_dns_name(buf, pos)?;
        pos += 4;
    }
    for _ in 0..an {
        pos = skip_dns_name(buf, pos)?;
        if pos + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let class = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]);
        let rdlen = u16::from_be_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlen > buf.len() {
            return None;
        }
        if rtype == 1 && class == 1 && rdlen == 4 {
            return Some(IpAddr::V4(Ipv4Addr::new(
                buf[pos],
                buf[pos + 1],
                buf[pos + 2],
                buf[pos + 3],
            )));
        }
        pos += rdlen;
    }
    None
}

fn skip_dns_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    for _ in 0..64 {
        let len = *buf.get(pos)?;
        if len == 0 {
            return Some(pos + 1);
        }
        if len & 0xC0 == 0xC0 {
            return Some(pos + 2);
        }
        pos += 1 + len as usize;
        if pos > buf.len() {
            return None;
        }
    }
    None
}

struct Http {
    cli: reqwest::blocking::Client,
    /// 备用客户端：把域名钉到公网地址。
    /// 有些人家的 Wi-Fi 与校园网 USB 网卡同时在线时，校园 DNS 会把
    /// self.gzhmu.edu.cn 解析成 10.168.x.x（内网地址），而默认路由却走家用路由器，
    /// 结果就是「域名解析得出内网 IP，但包出不去」——这里在直连失败时改走公网入口。
    alt: Option<reqwest::blocking::Client>,
    /// 一旦公网入口连通过，本次会话后续请求都优先走它（校园 DNS 现在给的是走不通的内网地址）。
    use_alt: bool,
    jar: Vec<(String, String)>,
}

impl Http {
    fn new(jar: Vec<(String, String)>) -> Result<Self, String> {
        let host = host_of(BASE);
        let sys_intranet = (host, 443u16)
            .to_socket_addrs()
            .ok()
            .map(|mut it| it.any(|a| is_intranet(a.ip())))
            .unwrap_or(false);
        // 用 GZHMUBOX_SELF_BASE 指到本地回放服务器时别碰真实 DNS
        let pin = if std::env::var_os("GZHMUBOX_SELF_BASE").is_some() || sys_intranet {
            None
        } else {
            campus_ip_for(host).map(|ip| std::net::SocketAddr::new(ip, 443))
        };
        let mut b = crate::http::blocking()
            .timeout(Duration::from_secs(timeout_secs()))
            // 连接超时单独收短：解析到内网地址却出不去的场景能立刻暴露，不必等满整轮超时
            .connect_timeout(Duration::from_secs(4))
            // 校内地址不能走代理（本机 Clash 会抢答/换证书）
            .no_proxy()
            .user_agent(UA)
            // 重定向自己跟：reqwest 自动跟随时**不会带上我们手工拼的 Cookie 头**，
            // 结果就是「登录其实成功了，但跳去 /dashboard 的那一跳没有会话，又被打回登录页」。
            .redirect(reqwest::redirect::Policy::none());
        if let Some(addr) = pin {
            dbg(format!("系统 DNS 未给校内地址，校内 DNS 解析 {host} → {}", addr.ip()));
            b = b.resolve(host, addr);
        }
        let cli = b
            .build()
            .map_err(|e| format!("构建 HTTP 客户端失败：{e}"))?;
        Ok(Http { cli, alt: None, use_alt: false, jar })
    }

    fn cookie_header(&self) -> String {
        self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")
    }

    fn absorb(&mut self, r: &reqwest::blocking::Response) {
        for v in r.headers().get_all(reqwest::header::SET_COOKIE) {
            let Ok(s) = v.to_str() else { continue };
            let Some((k, rest)) = s.split_once('=') else { continue };
            let name = k.trim().to_string();
            let val = rest.split(';').next().unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            match self.jar.iter_mut().find(|(n, _)| *n == name) {
                Some(slot) => slot.1 = val,
                None => self.jar.push((name, val)),
            }
        }
    }

    /// 发一次 GET，不跟重定向；cookie 由调用方在每次跳转时重新拼。
    /// 备用客户端：域名钉到公网地址。直连（系统 DNS）失败时用。
    fn alt_client(&mut self) -> Option<reqwest::blocking::Client> {
        if self.alt.is_none() {
            let ip = public_ip_for(host_of(BASE))?;
            let cli = crate::http::blocking()
                .timeout(Duration::from_secs(timeout_secs()))
                .connect_timeout(Duration::from_secs(8))
                .no_proxy()
                .user_agent(UA)
                .redirect(reqwest::redirect::Policy::none())
                .resolve(host_of(BASE), std::net::SocketAddr::new(ip, 443))
                .build()
                .ok()?;
            dbg(format!("直连不通，改用公网入口 {ip}"));
            self.alt = Some(cli);
        }
        self.alt.clone()
    }

    fn raw_get(&mut self, url: &str, referer: Option<&str>) -> Result<RawResp, String> {
        let ck = self.cookie_header();
        let rf = referer.map(|x| x.to_string());
        let mut last = String::new();
        let mut got: Option<reqwest::blocking::Response> = None;
        // 站点维护后常年抖动，GET 幂等，最多试 3 次（两条链路交替）
        for attempt in 0..3u32 {
            let want_alt = match attempt {
                0 => self.use_alt,
                1 => !self.use_alt,
                _ => self.use_alt,
            };
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(500));
            }
            let cli = if want_alt { self.alt_client() } else { Some(self.cli.clone()) };
            let Some(cli) = cli else { continue };
            let mut req = cli.get(url);
            if !ck.is_empty() {
                req = req.header(reqwest::header::COOKIE, ck.clone());
            }
            if let Some(r) = &rf {
                req = req.header(reqwest::header::REFERER, r.clone());
            }
            match req.send() {
                Ok(resp) => {
                    if want_alt {
                        self.use_alt = true;
                    }
                    got = Some(resp);
                    break;
                }
                Err(e) => {
                    last = err_chain(&e);
                    if !e.is_connect() {
                        break;
                    }
                }
            }
        }
        let r = got.ok_or_else(|| {
            format!(
                "连不上自助服务（{BASE}）：{last}（直连与公网入口都不通，单次等 {} 秒；在校外要连学校 VPN）",
                timeout_secs()
            )
        })?;
        self.absorb(&r);
        let status = r.status().as_u16();
        let location = r
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let bytes = r.bytes().map_err(|e| e.to_string())?.to_vec();
        Ok(RawResp { status, location, bytes, url: url.to_string() })
    }

    /// 发一次 POST，不跟重定向。
    fn post_raw(
        &mut self,
        url: &str,
        fields: &[(String, String)],
        referer: Option<&str>,
    ) -> Result<RawResp, String> {
        let body = form_encode(fields);
        let primary = if self.use_alt { self.alt_client() } else { None };
        let mut req = primary
            .unwrap_or_else(|| self.cli.clone())
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body);
        let ck = self.cookie_header();
        if !ck.is_empty() {
            req = req.header(reqwest::header::COOKIE, ck);
        }
        if let Some(r) = referer {
            req = req.header(reqwest::header::REFERER, r);
        }
        let r = match req.send() {
            Ok(r) => r,
            // 连接都没建立才算安全重试；已经发出去的请求绝不重发
            Err(e) if e.is_connect() => {
                let ck2 = self.cookie_header();
                let alt = self
                    .alt_client()
                    .ok_or_else(|| format!("提交失败：{}", err_chain(&e)))?;
                let mut req2 = alt
                    .post(url)
                    .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(form_encode(fields));
                if !ck2.is_empty() {
                    req2 = req2.header(reqwest::header::COOKIE, ck2);
                }
                if let Some(rf) = referer {
                    req2 = req2.header(reqwest::header::REFERER, rf);
                }
                req2.send().map_err(|e2| format!("提交失败：{}", err_chain(&e2)))?
            }
            Err(e) => return Err(format!("提交失败：{}", err_chain(&e))),
        };
        self.absorb(&r);
        let status = r.status().as_u16();
        let location = r
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let bytes = r.bytes().map_err(|e| e.to_string())?.to_vec();
        Ok(RawResp { status, location, bytes, url: url.to_string() })
    }

    /// GET 并跟着 3xx 走（最多 6 跳），每一跳都重新带上最新 cookie。
    fn get(&mut self, path: &str) -> Result<Page, String> {
        let mut url = abs(path);
        for _ in 0..6 {
            let r = self.raw_get(&url, None)?;
            if (300..400).contains(&r.status) && !r.location.is_empty() {
                url = follow_url(&r.url, &r.location);
                dbg(format!("  ↳ {} → {url}", r.status));
                continue;
            }
            if r.status >= 400 {
                return Err(http_hint(r.status));
            }
            let body = r.text();
            if is_maintenance(&body) {
                return Err(http_hint(483));
            }
            return Ok(Page { body, url: r.url });
        }
        Err("自助服务重定向次数太多".to_string())
    }

    fn get_bytes(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let mut url = abs(path);
        for _ in 0..6 {
            let r = self.raw_get(&url, None)?;
            if (300..400).contains(&r.status) && !r.location.is_empty() {
                url = follow_url(&r.url, &r.location);
                continue;
            }
            if r.status >= 400 {
                return Err(format!("下载验证码失败：{re}", re = http_hint(r.status)));
            }
            return Ok(r.bytes);
        }
        Err("下载验证码失败：重定向次数太多".to_string())
    }

    /// 提表单，然后按浏览器的规矩跟 302（POST → GET）。
    fn post(&mut self, path: &str, fields: &[(String, String)], referer: Option<&str>) -> Result<Page, String> {
        let r = self.post_raw(&abs(path), fields, referer)?;
        if (300..400).contains(&r.status) && !r.location.is_empty() {
            let mut url = follow_url(&r.url, &r.location);
            for _ in 0..5 {
                let x = self.raw_get(&url, None)?;
                if (300..400).contains(&x.status) && !x.location.is_empty() {
                    url = follow_url(&x.url, &x.location);
                    continue;
                }
                if x.status >= 400 {
                    return Err(http_hint(x.status));
                }
                let body = x.text();
                if is_maintenance(&body) {
                    return Err(http_hint(483));
                }
                return Ok(Page { body, url: x.url });
            }
            return Err("自助服务重定向次数太多".to_string());
        }
        if r.status >= 400 {
            return Err(http_hint(r.status));
        }
        let body = r.text();
        if is_maintenance(&body) {
            return Err(http_hint(483));
        }
        Ok(Page { body, url: r.url })
    }

    /// 登录：**不跟重定向**，直接看 302 的 Location 判断成败。
    fn post_noredirect(
        &mut self,
        path: &str,
        fields: &[(String, String)],
        referer: Option<&str>,
    ) -> Result<RawResp, String> {
        self.post_raw(&abs(path), fields, referer)
    }
}

/// 483 是学校自定义的「网站升级维护中」状态码（nginx 直接返回维护页）。
fn is_maintenance(body: &str) -> bool {
    body.contains("网站升级维护中") || body.contains("系统升级维护中")
}

/// 把状态码翻译成能看懂的提示，服务端原文一起带上。
fn http_hint(status: u16) -> String {
    match status {
        483 => "自助服务正在维护（HTTP 483：网站升级维护中，暂时无法访问），请稍后再试".to_string(),
        502 | 503 | 504 => format!("自助服务暂时不可用（HTTP {status}），请稍后再试"),
        403 => "自助服务拒绝了访问（HTTP 403），在校外请先连学校 VPN".to_string(),
        404 => "自助服务接口路径不对（HTTP 404），站点可能改版了".to_string(),
        s => format!("自助服务返回 HTTP {s}"),
    }
}

/// 相对 Location → 绝对地址。
fn resolve(base: &str, loc: &str) -> String {
    let loc = loc.trim();
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return loc.to_string();
    }
    let origin = match base.find("://") {
        Some(i) => match base[i + 3..].find('/') {
            Some(j) => &base[..i + 3 + j],
            None => base,
        },
        None => BASE,
    };
    if loc.starts_with('/') {
        format!("{origin}{loc}")
    } else {
        let dir = match base.rfind('/') {
            Some(i) => base[..=i].to_string(),
            None => format!("{origin}/"),
        };
        format!("{dir}{loc}")
    }
}

/// 站点 302 的 Location 偶尔回 http://self.gzhmu.edu.cn/...；钉了校内 IP 的客户端
/// 会把明文 HTTP 直接发到 443，服务器回 400。本机只走 HTTPS，跳转一律升级。
fn follow_url(base: &str, loc: &str) -> String {
    let url = resolve(base, loc);
    let host = host_of(BASE);
    let plain = format!("http://{host}");
    if url == plain {
        return format!("https://{host}");
    }
    if let Some(rest) = url.strip_prefix(&format!("{plain}/")) {
        return format!("https://{host}/{rest}");
    }
    url
}

/// reqwest 的 Display 只有最外层一句，真正的原因在 source 链里，拼出来好排查。
fn err_chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut out = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        let t = s.to_string();
        if !t.is_empty() && !out.contains(&t) {
            out.push_str("；");
            out.push_str(&t);
        }
        src = s.source();
    }
    out
}

fn abs(path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    // 调试用：GZHMUBOX_SELF_BASE 可以把请求指到本地回放服务器上（站点维护时用来验流程）
    if let Ok(b) = std::env::var("GZHMUBOX_SELF_BASE") {
        if !b.trim().is_empty() {
            return format!("{}{}", b.trim().trim_end_matches('/'), path);
        }
    }
    format!("{BASE}{path}")
}

/// `application/x-www-form-urlencoded` 编码。
///
/// 不用 `reqwest` 的 `.form()`：那要开 `form` feature（会往依赖树里加东西），
/// 这里只有六七个字段，自己编码还能写单测。
pub fn form_encode(fields: &[(String, String)]) -> String {
    fn enc(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for b in s.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
        out
    }
    fields
        .iter()
        .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// 排障开关：GZHMUBOX_SELF_DEBUG=1 时把请求过程打到 stderr（不含密码）。
fn dbg(msg: impl AsRef<str>) {
    if std::env::var_os("GZHMUBOX_SELF_DEBUG").is_some() {
        eprintln!("[selfsvc] {}", msg.as_ref());
    }
}

fn rand_t() -> String {
    format!("{:.10}", rand::random::<f64>())
}

/// 拿会话做一件事：进出都把 cookie 记到进程内 + 落盘。
fn with_http<T>(f: impl FnOnce(&mut Http) -> Result<T, String>) -> Result<T, String> {
    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if !s.loaded {
        s.jar = load_saved_jar();
        s.loaded = true;
    }
    let mut h = Http::new(s.jar.clone())?;
    let out = f(&mut h);
    if h.jar != s.jar {
        s.jar = h.jar.clone();
        save_jar(&s.jar);
    }
    out
}

/// 当前进程里是不是已经有会话 cookie。
pub fn has_session() -> bool {
    let s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if s.loaded {
        !s.jar.is_empty()
    } else {
        !load_saved_jar().is_empty()
    }
}

/// 丢掉会话（退出登录）。
pub fn logout() {
    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    s.jar.clear();
    s.loaded = true;
    let _ = std::fs::remove_file(session_file());
}

fn is_login_page(p: &Page) -> bool {
    (p.url.contains("/login") && p.body.contains("name=\"checkcode\""))
        || p.body.contains("id=\"password\"") && p.body.contains("id=\"account\"")
}

// ---------------------------------------------------------------------------
// 登录
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct LoginForm {
    pub action: String,
    pub checkcode: String,
}

/// 从登录页里抓表单 action 与 checkcode。
pub fn parse_login_form(html: &str) -> Option<LoginForm> {
    let re = regex::Regex::new(r#"action="([^"]+)""#).ok()?;
    let action = re.captures(html)?.get(1)?.as_str().to_string();
    let checkcode = parse_checkcode(html)?;
    Some(LoginForm { action, checkcode })
}

fn parse_checkcode(html: &str) -> Option<String> {
    let re = regex::Regex::new(r#"name="checkcode"[^>]{0,80}?value="([^"]*)""#).ok()?;
    if let Some(c) = re.captures(html) {
        return Some(c.get(1)?.as_str().to_string());
    }
    // 属性顺序反过来时（value 在 name 前面）
    let re2 = regex::Regex::new(r#"value="([^"]*)"[^>]{0,80}?name="checkcode""#).ok()?;
    Some(re2.captures(html)?.get(1)?.as_str().to_string())
}

/// 失败页里的提示语：`})('验证码错误！');`
pub fn parse_login_error(html: &str) -> Option<String> {
    let re = regex::Regex::new(r#"\}\)\('([^']{1,60})'\)"#).ok()?;
    if let Some(c) = re.captures(html) {
        let t = c.get(1)?.as_str().trim().to_string();
        if !t.is_empty() {
            return Some(t);
        }
    }
    // 兜底：正文里出现过的错误关键词
    for kw in ["验证码错误", "验证码不正确", "密码错误", "密码不正确", "账号不存在", "账号被锁定", "账号已停用"] {
        if html.contains(kw) {
            return Some(kw.to_string());
        }
    }
    None
}

fn is_captcha_error(msg: &str) -> bool {
    msg.contains("验证码")
}

/// 明确的账号/密码类错误：这类重试没意义，直接报给用户。
fn is_credential_error(msg: &str) -> bool {
    ["密码", "账号", "帐号", "用户不存在", "被锁定", "已停用"]
        .iter()
        .any(|k| msg.contains(k))
        && !msg.contains("验证码")
}

/// 登录表单的字段（顺序按站点页面来的）。
pub fn login_form(account: &str, password: &str, code: &str, checkcode: &str) -> Vec<(String, String)> {
    vec![
        ("account".into(), account.to_string()),
        ("password".into(), password.to_string()),
        ("code".into(), code.to_lowercase()),
        ("checkcode".into(), checkcode.to_string()),
        // 蜜罐字段：必须留空，填了会被当成机器人
        ("foo".into(), String::new()),
        ("bar".into(), String::new()),
    ]
}

fn login_page(h: &mut Http) -> Result<LoginForm, String> {
    let p = h.get(LOGIN_PAGE)?;
    let f = parse_login_form(&p.body)
        .ok_or_else(|| "登录页里没找到表单 action（站点结构可能变了）".to_string())?;
    dbg(format!("登录页 → {}，action={} checkcode={}", p.url, f.action, f.checkcode));
    Ok(f)
}

fn fetch_captcha(h: &mut Http) -> Result<Vec<u8>, String> {
    let b = h.get_bytes(&format!("/login/randomCode?t={}", rand_t()))?;
    if std::env::var_os("GZHMUBOX_SELF_DEBUG").is_some() {
        let _ = std::fs::write(std::env::temp_dir().join("gzhmubox-captcha.png"), &b);
        dbg(format!("验证码图 {} 字节", b.len()));
    }
    Ok(b)
}

fn data_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
}

/// 提交一次登录。成功返回 Ok(())，失败把服务端原文带回来。
fn post_login(h: &mut Http, form: &LoginForm, account: &str, password: &str, code: &str) -> Result<(), String> {
    let fields = login_form(account, password, code, &form.checkcode);
    let referer = format!("{BASE}{LOGIN_PAGE}");
    if std::env::var_os("GZHMUBOX_SELF_DEBUG").is_some() {
        // 密码在报文里是百分号编码的，逐字段遮掉再打，避免漏出来
        let masked: Vec<(String, String)> = fields
            .iter()
            .map(|(k, v)| {
                if k == "password" {
                    (k.clone(), "***".to_string())
                } else {
                    (k.clone(), v.clone())
                }
            })
            .collect();
        dbg(format!("报文：{}", form_encode(&masked)));
    }
    let r = h.post_noredirect(&form.action, &fields, Some(&referer))?;
    dbg(format!("POST {} code={code} → HTTP {} Location=[{}]", form.action, r.status, r.location));
    if r.location.contains("/dashboard") {
        return Ok(());
    }
    if r.status >= 400 {
        // 483 是站点的限流/封锁码，别当成密码错
        return Err(format!("自助服务拒绝了登录请求（HTTP {}），可能是登录太频繁被临时限制，过几分钟再试", r.status));
    }
    // 失败时提示写在重定向后的登录页里，POST 的 body 里也可能是；两边都翻一下
    let mut msg = parse_login_error(&r.text());
    if msg.is_none() {
        if let Ok(p) = h.get(LOGIN_PAGE) {
            msg = parse_login_error(&p.body);
        }
    }
    if std::env::var_os("GZHMUBOX_SELF_DEBUG").is_some() {
        let _ = std::fs::write(std::env::temp_dir().join("gzhmubox-login-fail.html"), r.text());
    }
    dbg(format!("登录失败提示：{msg:?}"));
    Err(msg.unwrap_or_else(|| "登录没成功（服务端没给提示：验证码可能没认对，也可能账号密码变了）".to_string()))
}

fn success_login(h: &mut Http) -> SelfLogin {
    let status = status_in(h).ok();
    SelfLogin {
        ok: true,
        need_captcha: false,
        captcha_png: None,
        message: "登录成功".to_string(),
        status,
    }
}

fn captcha_required(h: &mut Http, message: String) -> Result<SelfLogin, String> {
    // 失败后会话里的 checkcode 已经换了，重新取一张图给前端。
    // 取图本身失败（网络/被限流）也不能把原来的失败原因吞掉，所以这里只降级不报错。
    let png = login_page(h).ok().and_then(|_| fetch_captcha(h).ok());
    Ok(SelfLogin {
        ok: false,
        need_captcha: true,
        captcha_png: png.map(|b| data_url(&b)),
        message,
        status: None,
    })
}

/// 登录。`captcha` 为空时自动识别验证码（最多换 4 张图）；识别不出来就回一张新图让前端让用户填。
pub fn login(account: &str, password: &str, captcha: Option<&str>) -> Result<SelfLogin, String> {
    if account.trim().is_empty() {
        return Err("账号不能为空".to_string());
    }
    if password.is_empty() {
        return Err("密码不能为空".to_string());
    }
    let account = account.trim().to_string();
    let password = password.to_string();
    let manual = captcha.map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty());

    with_http(move |h| {
        if let Some(code) = manual {
            let form = login_page(h)?;
            return match post_login(h, &form, &account, &password, &code) {
                Ok(()) => Ok(success_login(h)),
                Err(msg) => captcha_required(h, msg),
            };
        }

        let mut last = String::from("验证码识别失败，请手动填写");
        for attempt in 0..4 {
            if attempt > 0 {
                // 站点对连续登录有节流（实测刷太快会回 483），每次之间缓一下
                std::thread::sleep(Duration::from_millis(400));
            }
            let form = login_page(h)?;
            let png = fetch_captcha(h)?;
            let cands = ocr_captcha(&png);
            dbg(format!("验证码候选：{cands:?}"));
            if cands.is_empty() {
                return Ok(SelfLogin {
                    ok: false,
                    need_captcha: true,
                    captcha_png: Some(data_url(&png)),
                    message: "认不出验证码（tesseract 不可用或图太糊），请手动填写".to_string(),
                    status: None,
                });
            }
            for code in cands.iter().take(2) {
                match post_login(h, &form, &account, &password, code) {
                    Ok(()) => return Ok(success_login(h)),
                    Err(msg) => {
                        // 密码错之类：再试也没用，直接把图给前端
                        if !is_captcha_error(&msg) {
                            return captcha_required(h, msg);
                        }
                        last = msg;
                    }
                }
            }
        }
        captcha_required(h, format!("自动识别验证码连试 4 张都没对（{last}），请手动填写"))
    })
}

/// 会话过期时用本机保存的密码重登一次。
fn relogin(h: &mut Http) -> Result<(), String> {
    let (account, password) = saved_credentials()?;
    let mut last = String::new();
    // 只试 2 张图：学校对连续登录失败有限制，试太多容易被临时封
    for _ in 0..2 {
        let form = login_page(h)?;
        let png = fetch_captcha(h)?;
        for code in ocr_captcha(&png).into_iter().take(2) {
            match post_login(h, &form, &account, &password, &code) {
                Ok(()) => return Ok(()),
                Err(msg) => {
                    // 只有明确是账号/密码问题才立刻放弃；没给提示的多半是验证码
                    // 没认对，继续换图重试，别一上来就报「密码不对」。
                    if is_credential_error(&msg) {
                        return Err(format!("自动重登失败：{msg}"));
                    }
                    last = msg;
                }
            }
        }
    }
    Err(format!("会话过期了，自动重登也没过验证码（{last}），请手动重新登录"))
}

/// 取一页；如果被弹回登录页，重登一次再取。
fn api(h: &mut Http, path: &str) -> Result<Page, String> {
    let p = h.get(path)?;
    if is_login_page(&p) {
        relogin(h)?;
        return h.get(path);
    }
    Ok(p)
}

/// 取一张新验证码（前端让用户填的那种）：
/// 先访问一次登录页把会话建起来，再取图，返回整串 data URL。
pub fn fresh_captcha() -> Result<String, String> {
    with_http(|h| {
        let _ = login_page(h)?;
        let png = fetch_captcha(h)?;
        Ok(data_url(&png))
    })
}

// ---------------------------------------------------------------------------
// HTML 解析小工具
// ---------------------------------------------------------------------------

fn re_label(label: &str) -> String {
    // 站点把标签写成「状　　态：」「账　　号：」（中间是全角空格），
    // 所以字与字之间统一放宽成"任意空白"，调用方写「状态：」也能命中。
    let mut pat = String::new();
    let mut first = true;
    for c in label.chars() {
        if c.is_whitespace() || c == '\u{3000}' {
            continue;
        }
        if !first {
            pat.push_str(r"[\s\u{3000}]*");
        }
        first = false;
        if "\\^$.*+?()[]{}|".contains(c) {
            pat.push('\\');
        }
        pat.push(c);
    }
    pat
}

/// 找 `标签：` 后面第一段可见文字（跳过中间的空标签）。
fn text_after_label(html: &str, label: &str) -> Option<String> {
    let pat = format!(r"{}[\s\u{{3000}}]*</label>", re_label(label));
    let re = regex::Regex::new(&pat).ok()?;
    let m = re.find(html)?;
    let tail = &html[m.end()..];
    let tail = &tail[..tail.len().min(600)];
    let re2 = regex::Regex::new(r">\s*([^<>]{1,80}?)\s*<").ok()?;
    for cap in re2.captures_iter(tail) {
        let t = cap.get(1)?.as_str().replace('\u{3000}', "");
        let t = t.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    None
}

/// 页面里内嵌的整段账号 JSON：`})({...});`
pub fn parse_user_blob(html: &str) -> Option<serde_json::Value> {
    // 站点是 `})({...});`，但模板换行后可能变成 `})\n({`，两种都认
    let re = regex::Regex::new(r"\}\)\s*\(\s*\{").ok()?;
    let m = re.find(html)?;
    let s = &html[m.end() - 1..];
    let mut de = serde_json::Deserializer::from_str(s);
    let v = serde_json::Value::deserialize(&mut de).ok()?;
    if v.is_object() {
        Some(v)
    } else {
        None
    }
}

/// csrftoken：页面里几种写法都试一遍，最后退到"页面里第一个 UUID"。
pub fn extract_token(html: &str) -> Option<String> {
    let pats = [
        r#"var\s+AJAXCSRFTOKEN\s*=\s*['"]([0-9a-fA-F-]{36})['"]"#,
        r#"AJAXCSRFTOKEN['"]?\s*[:=]\s*['"]([0-9a-fA-F-]{36})['"]"#,
        r#"csrfToken['"]?\s*[:=]\s*['"]([0-9a-fA-F-]{36})['"]"#,
        r#"name=["']csrftoken["'][^>]{0,60}?value=["']([0-9a-fA-F-]{36})["']"#,
        r#"value=["']([0-9a-fA-F-]{36})["'][^>]{0,60}?name=["']csrftoken["']"#,
    ];
    for p in pats {
        let Ok(re) = regex::Regex::new(p) else { continue };
        if let Some(c) = re.captures(html) {
            if let Some(m) = c.get(1) {
                return Some(m.as_str().to_string());
            }
        }
    }
    let re = regex::Regex::new(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}").ok()?;
    re.find(html).map(|m| m.as_str().to_string())
}

/// 计费周期那两个日期（`2026-11-01 至 2026-12-01`）。
pub fn parse_period(html: &str) -> (String, String) {
    let pat = format!(r"{}", re_label("计费周期："));
    let Some(re) = regex::Regex::new(&pat).ok() else { return (String::new(), String::new()) };
    let Some(m) = re.find(html) else { return (String::new(), String::new()) };
    let tail = &html[m.end()..];
    let tail = &tail[..tail.len().min(800)];
    let re2 = match regex::Regex::new(r"\d{4}-\d{2}-\d{2}") {
        Ok(r) => r,
        Err(_) => return (String::new(), String::new()),
    };
    let dates: Vec<String> = re2.find_iter(tail).map(|x| x.as_str().to_string()).collect();
    match dates.len() {
        0 => (String::new(), String::new()),
        1 => (dates[0].clone(), dates[0].clone()),
        _ => (dates[0].clone(), dates[1].clone()),
    }
}

/// 详细资料页里的电子邮箱输入框。
pub fn parse_email(html: &str) -> String {
    let Ok(re) = regex::Regex::new(r#"id="userEmail"[\s\S]{0,400}?value="([^"]*)""#) else {
        return String::new();
    };
    re.captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .unwrap_or_default()
}

/// 详细资料页里的「本月时长（分钟）」。
pub fn parse_month_minutes(html: &str) -> Option<i64> {
    text_after_label(html, "本月时长：")?
        .split_whitespace()
        .next()?
        .parse::<i64>()
        .ok()
}

/// 密保问题页的可靠判定：`已设置` / `未设置` / `未知`。
///
/// 站点不保证回显，所以分三层看：
///   1. 页面明说「密保问题已设置」；
///   2. 下拉里 `selected` 的是非占位项（value 非空非 0，或选项文本本身是问题）；
///   3. 回填的 `input[name=questionN/answerN]` 或 `textarea` 有内容。
/// 三层都没命中且页面连 question 控件都没有 → `未知`，不再武断报「未设置」。
pub fn parse_question_state(html: &str) -> String {
    if html.contains("密保问题已设置") || html.contains("已设置密保") {
        return "已设置".to_string();
    }
    let marker = ["question1", "question2", "question3", "answer1"].iter().any(|n| {
        html.contains(&format!("name=\"{n}\""))
            || html.contains(&format!("name='{n}'"))
            || html.contains(&format!("id=\"{n}\""))
            || html.contains(&format!("id='{n}'"))
    });

    let mut set = false;
    if let Ok(re) = regex::Regex::new(r"(?is)<option([^>]*)>([^<]*)</option>") {
        for cap in re.captures_iter(html) {
            let attrs = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            if !attrs.to_ascii_lowercase().contains("selected") {
                continue;
            }
            let text = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
            let placeholder = text.is_empty()
                || text.contains("请选择")
                || text.contains("选择问题")
                || text.contains("不设置");
            if placeholder {
                continue;
            }
            let val = attr_value(attrs, "value").unwrap_or_default();
            if (!val.is_empty() && val != "0") || text.chars().count() >= 4 {
                set = true;
                break;
            }
        }
    }
    if !set {
        if let Ok(re) = regex::Regex::new(r"(?is)<(?:input|textarea)\b([^>]*)>") {
            for cap in re.captures_iter(html) {
                let attrs = cap.get(1).map(|m| m.as_str()).unwrap_or("");
                let name = attr_value(attrs, "name").unwrap_or_default();
                if !(name.starts_with("question") || name.starts_with("answer")) {
                    continue;
                }
                if let Some(v) = attr_value(attrs, "value") {
                    if !v.is_empty() && v != "0" {
                        set = true;
                        break;
                    }
                }
            }
        }
    }
    if !set {
        if let Ok(re) = regex::Regex::new(
            r#"(?is)<textarea\b[^>]*name=["']?(?:answer|question)[123]["']?[^>]*>([^<]*)</textarea>"#,
        ) {
            for cap in re.captures_iter(html) {
                if !cap.get(1).map(|m| m.as_str()).unwrap_or("").trim().is_empty() {
                    set = true;
                    break;
                }
            }
        }
    }
    if set {
        return "已设置".to_string();
    }
    if marker {
        "未设置".to_string()
    } else {
        "未知".to_string()
    }
}

/// 兼容旧调用：只要不是明确「已设置」就是 false。
pub fn parse_has_question(html: &str) -> bool {
    parse_question_state(html) == "已设置"
}

/// 从一段 HTML 属性串里取值：`data-package="241"` / `class='x'` 都认。
fn attr_value(attrs: &str, name: &str) -> Option<String> {
    let pat = format!(
        r#"(?is)\b{}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#,
        regex::escape(name)
    );
    let re = regex::Regex::new(&pat).ok()?;
    let cap = re.captures(attrs)?;
    cap.get(1)
        .or_else(|| cap.get(2))
        .or_else(|| cap.get(3))
        .map(|m| m.as_str().trim().to_string())
}

/// 去标签、解几个常见实体、压空白。
fn strip_tags(s: &str) -> String {
    let Ok(re) = regex::Regex::new(r"(?is)<[^>]*>") else { return s.to_string() };
    let t = re.replace_all(s, " ");
    crate::parser::unescape_html(&t)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// JSON 解析
// ---------------------------------------------------------------------------

fn num(v: &serde_json::Value) -> f64 {
    match v {
        serde_json::Value::Number(n) => n.as_f64().unwrap_or(0.0),
        serde_json::Value::String(s) => s.trim().parse::<f64>().unwrap_or(0.0),
        serde_json::Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        _ => 0.0,
    }
}

fn sval(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn head(raw: &str) -> String {
    raw.chars().take(160).collect::<String>().replace('\n', " ")
}

fn ms_to_ts(ms: f64) -> String {
    if ms <= 0.0 {
        return String::new();
    }
    match chrono::Local.timestamp_millis_opt(ms as i64).single() {
        Some(dt) => dt.format("%Y-%m-%d %H:%M:%S").to_string(),
        None => String::new(),
    }
}

fn ms_to_date(ms: f64) -> String {
    if ms <= 0.0 {
        return String::new();
    }
    match chrono::Local.timestamp_millis_opt(ms as i64).single() {
        Some(dt) => dt.format("%Y-%m-%d").to_string(),
        None => String::new(),
    }
}

fn get_num(v: &serde_json::Value, key: &str) -> f64 {
    v.get(key).map(num).unwrap_or(0.0)
}

fn get_str(v: &serde_json::Value, key: &str) -> String {
    v.get(key).map(sval).unwrap_or_default()
}

/// 上网记录：`{"total":N,"rows":[{loginTime,...}]}`。
pub fn parse_online(raw: &str) -> Result<SelfPage<SelfOnline>, String> {
    let v: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| format!("上网记录接口返回的不是 JSON：{}", head(raw)))?;
    if v.get("rows").is_none() {
        return Err(format!("上网记录接口报错：{}", head(raw)));
    }
    let total = get_num(&v, "total") as i64;
    let rows = v
        .get("rows")
        .and_then(|r| r.as_array())
        .map(|a| {
            a.iter()
                .map(|r| SelfOnline {
                    login_at: ms_to_ts(get_num(r, "loginTime")),
                    logout_at: ms_to_ts(get_num(r, "logoutTime")),
                    minutes: get_num(r, "time") as i64,
                    flow_mb: get_num(r, "flow"),
                    up_mb: get_num(r, "internetUpFlow"),
                    down_mb: get_num(r, "internetDownFlow"),
                    mac: get_str(r, "macAddress"),
                    nas_ip: get_str(r, "nasIp"),
                    money: get_num(r, "costMoney"),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(SelfPage { total, rows })
}

/// 历史账单：`{"summary":{...},"rows":[[start,end,plan,money,?,minutes,flow,ts],...]}`。
pub fn parse_bills(raw: &str) -> Result<SelfBills, String> {
    let v: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| format!("账单接口返回的不是 JSON：{}", head(raw)))?;
    if v.get("rows").is_none() && v.get("summary").is_none() {
        return Err(format!("账单接口报错：{}", head(raw)));
    }
    let s = v.get("summary").cloned().unwrap_or(serde_json::Value::Null);
    let summary = SelfBillSummary {
        use_time_min: get_num(&s, "USETIME"),
        use_flow_mb: get_num(&s, "USEFLOW"),
        use_money: get_num(&s, "USEDMONEY"),
        base_money: get_num(&s, "USEBASEMONEY"),
    };
    let mut rows = Vec::new();
    if let Some(arr) = v.get("rows").and_then(|r| r.as_array()) {
        for r in arr {
            let Some(a) = r.as_array() else { continue };
            let at = |i: usize| a.get(i).cloned().unwrap_or(serde_json::Value::Null);
            rows.push(SelfBillRow {
                start: ms_to_date(num(&at(0))),
                end: ms_to_date(num(&at(1))),
                plan: sval(&at(2)),
                money: num(&at(3)),
                minutes: num(&at(5)),
                flow_mb: num(&at(6)),
            });
        }
    }
    Ok(SelfBills { summary, rows })
}

/// 充值明细：本人没充过值时服务端返回 `{}`（不是 total=0），要当空列表。
pub fn parse_payments(raw: &str) -> Result<SelfPage<SelfPayment>, String> {
    let t = raw.trim();
    if t.is_empty() || t == "{}" {
        return Ok(SelfPage { total: 0, rows: Vec::new() });
    }
    let v: serde_json::Value =
        serde_json::from_str(t).map_err(|_| format!("充值明细接口返回的不是 JSON：{}", head(raw)))?;
    let total = get_num(&v, "total") as i64;
    let mut rows = Vec::new();
    if let Some(arr) = v.get("rows").and_then(|r| r.as_array()) {
        for r in arr {
            let Some(a) = r.as_array() else { continue };
            let at = |i: usize| a.get(i).cloned().unwrap_or(serde_json::Value::Null);
            let note = sval(&at(4));
            rows.push(SelfPayment {
                at: ms_to_ts(num(&at(0))),
                amount: num(&at(2)),
                way: sval(&at(1)),
                note: if note.trim().is_empty() { sval(&at(3)) } else { note },
            });
        }
    }
    Ok(SelfPage { total, rows })
}

/// 设备列表：`{"total":1,"rows":[["0","MAC","备注","绑定时间","IP"]]}`。
pub fn parse_devices(raw: &str) -> Result<Vec<SelfDevice>, String> {
    let v: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| format!("设备接口返回的不是 JSON：{}", head(raw)))?;
    let Some(arr) = v.get("rows").and_then(|r| r.as_array()) else {
        return Err(format!("设备接口报错：{}", head(raw)));
    };
    Ok(arr
        .iter()
        .filter_map(|r| r.as_array())
        .map(|a| {
            let at = |i: usize| a.get(i).cloned().unwrap_or(serde_json::Value::Null);
            SelfDevice {
                mac: sval(&at(1)),
                comment: sval(&at(2)),
                bind_at: sval(&at(3)),
                ip: sval(&at(4)),
            }
        })
        .collect())
}

/// 换购页的套餐卡：`<a class="pick-card" data-package="241">10元包 25600MB</a>`。
///
/// **未真机验证**（2026-11-18 起站点 483 维护）：站点结构变化时宁可返回空，
/// 也不写死 `serid=241`。
pub fn parse_plans(html: &str) -> Vec<SelfPlan> {
    let Ok(re) = regex::Regex::new(r"(?is)<a\b([^>]*\bpick-card\b[^>]*)>([\s\S]*?)</a>") else {
        return Vec::new();
    };
    let mut out: Vec<SelfPlan> = Vec::new();
    for cap in re.captures_iter(html) {
        let attrs = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let inner = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        // 站点的套餐 id 可能叫 data-package，也可能是 data-serid / data-id
        let serid = attr_value(attrs, "data-package")
            .or_else(|| attr_value(attrs, "data-serid"))
            .or_else(|| attr_value(attrs, "data-id"))
            .unwrap_or_default();
        if serid.is_empty() || out.iter().any(|p| p.serid == serid) {
            continue;
        }
        let text = strip_tags(inner);
        let name = attr_value(attrs, "data-name")
            .or_else(|| attr_value(attrs, "data-title"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if text.is_empty() {
                    format!("套餐 {serid}")
                } else {
                    text.clone()
                }
            });
        let price_yuan = attr_value(attrs, "data-money")
            .or_else(|| attr_value(attrs, "data-price"))
            .or_else(|| attr_value(attrs, "data-amount"))
            .and_then(|s| s.trim_end_matches(['元', ' ']).parse::<f64>().ok())
            .or_else(|| first_number(&text, r"(\d+(?:\.\d+)?)\s*元"))
            .unwrap_or(0.0);
        let flow_mb = attr_value(attrs, "data-flow")
            .or_else(|| attr_value(attrs, "data-flowmb"))
            .or_else(|| attr_value(attrs, "data-size"))
            .and_then(|s| parse_flow_mb(&s))
            .or_else(|| {
                let re_flow =
                    regex::Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*(GB|G|MB|M)\b").ok()?;
                let c = re_flow.captures(&text)?;
                let n = c.get(1)?.as_str().parse::<f64>().ok()?;
                let unit = c.get(2)?.as_str().to_ascii_uppercase();
                Some(if unit.starts_with('G') { n * 1024.0 } else { n })
            })
            .unwrap_or(0.0);
        out.push(SelfPlan { serid, name, price_yuan, flow_mb });
    }
    out
}

fn first_number(s: &str, pat: &str) -> Option<f64> {
    let re = regex::Regex::new(pat).ok()?;
    re.captures(s)?.get(1)?.as_str().parse::<f64>().ok()
}

fn parse_flow_mb(s: &str) -> Option<f64> {
    let t = s.trim();
    let n = t.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' ').parse::<f64>().ok()?;
    let u = t.to_ascii_uppercase();
    Some(if u.ends_with('G') || u.ends_with("GB") { n * 1024.0 } else { n })
}

/// 写操作统一返回：`{"state":"success|fail","message":"…"}`（有的接口用 `data`）。
pub fn parse_state_msg(raw: &str) -> (bool, String) {
    let t = raw.trim();
    if t.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
            let ok = v.get("state").and_then(|s| s.as_str()).map(|s| s == "success").unwrap_or(false);
            let msg = v
                .get("message")
                .and_then(|m| m.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
                .or_else(|| {
                    v.get("data")
                        .and_then(|d| d.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| s.to_string())
                })
                .unwrap_or_default();
            if !msg.is_empty() {
                return (ok, msg);
            }
            return (ok, if ok { "操作成功".to_string() } else { "操作失败（服务端没给原因）".to_string() });
        }
    }
    if t.contains("成功") {
        (true, "操作成功".to_string())
    } else {
        (false, if t.is_empty() { "服务端没有返回内容".to_string() } else { head(t) })
    }
}

// ---------------------------------------------------------------------------
// 写接口的报文拼装（纯函数，单测就测这些）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct FormReq {
    pub url: String,
    pub fields: Vec<(String, String)>,
    pub referer: String,
}

fn form_req(path: &str, fields: Vec<(&str, String)>, referer: &str) -> FormReq {
    FormReq {
        url: abs(path),
        fields: fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        referer: referer.to_string(),
    }
}

fn check_flag(flag: i32, what: &str) -> Result<String, String> {
    match flag {
        // 页面上 disableRightNow = "1"（立即）、disableNextBillDate = "2"（下个计费周期）
        1 => Ok("1".to_string()),
        2 => Ok("2".to_string()),
        other => Err(format!("{what}只能是 1（立即）或 2（预约），收到 {other}")),
    }
}

/// 报停：`POST /service/stop`，`ajaxCsrfToken` + `flag` + `t`。
pub fn stop_req(token: &str, flag: i32) -> Result<FormReq, String> {
    let f = check_flag(flag, "报停方式")?;
    Ok(form_req(
        "/service/stop",
        vec![
            ("ajaxCsrfToken", token.to_string()),
            ("flag", f),
            ("t", rand_t()),
        ],
        &format!("{BASE}/service/goStop"),
    ))
}

/// 撤回报停：`POST /service/undoStop`，只带 `ajaxCsrfToken`。
pub fn undo_stop_req(token: &str) -> FormReq {
    form_req(
        "/service/undoStop",
        vec![("ajaxCsrfToken", token.to_string())],
        &format!("{BASE}/service/goStop"),
    )
}

/// 复通：`POST /service/reOpen`，`flag` + `date` + `ajaxCsrfToken` + `t`。
/// 预约（flag=2）必须给日期；立即（flag=1）日期留空。
pub fn reopen_req(token: &str, flag: i32, date: Option<&str>) -> Result<FormReq, String> {
    let f = check_flag(flag, "复通方式")?;
    let d = match (flag, date.map(|s| s.trim()).filter(|s| !s.is_empty())) {
        (2, None) => return Err("预约复通要选一个日期（YYYY-MM-DD）".to_string()),
        (2, Some(s)) => {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map_err(|_| format!("日期格式不对（要 YYYY-MM-DD）：{s}"))?;
            s.to_string()
        }
        (_, Some(s)) => s.to_string(),
        _ => String::new(),
    };
    Ok(form_req(
        "/service/reOpen",
        vec![
            ("flag", f),
            ("date", d),
            ("ajaxCsrfToken", token.to_string()),
            ("t", rand_t()),
        ],
        &format!("{BASE}/service/goReopen"),
    ))
}

/// 撤销复通：`POST /service/undoReOpen`。
pub fn undo_reopen_req(token: &str) -> FormReq {
    form_req(
        "/service/undoReOpen",
        vec![("ajaxCsrfToken", token.to_string())],
        &format!("{BASE}/service/goReopen"),
    )
}

/// 改密码：`POST /v2/password`。
pub fn change_password_req(token: &str, old: &str, new: &str, confirm: &str) -> Result<FormReq, String> {
    if old.is_empty() {
        return Err("旧密码不能为空".to_string());
    }
    if new.chars().count() < 6 {
        return Err("新密码至少 6 位".to_string());
    }
    if new != confirm {
        return Err("两次输入的新密码不一样".to_string());
    }
    if old == new {
        return Err("新密码不能和旧密码一样".to_string());
    }
    Ok(form_req(
        "/v2/password",
        vec![
            ("csrftoken", token.to_string()),
            ("oldPassword", old.to_string()),
            ("newPassword", new.to_string()),
            ("confirmPassword", confirm.to_string()),
        ],
        &format!("{BASE}/setting/changePassword"),
    ))
}

/// 站点密保题的固定 9 问（`<option value="N">`）。前端可能传题号，也可能传题目原文，
/// 两种都认，最后都要换成题号提交。
const QUESTION_TEXT: [&str; 10] = [
    "",
    "你父亲的名字是？",
    "你母亲的名字是？",
    "你父亲的生日是？",
    "你母亲的生日是？",
    "你小学的班主任是？",
    "你初中的班主任是？",
    "你高中的班主任是？",
    "你的童年好友是？",
    "对你影响最大的一个人是？",
];

/// 题号（1~9）或题目原文 → 题号。
pub fn question_id(s: &str) -> Option<i32> {
    let t = s.trim();
    if let Ok(n) = t.parse::<i32>() {
        return (1..=9).contains(&n).then_some(n);
    }
    QUESTION_TEXT
        .iter()
        .position(|x| !x.is_empty() && *x == t)
        .map(|i| i as i32)
}

/// 密保三问三答：`POST /setting/updatePasswordQuestion`，`questions` 是 3 组 `(题号, 答案)`。
pub fn set_question_req(token: &str, password: &str, questions: &[(String, String)]) -> Result<FormReq, String> {
    if questions.len() != 3 {
        return Err(format!("密保必须正好 3 个问题，收到 {} 个", questions.len()));
    }
    if password.is_empty() {
        return Err("验证密码不能为空".to_string());
    }
    let mut ids = Vec::new();
    let mut answers = Vec::new();
    for (i, (q, a)) in questions.iter().enumerate() {
        let n = i + 1;
        let id = question_id(q)
            .ok_or_else(|| format!("第 {n} 题不是站点给的题号（要 1~9 或题目原文）：{q}"))?;
        if ids.contains(&id) {
            return Err("三问题的题目不能重复".to_string());
        }
        if a.trim().is_empty() {
            return Err(format!("第 {n} 题的答案不能为空"));
        }
        ids.push(id);
        answers.push(a.trim().to_string());
    }
    let mut fields: Vec<(&str, String)> = vec![("csrftoken", token.to_string()), ("password", password.to_string())];
    let keys = ["question1", "question2", "question3"];
    let akeys = ["answer1", "answer2", "answer3"];
    for i in 0..3 {
        fields.push((keys[i], ids[i].to_string()));
        fields.push((akeys[i], answers[i].clone()));
    }
    Ok(form_req("/setting/updatePasswordQuestion", fields, &format!("{BASE}/setting/passwordQuestion")))
}

/// 绑定邮箱：`POST /email/sendEmail`（发确认邮件，点链接才生效）。
pub fn bind_email_req(token: &str, email: &str) -> Result<FormReq, String> {
    let e = email.trim();
    let Some((user, host)) = e.split_once('@') else {
        return Err(format!("邮箱格式不对：{e}"));
    };
    if user.is_empty() || !host.contains('.') || host.starts_with('.') || host.ends_with('.') || e.contains(char::is_whitespace) {
        return Err(format!("邮箱格式不对：{e}"));
    }
    Ok(form_req(
        "/email/sendEmail",
        vec![("csrftoken", token.to_string()), ("email", e.to_string())],
        &format!("{BASE}/setting/changeEmail"),
    ))
}

/// 换购：`POST /service/doExchange`，`serid` 是套餐卡上的 data-package。
pub fn exchange_req(token: &str, serid: &str, code: &str) -> Result<FormReq, String> {
    let s = serid.trim();
    if s.parse::<i64>().map(|n| n <= 0).unwrap_or(true) {
        return Err(format!("套餐编号不对：{serid}"));
    }
    let c = code.trim().to_lowercase();
    if c.chars().count() != 4 || !c.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        return Err("验证码要 4 位".to_string());
    }
    Ok(form_req(
        "/service/doExchange",
        vec![
            ("csrftoken", token.to_string()),
            ("serid", s.to_string()),
            ("code", c),
            ("t", rand_t()),
        ],
        &format!("{BASE}/service/exchange"),
    ))
}

/// 解绑设备：整页跳转的 GET，MAC 归一化成 12 位大写十六进制。
pub fn unbind_url(mac: &str, token: &str) -> Result<String, String> {
    let clean: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_uppercase();
    if clean.len() != 12 {
        return Err(format!("MAC 地址不对：{mac}"));
    }
    if token.trim().is_empty() {
        return Err("缺少 ajaxCsrfToken".to_string());
    }
    Ok(format!("{BASE}/service/unbindmac?mac={clean}&ajaxCsrfToken={token}"))
}

// ---------------------------------------------------------------------------
// 读接口
// ---------------------------------------------------------------------------

fn status_in(h: &mut Http) -> Result<SelfStatus, String> {
    let dash = api(h, "/dashboard")?;
    let mut st = SelfStatus { logged_in: true, ..Default::default() };

    // 每张页面里都内嵌一段 window.user，数字都在里面
    if let Some(b) = parse_user_blob(&dash.body) {
        st.account = get_str(&b, "userName");
        st.user_name = get_str(&b, "userRealName");
        st.month_minutes = get_num(&b, "useTime") as i64;
        st.month_flow_mb = get_num(&b, "useFlow");
        st.balance_yuan = get_num(&b, "leftMoney");
        st.state = if get_num(&b, "useFlag") > 0.5 { "正常".to_string() } else { "停机".to_string() };
    }
    if let Some(v) = text_after_label(&dash.body, "状态：") {
        st.state = v;
    }
    if let Some(v) = text_after_label(&dash.body, "套餐：") {
        st.plan_name = v;
    }
    if let Some(v) = text_after_label(&dash.body, "计费方式：") {
        st.bill_style = v;
    }
    if st.account.is_empty() {
        if let Some(v) = text_after_label(&dash.body, "账号：") {
            st.account = v;
        }
    }
    st.next_bill_date = parse_period(&dash.body).1;

    // 邮箱、本月时长在「用户详细资料」页
    if let Ok(pl) = api(h, "/setting/personList") {
        st.email = parse_email(&pl.body);
        if st.month_minutes == 0 {
            if let Some(m) = parse_month_minutes(&pl.body) {
                st.month_minutes = m;
            }
        }
    }
    // 密保是否设置（页面不回显时给「未知」，不武断报未设置）
    match api(h, "/setting/passwordQuestion") {
        Ok(q) => {
            let state = parse_question_state(&q.body);
            st.has_password_question = state == "已设置";
            st.question_state = state;
        }
        Err(_) => {
            st.has_password_question = false;
            st.question_state = "未知".to_string();
        }
    }
    Ok(st)
}

/// 账号状态概览。
///
/// 前端把 `Err` 当"网络故障"提示，所以"没登录"要作为正常状态回：
/// 没有会话 → `logged_in: false`；会话过期且自动重登失败 → 同样 `logged_in: false`。
pub fn status() -> Result<SelfStatus, String> {
    if !has_session() {
        return Ok(SelfStatus { logged_in: false, ..Default::default() });
    }
    match with_http(|h| status_in(h)) {
        Ok(v) => Ok(v),
        Err(e) if is_auth_error(&e) => Ok(SelfStatus { logged_in: false, ..Default::default() }),
        Err(e) => Err(e),
    }
}

fn is_auth_error(e: &str) -> bool {
    const MARKERS: [&str; 5] = ["会话过期", "自动重登", "没登录", "请手动重新登录", "登录没成功"];
    MARKERS.iter().any(|m| e.contains(m))
}

/// 上网记录（`start`/`end` 是 `YYYY-MM-DD`，本地时区）。
pub fn online_log(start: &str, end: &str, offset: i64, limit: i64) -> Result<SelfPage<SelfOnline>, String> {
    for d in [start, end] {
        chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d")
            .map_err(|_| format!("日期格式不对（要 YYYY-MM-DD）：{d}"))?;
    }
    let (s, e) = (start.trim().to_string(), end.trim().to_string());
    let limit = limit.clamp(1, 200);
    with_http(move |h| {
        let path = format!(
            "/bill/getUserOnlineLog?startTime={s}&endTime={e}&offset={offset}&limit={limit}&sort=loginTime&order=desc"
        );
        let p = api(h, &path)?;
        parse_online(&p.body)
    })
}

/// 某年的历史账单。
pub fn bills(year: i64) -> Result<SelfBills, String> {
    if !(2000..=2100).contains(&year) {
        return Err(format!("年份不对：{year}"));
    }
    with_http(move |h| {
        let p = api(h, &format!("/bill/getMonthPay?year={year}&offset=0&limit=100"))?;
        parse_bills(&p.body)
    })
}

/// 把逐年的账单合并成一份（纯函数，单测用）。rows 按开始日期倒序。
pub fn merge_bills(parts: Vec<SelfBills>, years_ok: Vec<i64>, years_failed: Vec<String>) -> SelfBillsAll {
    let mut summary = SelfBillSummary::default();
    let mut rows = Vec::new();
    for b in parts {
        summary.use_time_min += b.summary.use_time_min;
        summary.use_flow_mb += b.summary.use_flow_mb;
        summary.use_money += b.summary.use_money;
        summary.base_money += b.summary.base_money;
        rows.extend(b.rows);
    }
    rows.sort_by(|a, b| b.start.cmp(&a.start).then(b.end.cmp(&a.end)));
    SelfBillsAll { summary, rows, years_ok, years_failed }
}

/// 全部年份的账单：2019 到今年逐年拉取。单年失败只记录，不中断整体。
///
/// **未真机验证**（站点维护中）。失败的年份会出现在 `years_failed`，前端要如实显示。
pub fn bills_all() -> Result<SelfBillsAll, String> {
    use chrono::Datelike as _;
    let now = chrono::Local::now().year() as i64;
    let mut parts = Vec::new();
    let mut years_ok = Vec::new();
    let mut years_failed = Vec::new();
    for y in (2019..=now).rev() {
        match bills(y) {
            Ok(b) => {
                years_ok.push(y);
                parts.push(b);
            }
            Err(e) => years_failed.push(format!("{y}: {e}")),
        }
    }
    if years_ok.is_empty() {
        return Err(years_failed.first().cloned().unwrap_or_else(|| "账单查询失败".to_string()));
    }
    Ok(merge_bills(parts, years_ok, years_failed))
}

/// 充值明细。
/// 解析 `getOperatorLog` 的返回（纯函数，单测用）。
pub fn parse_operator_logs(raw: &str) -> SelfOpLog {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return SelfOpLog::default();
    };
    let total = v.get("total").and_then(|t| t.as_i64()).unwrap_or(0);
    let mut rows = Vec::new();
    if let Some(arr) = v.get("rows").and_then(|r| r.as_array()) {
        for row in arr {
            let Ok(cols) = serde_json::from_value::<Vec<serde_json::Value>>(row.clone()) else {
                continue;
            };
            let mut nums = cols.iter().filter_map(|c| c.as_i64());
            let time_ms = nums.next().unwrap_or(0);
            let action = cols
                .get(1)
                .and_then(|c| c.as_str())
                .unwrap_or("")
                .to_string();
            // 备注是最后一个字符串；中间两列是业务编号，不展示
            let note = cols
                .iter()
                .rev()
                .find_map(|c| c.as_str())
                .filter(|t| *t != action.as_str())
                .unwrap_or("")
                .to_string();
            if action.is_empty() && note.is_empty() {
                continue;
            }
            rows.push(SelfOpRow {
                time: ms_to_text(time_ms),
                time_ms,
                action,
                note,
            });
        }
    }
    SelfOpLog { total, rows }
}

/// 毫秒时间戳转北京时间文本；0 原样回空串。
fn ms_to_text(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(ms) {
        chrono::LocalResult::Single(t) => t.format("%Y-%m-%d %H:%M:%S").to_string(),
        _ => String::new(),
    }
}

/// 业务办理记录（换购、报停、复通、改资料、储值）。
pub fn operator_logs(start: &str, end: &str, offset: i64, limit: i64) -> Result<SelfOpLog, String> {
    for d in [start, end] {
        chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d")
            .map_err(|_| format!("日期格式不对（要 YYYY-MM-DD）：{d}"))?;
    }
    let (s, e) = (start.trim().to_string(), end.trim().to_string());
    let limit = limit.clamp(1, 100);
    let page_no = (offset.max(0) / limit) + 1;
    with_http(move |h| {
        let page = api(h, "/bill/operatorLog")?;
        let token = extract_token(&page.body).ok_or("办理记录页里没找到 csrftoken")?;
        let path = format!(
            "/bill/getOperatorLog?csrftoken={token}&pageSize={limit}&pageNumber={page_no}             &searchText=&sortName=0&sortOrder=DESC&startTime={s}&endTime={e}"
        );
        let p = api(h, &path)?;
        if !p.body.trim_start().starts_with('{') {
            return Err(format!("办理记录接口返回的不是 JSON：{}", head(&p.body)));
        }
        Ok(parse_operator_logs(&p.body))
    })
}

pub fn payments(offset: i64, limit: i64) -> Result<SelfPage<SelfPayment>, String> {
    let limit = limit.clamp(1, 200);
    with_http(move |h| {
        let path = format!("/bill/getPayMent?offset={offset}&limit={limit}&sortName=0&sortOrder=DESC");
        let p = api(h, &path)?;
        parse_payments(&p.body)
    })
}

/// 已绑定设备。
pub fn devices() -> Result<Vec<SelfDevice>, String> {
    with_http(|h| {
        let p = api(h, "/service/getMacList?offset=0&limit=100")?;
        parse_devices(&p.body)
    })
}

/// 换购套餐列表（从 `/service/exchange` 的套餐卡解析）。
///
/// 解析不到就报错，绝不回落到写死的 serid。**未真机验证**。
pub fn plans() -> Result<Vec<SelfPlan>, String> {
    with_http(|h| {
        let p = api(h, "/service/exchange")?;
        let list = parse_plans(&p.body);
        if list.is_empty() {
            return Err("换购页里没解析到套餐卡（站点结构可能变了）".to_string());
        }
        Ok(list)
    })
}

// ---------------------------------------------------------------------------
// 写接口（真提交；开发期不要对真实账号跑）
// ---------------------------------------------------------------------------

/// 解绑一台设备。返回给前端看的提示语。
pub fn unbind(mac: &str) -> Result<String, String> {
    let mac = mac.to_string();
    with_http(move |h| {
        let page = api(h, "/service/myMac")?;
        let token = extract_token(&page.body).ok_or("设备页里没找到 ajaxCsrfToken（站点结构可能变了）")?;
        let url = unbind_url(&mac, &token)?;
        let r = h.get(&url)?;
        // 这个接口是整页跳转：成功会回到设备列表，失败会把原因写在页面里
        if r.body.trim_start().starts_with('{') {
            let (ok, msg) = parse_state_msg(&r.body);
            return if ok { Ok(msg) } else { Err(msg) };
        }
        if let Some(m) = parse_login_error(&r.body) {
            return Err(m);
        }
        Ok("已提交解绑，请刷新设备列表查看".to_string())
    })
}

/// 改密码。
pub fn change_password(old: &str, new: &str, confirm: &str) -> Result<String, String> {
    let (o, n, c) = (old.to_string(), new.to_string(), confirm.to_string());
    with_http(move |h| {
        let page = api(h, "/setting/changePassword")?;
        let token = extract_token(&page.body).ok_or("改密码页里没找到 csrftoken")?;
        let req = change_password_req(&token, &o, &n, &c)?;
        let r = h.post(&req.url, &req.fields, Some(&req.referer))?;
        let (ok, msg) = parse_state_msg(&r.body);
        if ok { Ok(msg) } else { Err(msg) }
    })
}

/// 设置密保三问三答。
pub fn set_question(password: &str, questions: &[(String, String)]) -> Result<String, String> {
    let pw = password.to_string();
    let qs = questions.to_vec();
    with_http(move |h| {
        let page = api(h, "/setting/passwordQuestion")?;
        let token = extract_token(&page.body).ok_or("密保页里没找到 csrftoken")?;
        let req = set_question_req(&token, &pw, &qs)?;
        let r = h.post(&req.url, &req.fields, Some(&req.referer))?;
        let (ok, msg) = parse_state_msg(&r.body);
        if ok { Ok(msg) } else { Err(msg) }
    })
}

/// 绑定邮箱（发确认邮件）。
pub fn bind_email(email: &str) -> Result<String, String> {
    let e = email.to_string();
    with_http(move |h| {
        let page = api(h, "/setting/changeEmail")?;
        let token = extract_token(&page.body).ok_or("绑定邮箱页里没找到 csrftoken")?;
        let req = bind_email_req(&token, &e)?;
        let r = h.post(&req.url, &req.fields, Some(&req.referer))?;
        let (ok, msg) = parse_state_msg(&r.body);
        if ok {
            Ok(format!("{msg}（去邮箱里点确认链接才生效）"))
        } else {
            Err(msg)
        }
    })
}

/// 换购套餐。验证码错了要回一张新图让前端重填。
///
/// 前端的约定：**业务失败也是 Ok**（内层 `SelfExchange.ok=false` 区分），
/// 只有网络 / 会话层面拿不到页面时才 `Err`。
pub fn exchange(serid: &str, captcha: &str) -> Result<SelfExchange, String> {
    let s = serid.to_string();
    let code = captcha.to_string();
    // 参数不合法属于"业务失败"，先挡掉，不用发请求
    if let Err(msg) = exchange_req("00000000-0000-0000-0000-000000000000", &s, &code) {
        let need = msg.contains("验证码");
        return Ok(SelfExchange { ok: false, need_captcha: need, captcha_png: None, message: msg });
    }
    with_http(move |h| {
        let page = api(h, "/service/exchange")?;
        let token = extract_token(&page.body).ok_or("换购页里没找到 csrftoken")?;
        let req = exchange_req(&token, &s, &code)?;
        let r = h.post(&req.url, &req.fields, Some(&req.referer))?;
        let (ok, msg) = parse_state_msg(&r.body);
        if ok {
            return Ok(SelfExchange { ok: true, need_captcha: false, captcha_png: None, message: msg });
        }
        // 验证码错就顺手回一张新图
        let need = msg.contains("验证码");
        let png = if need {
            // 换购页的验证码和登录页是同一个接口（login/randomCode），失败后换一张
            fetch_captcha(h).ok().map(|b| data_url(&b))
        } else {
            None
        };
        Ok(SelfExchange { ok: false, need_captcha: need, captcha_png: png, message: msg })
    })
}

/// 提交一个拼好的写请求，把服务端的 state/message 翻成中文结果。
fn submit(req: FormReq, h: &mut Http) -> Result<String, String> {
    let r = h.post(&req.url, &req.fields, Some(&req.referer))?;
    let (ok, msg) = parse_state_msg(&r.body);
    if ok { Ok(msg) } else { Err(msg) }
}

/// 报停。
pub fn stop(flag: i32, _date: Option<&str>) -> Result<String, String> {
    with_http(move |h| {
        let page = api(h, "/service/goStop")?;
        let token = extract_token(&page.body).ok_or("报停页里没找到 ajaxCsrfToken")?;
        let req = stop_req(&token, flag)?;
        submit(req, h)
    })
}

/// 复通。
pub fn reopen(flag: i32, date: Option<&str>) -> Result<String, String> {
    let d = date.map(|s| s.to_string());
    with_http(move |h| {
        let page = api(h, "/service/goReopen")?;
        let token = extract_token(&page.body).ok_or("复通页里没找到 ajaxCsrfToken")?;
        let req = reopen_req(&token, flag, d.as_deref())?;
        submit(req, h)
    })
}

/// 撤销报停。
pub fn undo_stop() -> Result<String, String> {
    with_http(|h| {
        let page = api(h, "/service/goStop")?;
        let token = extract_token(&page.body).ok_or("报停页里没找到 ajaxCsrfToken")?;
        let req = undo_stop_req(&token);
        submit(req, h)
    })
}

/// 撤销复通。
pub fn undo_reopen() -> Result<String, String> {
    with_http(|h| {
        let page = api(h, "/service/goReopen")?;
        let token = extract_token(&page.body).ok_or("复通页里没找到 ajaxCsrfToken")?;
        let req = undo_reopen_req(&token);
        submit(req, h)
    })
}

// ---------------------------------------------------------------------------
// 验证码识别：PNG → 灰度 → 8 倍放大 → 分位数二值化 → 中值滤波 → tesseract 投票
// （走 tesseract 外部命令，不引 image 依赖；参数照 /tmp/selfapi.py 实测的那套）
// ---------------------------------------------------------------------------

/// 解一张 PNG 成灰度图。只支持 8 位、非隔行的常见格式（站点的验证码就是 8 位 RGB）。
fn png_gray(data: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    if data.len() < 8 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut pos = 8usize;
    let (mut w, mut h, mut bd, mut ct, mut inter) = (0usize, 0usize, 0u8, 0u8, 0u8);
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    while pos + 8 <= data.len() {
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        let typ = &data[pos + 4..pos + 8];
        let start = pos + 8;
        let end = start.checked_add(len)?;
        if end > data.len() {
            return None;
        }
        let body = &data[start..end];
        match typ {
            b"IHDR" if len >= 13 => {
                w = u32::from_be_bytes(body[0..4].try_into().ok()?) as usize;
                h = u32::from_be_bytes(body[4..8].try_into().ok()?) as usize;
                bd = body[8];
                ct = body[9];
                inter = body[12];
            }
            b"PLTE" => {
                for c in body.chunks(3) {
                    if c.len() == 3 {
                        palette.push([c[0], c[1], c[2]]);
                    }
                }
            }
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos = end + 4; // 跳过 CRC
    }
    if bd != 8 || inter != 0 || w == 0 || h == 0 {
        return None;
    }
    let channels = match ct {
        0 => 1, // 灰度
        2 => 3, // RGB
        3 => 1, // 调色板
        4 => 2, // 灰度 + alpha
        6 => 4, // RGBA
        _ => return None,
    };
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&idat[..]).read_to_end(&mut raw).ok()?;
    let stride = w * channels;
    if raw.len() < h * (stride + 1) {
        return None;
    }
    let mut out = vec![0u8; w * h];
    let mut prev = vec![0u8; stride];
    let mut cur = vec![0u8; stride];
    for y in 0..h {
        let base = y * (stride + 1);
        let ft = raw[base];
        cur.copy_from_slice(&raw[base + 1..base + 1 + stride]);
        unfilter(ft, &mut cur, &prev, channels)?;
        for x in 0..w {
            let px = &cur[x * channels..x * channels + channels];
            out[y * w + x] = match ct {
                0 | 4 => px[0],
                2 | 6 => ((px[0] as u32 * 299 + px[1] as u32 * 587 + px[2] as u32 * 114) / 1000) as u8,
                _ => {
                    let c = palette.get(px[0] as usize).copied().unwrap_or([0, 0, 0]);
                    ((c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114) / 1000) as u8
                }
            };
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    Some((w, h, out))
}

fn unfilter(ft: u8, cur: &mut [u8], prev: &[u8], bpp: usize) -> Option<()> {
    let n = cur.len();
    match ft {
        0 => {}
        1 => {
            for i in bpp..n {
                cur[i] = cur[i].wrapping_add(cur[i - bpp]);
            }
        }
        2 => {
            for i in 0..n {
                cur[i] = cur[i].wrapping_add(prev[i]);
            }
        }
        3 => {
            for i in 0..n {
                let a = if i >= bpp { cur[i - bpp] as u16 } else { 0 };
                let b = prev[i] as u16;
                cur[i] = cur[i].wrapping_add(((a + b) / 2) as u8);
            }
        }
        4 => {
            for i in 0..n {
                let a = if i >= bpp { cur[i - bpp] as i16 } else { 0 };
                let b = prev[i] as i16;
                let c = if i >= bpp { prev[i - bpp] as i16 } else { 0 };
                let p = a + b - c;
                let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                let pr = if pa <= pb && pa <= pc {
                    a
                } else if pb <= pc {
                    b
                } else {
                    c
                };
                cur[i] = cur[i].wrapping_add(pr as u8);
            }
        }
        _ => return None,
    }
    Some(())
}

fn upscale_bilinear(gray: &[u8], w: usize, h: usize, k: usize) -> Vec<u8> {
    let (nw, nh) = (w * k, h * k);
    let mut out = vec![0u8; nw * nh];
    for y in 0..nh {
        let sy = ((y as f32 + 0.5) / k as f32 - 0.5).max(0.0);
        let y0 = (sy.floor() as usize).min(h - 1);
        let y1 = (y0 + 1).min(h - 1);
        let fy = sy - y0 as f32;
        for x in 0..nw {
            let sx = ((x as f32 + 0.5) / k as f32 - 0.5).max(0.0);
            let x0 = (sx.floor() as usize).min(w - 1);
            let x1 = (x0 + 1).min(w - 1);
            let fx = sx - x0 as f32;
            let p00 = gray[y0 * w + x0] as f32;
            let p10 = gray[y0 * w + x1] as f32;
            let p01 = gray[y1 * w + x0] as f32;
            let p11 = gray[y1 * w + x1] as f32;
            let v = p00 * (1.0 - fx) * (1.0 - fy)
                + p10 * fx * (1.0 - fy)
                + p01 * (1.0 - fx) * fy
                + p11 * fx * fy;
            out[y * nw + x] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// 分位数阈值（和 numpy.percentile 的线性插值等价到 ±1 灰阶）。
fn percentile(px: &[u8], q: f64) -> u8 {
    let mut hist = [0u32; 256];
    for &p in px {
        hist[p as usize] += 1;
    }
    let target = (q / 100.0) * (px.len() as f64 - 1.0);
    let mut cum = 0f64;
    for (v, c) in hist.iter().enumerate() {
        cum += *c as f64;
        if cum > target {
            return v as u8;
        }
    }
    255
}

/// 3×3 中值（对二值图就是"多数票"，边界按复制处理，跟 PIL 的 MedianFilter 一致）。
fn median3(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = src.to_vec();
    for y in 0..h {
        for x in 0..w {
            let mut c = 0;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let nx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let ny = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                    if src[ny * w + nx] > 127 {
                        c += 1;
                    }
                }
            }
            out[y * w + x] = if c >= 5 { 255 } else { 0 };
        }
    }
    out
}

fn pgm_bytes(w: usize, h: usize, px: &[u8]) -> Vec<u8> {
    let mut v = format!("P5\n{w} {h}\n255\n").into_bytes();
    v.extend_from_slice(px);
    v
}

fn temp_pgm_path() -> PathBuf {
    std::env::temp_dir().join(format!("gzhmubox-cap-{}-{}.pgm", std::process::id(), rand::random::<u16>()))
}

fn tesseract(pgm: &[u8], psm: &str) -> Option<String> {
    let path = temp_pgm_path();
    std::fs::write(&path, pgm).ok()?;
    let out = std::process::Command::new("tesseract")
        .arg(&path)
        .arg("stdout")
        .args(["--psm", psm])
        .args(["-c", "tessedit_char_whitelist=0123456789abcdefghijklmnopqrstuvwxyz"])
        .output()
        .ok();
    let _ = std::fs::remove_file(&path);
    let out = out?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let line = text.lines().next().unwrap_or("");
    let t: String = line.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    Some(t)
}

fn bump(votes: &mut Vec<(String, usize)>, k: String) {
    match votes.iter_mut().find(|(s, _)| *s == k) {
        Some(slot) => slot.1 += 1,
        None => votes.push((k, 1)),
    }
}

/// 识别验证码，返回按票数排好的候选（4 位）。识别不出来就是空数组。
pub fn ocr_captcha(png: &[u8]) -> Vec<String> {
    let Some((w, h, gray)) = png_gray(png) else {
        return Vec::new();
    };
    if w < 8 || h < 8 {
        return Vec::new();
    }
    let k = 8usize;
    let mut votes: Vec<(String, usize)> = Vec::new();
    for inv in [false, true] {
        let g: Vec<u8> = if inv { gray.iter().map(|v| 255 - v).collect() } else { gray.clone() };
        let big = upscale_bilinear(&g, w, h, k);
        let (bw, bh) = (w * k, h * k);
        for q in [40.0, 55.0, 70.0] {
            let thr = percentile(&big, q);
            // 站点验证码是白底深字；这里照 Python 参考实现的做法：
            // 亮于阈值 → 黑，暗于阈值 → 白（等于把笔画提成前景）
            let mut bin = vec![0u8; big.len()];
            for (i, &v) in big.iter().enumerate() {
                bin[i] = if v > thr { 0 } else { 255 };
            }
            let med = median3(&bin, bw, bh);
            let pgm = pgm_bytes(bw, bh, &med);
            for psm in ["7", "8"] {
                if let Some(t) = tesseract(&pgm, psm) {
                    if t.chars().count() == 4 {
                        bump(&mut votes, t);
                    }
                }
            }
        }
        // 正灰度这一轮就有 2 票以上就不用再试反色了
        if votes.iter().any(|(_, n)| *n >= 2) {
            break;
        }
    }
    votes.sort_by(|a, b| b.1.cmp(&a.1));
    votes.into_iter().map(|(s, _)| s).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn doh_answer_picks_a_record_after_cname() {
        let body = r#"{"Status":0,"Answer":[{"name":"self.gzhmu.edu.cn.","type":5,"data":"www2.gzhmu.edu.cn."},{"name":"www2.gzhmu.edu.cn.","type":1,"data":"58.248.228.8"}]}"#;
        assert_eq!(super::parse_doh_answer(body).map(|ip| ip.to_string()), Some("58.248.228.8".to_string()));
    }

    #[test]
    fn doh_answer_without_a_record_is_none() {
        let body = r#"{"Status":0,"Answer":[{"type":5,"data":"www2.gzhmu.edu.cn."}]}"#;
        assert!(super::parse_doh_answer(body).is_none());
        assert!(super::parse_doh_answer("not json").is_none());
    }

    #[test]
    fn host_of_strips_scheme_and_path() {
        assert_eq!(super::host_of("https://self.gzhmu.edu.cn"), "self.gzhmu.edu.cn");
        assert_eq!(super::host_of("https://self.gzhmu.edu.cn/login/?302=LI"), "self.gzhmu.edu.cn");
    }

    #[test]
    fn dns_answer_takes_a_record_after_cname() {
        let mut msg: Vec<u8> = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
        for label in ["self", "gzhmu", "edu", "cn"] {
            msg.push(label.len() as u8);
            msg.extend_from_slice(label.as_bytes());
        }
        msg.extend_from_slice(&[0, 0, 1, 0, 1]);
        // CNAME -> www2
        msg.extend_from_slice(&[0xC0, 0x0C, 0, 5, 0, 1, 0, 0, 0, 60, 0, 6, 4]);
        msg.extend_from_slice(b"www2");
        msg.push(0);
        // A 10.168.198.124
        msg.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 10, 168, 198, 124]);
        let ip = super::parse_dns_answer(&msg, 0x1234);
        assert_eq!(ip.map(|x| x.to_string()), Some("10.168.198.124".to_string()));
        assert!(super::parse_dns_answer(&msg, 0x9999).is_none());
        assert!(super::parse_dns_answer(&msg[..msg.len() - 1], 0x1234).is_none());
    }

    #[test]
    fn redirect_http_to_self_host_is_upgraded() {
        assert_eq!(
            super::follow_url("https://self.gzhmu.edu.cn/dashboard", "http://self.gzhmu.edu.cn/login/?302=LI"),
            "https://self.gzhmu.edu.cn/login/?302=LI"
        );
        assert_eq!(
            super::follow_url("https://self.gzhmu.edu.cn/login/", "/dashboard"),
            "https://self.gzhmu.edu.cn/dashboard"
        );
        assert_eq!(
            super::follow_url("https://self.gzhmu.edu.cn/dashboard", "https://other.example/x"),
            "https://other.example/x"
        );
    }

    use super::*;

    // ---------- 登录页 / 错误页 ----------

    #[test]
    fn login_form_and_checkcode() {
        let html = r#"
        <form action="/login/verify;jsessionid=D9A8CB1B3607CB560BB059069AA3CE7B" method="post">
            <input type="hidden" name="checkcode" value="4905">
        </form>"#;
        let f = parse_login_form(html).expect("应该能解析");
        assert_eq!(f.action, "/login/verify;jsessionid=D9A8CB1B3607CB560BB059069AA3CE7B");
        assert_eq!(f.checkcode, "4905");
    }

    #[test]
    fn login_failure_message() {
        // 失败时服务端回登录页并在末尾塞一句 swal 提示
        let html = r#"<script>})(function(tip){...})('验证码错误！');</script>"#;
        assert_eq!(parse_login_error(html).as_deref(), Some("验证码错误！"));
        assert!(is_captcha_error("验证码错误！"));
        assert!(!is_captcha_error("密码错误"));
        // 没有 swal 时的兜底
        assert_eq!(parse_login_error("<p>密码错误</p>").as_deref(), Some("密码错误"));
        assert_eq!(parse_login_error("<p>正常</p>"), None);
    }

    #[test]
    fn csrf_token_variants() {
        let t = "d4694989-55b9-447b-af5b-817adc3ca8f5";
        assert_eq!(
            extract_token(&format!("var AJAXCSRFTOKEN = '{t}';")).as_deref(),
            Some(t)
        );
        assert_eq!(
            extract_token(&format!("<script>var x={{csrftoken: '{t}'}}</script>")).as_deref(),
            Some(t)
        );
        assert_eq!(
            extract_token(&format!(r#"<input type="hidden" name="csrftoken" value="{t}"/>"#)).as_deref(),
            Some(t)
        );
        // 兜底：页面里只有 UUID
        assert_eq!(extract_token(&format!("unbindmac('x') + '&ajaxCsrfToken=' + '{t}'")).as_deref(), Some(t));
        assert_eq!(extract_token("<html>没有令牌</html>"), None);
    }

    #[test]
    fn dashboard_fields() {
        // 精简过的真实首页结构（标签里是全角空格）
        let html = r#"
        <h4>张三，
            您好！</h4>
        <label>账　　号：</label>
        <div class="col-md-9 col-xs-7"><span>2024000001</span></div>
        <label class="col-md-3">状　　态：</label>
        <div class="col-md-9"><span class="label label-success">正常</span></div>
        <label>套　　餐：</label>
        <div><span>学生 <small>0元16G</small></span></div>
        <label>计费方式：</label>
        <div><span>按使用流量计费</span></div>
        <label class="col-md-3">计费周期：</label>
        <div><span>
            <span class="label label-default">2026-11-01</span>
            至
            <span class="label label-default">2026-12-01</span>
        </span></div>
        <script>(function (user) { window.user = user || {}; })
        ({"userName":"2024000001","userRealName":"张三","useTime":4265,"useFlow":19808.462,
          "leftMoney":0,"useFlag":1,"macAddress":"001122334455","stopDate":"2026-11-14",
          "userGroup":{"userGroupName":"0元16G"}});
        </script>"#;
        let blob = parse_user_blob(html).expect("应该能抓到内嵌 JSON");
        assert_eq!(blob["userName"], "2024000001");
        assert_eq!(blob["useTime"], 4265);
        assert_eq!(text_after_label(html, "状态：").as_deref(), Some("正常"));
        assert_eq!(text_after_label(html, "套餐：").as_deref(), Some("学生"));
        assert_eq!(text_after_label(html, "计费方式：").as_deref(), Some("按使用流量计费"));
        assert_eq!(parse_period(html), ("2026-11-01".to_string(), "2026-12-01".to_string()));
    }

    #[test]
    fn person_list_email_and_minutes() {
        let html = r#"
        <label class="control-label col-sm-3 col-xs-6">本月时长：</label>
        <div class="col-sm-3"><p class="form-control-static">4265
            分钟</p></div>
        <input type="text" class="form-control" id="userEmail" name="userEmail" value="a@b.edu.cn">"#;
        assert_eq!(parse_email(html), "a@b.edu.cn");
        assert_eq!(parse_month_minutes(html), Some(4265));
        // 密保：三层判定
        assert!(!parse_has_question("<select><option value=\"0\"></option></select>"));
        assert!(parse_has_question(r#"<option value="3" selected>生日</option>"#));
        assert_eq!(parse_question_state("<div>没有密保控件</div>"), "未知");
        // 有 question 控件但全是占位 → 未设置
        let empty = r#"<select name="question1"><option value="" selected>请选择问题</option></select>"#;
        assert_eq!(parse_question_state(empty), "未设置");
        // 回填了 input 值 → 已设置
        let filled = r#"<select name="question1"><option value="">请选择</option></select>
                        <input type="hidden" name="answer1" value="广州">"#;
        assert_eq!(parse_question_state(filled), "已设置");
        // 页面明说已设置
        assert_eq!(parse_question_state("<p>密保问题已设置</p>"), "已设置");
    }

    // ---------- 读接口的 JSON ----------

    #[test]
    fn online_log_rows() {
        // 字段按实测返回（数据已脱敏）
        let raw = r#"{"summary":{"COU":1},"total":92,"rows":[
            {"loginTime":1794565520000,"logoutTime":1794579462000,"time":233,"flow":7989.698,
             "internetDownFlow":7989.698,"internetUpFlow":2793.354,"macAddress":"000065007200",
             "nasIp":"192.168.13.2","costMoney":0}]}"#;
        let p = parse_online(raw).unwrap();
        assert_eq!(p.total, 92);
        assert_eq!(p.rows.len(), 1);
        let r = &p.rows[0];
        assert_eq!(r.minutes, 233);
        assert!((r.flow_mb - 7989.698).abs() < 1e-6);
        assert!((r.up_mb - 2793.354).abs() < 1e-6);
        assert_eq!(r.nas_ip, "192.168.13.2");
        assert_eq!(r.login_at.len(), 19, "时间要给 YYYY-MM-DD HH:MM:SS：{}", r.login_at);
        assert!(r.login_at.starts_with("2026-"));
        // 没下线记录的（logoutTime=0）要留空
        let raw2 = r#"{"total":1,"rows":[{"loginTime":0,"logoutTime":0,"time":0}]}"#;
        let p2 = parse_online(raw2).unwrap();
        assert_eq!(p2.rows[0].login_at, "");
        assert_eq!(p2.rows[0].logout_at, "");
        // 不是 JSON 时给中文错误
        assert!(parse_online("<html>login</html>").is_err());
    }

    #[test]
    fn bill_rows_and_summary() {
        let raw = r#"{"summary":{"USETIME":172282.0,"USEBASEMONEY":0.0,"USEFLOW":704914.081,"USEDMONEY":0.0},
            "total":2,"rows":[[1785513600000,1788192000000,"0元16G",0.0,0.0,137.0,93.741,1788192608000]]}"#;
        let b = parse_bills(raw).unwrap();
        assert!((b.summary.use_time_min - 172282.0).abs() < 1e-6);
        assert!((b.summary.use_flow_mb - 704914.081).abs() < 1e-6);
        assert_eq!(b.rows.len(), 1);
        let r = &b.rows[0];
        assert_eq!(r.plan, "0元16G");
        assert_eq!(r.minutes, 137.0);
        assert!((r.flow_mb - 93.741).abs() < 1e-6);
        assert_eq!(r.start.len(), 10);
        assert_eq!(r.end.len(), 10);
        assert!(r.start.starts_with("2026-"));
    }

    #[test]
    fn payments_accept_empty_object() {
        // 本人没充过值：服务端真的回 `{}`，不能当解析失败
        let p = parse_payments("{}").unwrap();
        assert_eq!(p.total, 0);
        assert!(p.rows.is_empty());
        assert!(parse_payments("").is_ok());

        let raw = r#"{"total":1,"rows":[[1794565520000,"微信",10.0,"自助终端",""]]}"#;
        let p = parse_payments(raw).unwrap();
        assert_eq!(p.total, 1);
        assert_eq!(p.rows[0].amount, 10.0);
        assert_eq!(p.rows[0].way, "微信");
        // 备注为空时退到受理终端
        assert_eq!(p.rows[0].note, "自助终端");
    }

    #[test]
    fn device_rows() {
        let raw = r##"{"total":1,"rows":[["0","001122334455","#移动终端","2026-06-14 12:00:17","10.0.0.4"]]}"##;
        let d = parse_devices(raw).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].mac, "001122334455");
        assert_eq!(d[0].comment, "#移动终端");
        assert_eq!(d[0].bind_at, "2026-06-14 12:00:17");
        assert_eq!(d[0].ip, "10.0.0.4");
        assert!(parse_devices(r#"{"state":"fail"}"#).is_err());
    }

    #[test]
    fn state_message_parsing() {
        assert_eq!(parse_state_msg(r#"{"state":"success","message":"报停成功"}"#), (true, "报停成功".to_string()));
        assert_eq!(parse_state_msg(r#"{"state":"fail","data":"验证码错误！"}"#), (false, "验证码错误！".to_string()));
        assert_eq!(parse_state_msg(r#"{"state":"success"}"#), (true, "操作成功".to_string()));
        assert_eq!(parse_state_msg(r#"{"state":"fail"}"#), (false, "操作失败（服务端没给原因）".to_string()));
        assert_eq!(parse_state_msg("<html>操作成功</html>").0, true);
        assert_eq!(parse_state_msg("").1, "服务端没有返回内容");
    }

    // ---------- 写接口的报文拼装 ----------

    #[test]
    fn stop_flag_semantics() {
        // 1 = 立即（disableRightNow）、2 = 预约（disableNextBillDate），别写反
        let r1 = stop_req("tok-1", 1).unwrap();
        assert_eq!(r1.url, format!("{BASE}/service/stop"));
        assert_eq!(r1.fields[0], ("ajaxCsrfToken".to_string(), "tok-1".to_string()));
        assert_eq!(r1.fields[1], ("flag".to_string(), "1".to_string()));
        assert_eq!(r1.fields[2].0, "t");
        assert!(!r1.fields[2].1.is_empty());
        let r2 = stop_req("tok-2", 2).unwrap();
        assert_eq!(r2.fields[1].1, "2");
        // 只有 1/2 两个值
        assert!(stop_req("t", 0).is_err());
        assert!(stop_req("t", 3).is_err());
        assert_eq!(r1.referer, format!("{BASE}/service/goStop"));
    }

    #[test]
    fn reopen_needs_date_only_for_scheduled() {
        let now = reopen_req("tok", 1, None).unwrap();
        assert_eq!(now.url, format!("{BASE}/service/reOpen"));
        assert_eq!(now.fields[0], ("flag".to_string(), "1".to_string()));
        assert_eq!(now.fields[1], ("date".to_string(), String::new()));

        // 预约必须给日期
        assert!(reopen_req("tok", 2, None).is_err());
        assert!(reopen_req("tok", 2, Some("2026-13-01")).is_err(), "非法日期要拦住");
        let sched = reopen_req("tok", 2, Some("2026-12-01")).unwrap();
        assert_eq!(sched.fields[0].1, "2");
        assert_eq!(sched.fields[1].1, "2026-12-01");
        assert!(reopen_req("tok", 5, Some("2026-12-01")).is_err());
    }

    #[test]
    fn undo_stop_and_reopen_payloads() {
        let a = undo_stop_req("tok");
        assert_eq!(a.url, format!("{BASE}/service/undoStop"));
        assert_eq!(a.fields, vec![("ajaxCsrfToken".to_string(), "tok".to_string())]);
        let b = undo_reopen_req("tok");
        assert_eq!(b.url, format!("{BASE}/service/undoReOpen"));
        assert_eq!(b.fields.len(), 1);
    }

    #[test]
    fn change_password_payload() {
        let r = change_password_req("tok", "old123456", "new123456", "new123456").unwrap();
        assert_eq!(r.url, format!("{BASE}/v2/password"));
        let names: Vec<&str> = r.fields.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, vec!["csrftoken", "oldPassword", "newPassword", "confirmPassword"]);
        assert_eq!(r.fields[2].1, "new123456");
        // 两次不一致
        assert!(change_password_req("tok", "old123456", "new123456", "new999999").is_err());
        // 太短
        assert!(change_password_req("tok", "old123456", "12345", "12345").is_err());
        // 新旧一样
        assert!(change_password_req("tok", "same123", "same123", "same123").is_err());
        // 旧密码空
        assert!(change_password_req("tok", "", "new123456", "new123456").is_err());
    }

    #[test]
    fn question_payload() {
        let qs = vec![
            ("1".to_string(), "张三".to_string()),
            ("3".to_string(), "1990-01-01".to_string()),
            ("5".to_string(), "李老师".to_string()),
        ];
        let r = set_question_req("tok", "pw123456", &qs).unwrap();
        assert_eq!(r.url, format!("{BASE}/setting/updatePasswordQuestion"));
        assert_eq!(r.fields[0], ("csrftoken".to_string(), "tok".to_string()));
        assert_eq!(r.fields[1], ("password".to_string(), "pw123456".to_string()));
        let map: std::collections::HashMap<&str, &str> =
            r.fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(map["question1"], "1");
        assert_eq!(map["question2"], "3");
        assert_eq!(map["question3"], "5");
        assert_eq!(map["answer2"], "1990-01-01");

        // 必须 3 个
        assert!(set_question_req("tok", "pw", &qs[..2]).is_err());
        // 题号重复
        let dup = vec![
            ("1".to_string(), "a".to_string()),
            ("1".to_string(), "b".to_string()),
            ("2".to_string(), "c".to_string()),
        ];
        assert!(set_question_req("tok", "pw", &dup).is_err());
        // 题号 0（未选择）要被拦
        let zero = vec![
            ("0".to_string(), "a".to_string()),
            ("1".to_string(), "b".to_string()),
            ("2".to_string(), "c".to_string()),
        ];
        assert!(set_question_req("tok", "pw", &zero).is_err());
        // 答案空
        let empty = vec![
            ("1".to_string(), " ".to_string()),
            ("2".to_string(), "b".to_string()),
            ("3".to_string(), "c".to_string()),
        ];
        assert!(set_question_req("tok", "pw", &empty).is_err());
    }

    #[test]
    fn bind_email_payload() {
        let r = bind_email_req("tok", " a@b.edu.cn ").unwrap();
        assert_eq!(r.url, format!("{BASE}/email/sendEmail"));
        assert_eq!(r.fields[1], ("email".to_string(), "a@b.edu.cn".to_string()));
        assert!(bind_email_req("tok", "no-at-sign").is_err());
        assert!(bind_email_req("tok", "a@b").is_err());
        assert!(bind_email_req("tok", "a b@c.cn").is_err());
        assert!(bind_email_req("tok", "@b.cn").is_err());
    }

    #[test]
    fn login_error_classification() {
        assert!(is_captcha_error("验证码错误！"));
        assert!(is_credential_error("账号或密码错误"));
        assert!(is_credential_error("用户不存在"));
        assert!(!is_credential_error("验证码错误！"));
        // 没给提示的字符串两个都不是：必须继续重试而不是判密码错
        assert!(!is_credential_error("登录没成功（服务端没给提示）"));
    }

    #[test]
    fn operator_log_params() {
        // 真实返回：混合类型数组，第 4 列是整型编号
        let raw = r#"{"total":2,"rows":[[1795444798000,"流量包换购","9999",9999,"自助换购"],[1795444289000,"增减储值","6061",6061,"202611230000013518 批次: 591147 合计: 30.00"]]}"#;
        let log = parse_operator_logs(raw);
        assert_eq!(log.total, 2);
        assert_eq!(log.rows.len(), 2);
        assert_eq!(log.rows[0].action, "流量包换购");
        assert_eq!(log.rows[0].note, "自助换购");
        assert_eq!(log.rows[0].time_ms, 1795444798000);
        assert!(log.rows[0].time.starts_with("202"), "时间要转成文本：{}", log.rows[0].time);
        assert_eq!(log.rows[1].action, "增减储值");
        assert!(log.rows[1].note.contains("30.00"));
        // 空结果、坏 JSON 都不能 panic
        assert_eq!(parse_operator_logs(r#"{"total":0,"rows":[]}"#).rows.len(), 0);
        assert_eq!(parse_operator_logs("not json").total, 0);
    }

    #[test]
    fn exchange_payload() {
        let r = exchange_req("tok", "241", "Ab3x").unwrap();
        assert_eq!(r.url, format!("{BASE}/service/doExchange"));
        let map: std::collections::HashMap<&str, &str> =
            r.fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(map["serid"], "241");
        assert_eq!(map["code"], "ab3x", "验证码统一转小写");
        assert!(map.contains_key("t"));
        assert!(exchange_req("tok", "0", "ab3x").is_err());
        assert!(exchange_req("tok", "abc", "ab3x").is_err());
        assert!(exchange_req("tok", "241", "abc").is_err(), "验证码要 4 位");
        assert!(exchange_req("tok", "241", "ab3!").is_err());
    }

    #[test]
    fn unbind_url_normalizes_mac() {
        let u = unbind_url("00:11:22:33:44:55", "tok").unwrap();
        assert_eq!(u, format!("{BASE}/service/unbindmac?mac=001122334455&ajaxCsrfToken=tok"));
        let u2 = unbind_url("00-11-22-33-44-55", "tok-2").unwrap();
        assert!(u2.contains("mac=001122334455"));
        assert!(unbind_url("00112233445", "tok").is_err(), "少一位要拦住");
        assert!(unbind_url("001122334455", "  ").is_err(), "缺令牌要拦住");
    }

    #[test]
    fn form_encoding() {
        let f = vec![
            ("account".to_string(), "2024000001".to_string()),
            ("password".to_string(), "a b&c=中文".to_string()),
        ];
        assert_eq!(form_encode(&f), "account=2024000001&password=a+b%26c%3D%E4%B8%AD%E6%96%87");
        // 蜜罐字段留空也要出现在报文里（服务端靠"有值"判机器人）
        let lf = login_form("u", "p", "AB12", "4905");
        let body = form_encode(&lf);
        assert!(body.contains("foo=&bar="), "{body}");
        assert!(body.contains("code=ab12"), "验证码统一小写：{body}");
    }

    #[test]
    fn question_id_accepts_number_or_text() {
        assert_eq!(question_id("1"), Some(1));
        assert_eq!(question_id(" 9 "), Some(9));
        assert_eq!(question_id("你父亲的名字是？"), Some(1));
        assert_eq!(question_id("对你影响最大的一个人是？"), Some(9));
        assert_eq!(question_id("0"), None);
        assert_eq!(question_id("10"), None);
        assert_eq!(question_id("随便写的"), None);
        // 传题目原文也能拼成正确报文
        let qs = vec![
            ("你父亲的名字是？".to_string(), "张三".to_string()),
            ("你母亲的生日是？".to_string(), "1970-01-01".to_string()),
            ("你的童年好友是？".to_string(), "李四".to_string()),
        ];
        let r = set_question_req("tok", "pw123456", &qs).unwrap();
        let map: std::collections::HashMap<&str, &str> =
            r.fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(map["question1"], "1");
        assert_eq!(map["question2"], "4");
        assert_eq!(map["question3"], "8");
    }

    // ---------- 验证码预处理 ----------

    #[test]
    fn redirect_resolution() {
        // 绝对地址原样返回
        assert_eq!(resolve("https://a/x", "http://b/y"), "http://b/y");
        // 根相对地址拼到源站上
        assert_eq!(resolve("https://self.gzhmu.edu.cn/login/", "/dashboard"), "https://self.gzhmu.edu.cn/dashboard");
        // 无路径的 base
        assert_eq!(resolve("https://self.gzhmu.edu.cn", "/login/"), "https://self.gzhmu.edu.cn/login/");
        // 普通相对地址拼到 base 所在目录
        assert_eq!(resolve("https://self.gzhmu.edu.cn/a/b/", "c.html"), "https://self.gzhmu.edu.cn/a/b/c.html");
        // 登录成功后的真实跳转
        assert_eq!(
            resolve("https://self.gzhmu.edu.cn/login/verify", "http://self.gzhmu.edu.cn/dashboard"),
            "http://self.gzhmu.edu.cn/dashboard"
        );
    }

    #[test]
    fn maintenance_page_detected() {
        assert!(is_maintenance(r##"<title>网站升级维护中，暂时无法访问...</title>"##));
        assert!(http_hint(483).contains("维护"));
        assert!(http_hint(403).contains("VPN"));
        assert!(!is_maintenance("<title>用户自助服务</title>"));
    }

    /// 拿站点真实下发的一张验证码（60x20 8bit RGB）跑整条图像管线：
    /// 解码 → 灰度 → 放大 → 二值 → 中值 → tesseract。没装 tesseract 就只验图像部分。
    #[test]
    fn real_captcha_image_pipeline() {
        const HEX: &[&str] = &[
        "89504e470d0a1a0a0000000d494844520000003c0000001408020000005e61c97e000003264944415478daadd65f52da",
        "5018057056d515b882f6b92f7df6ad2be802dad5000aa81410082018c21f158120227f1c8c0fdd404f3cf6e39b7b2f42",
        "1d67ce649210f097cf930b893fcbf5b60ccb63e68d6bde914c3433ce3c0deafff509897d2e12fd47dd86d31d76fa1f89",
        "7ef73fe1717efc36fa69d534dcfbd05fd1e1f13572f0fdb34e7014ffd74ea73de73b7f1cfc92c8c9dbc53d22873fbf7c",
        "7546dcdeb085183d81fbf0db2786e71bf5925cd30e8f369336c4e276a2b598b9f66f25a423dbd0adc219127553fc34d2",
        "11a2456ca303bf67a2354bdc996a8eb1c5d81f8c7c7db818d5c355cd98b4dcc3225a20ba24742fd6e3793a85aac0adc5",
        "08dbb275d2926032d76819b6e88d561887e2ae4453298394671d8dc4cd86c04db4cc18f316f4daef186e37daa80a9b7d",
        "37b8c0765ac822ba15fa90afea61db55069a2f25034fdc40830e37a1c14959a3e3bbcd55f5b013dbac3177324772e921",
        "1f47b84977761a27cf4e9208d0d8c28dadb3d0746b34ddbac4bad374ef8b96b6900e37b6a43bd1e3649df58857809761",
        "f33610a90a73bf2a21746b254b62a087b34b233beaa18bce66c3ada1b61b813b1d24f513a92b2e2d277d99afbc56390a",
        "669e6fa3ed613bd0cfab94d37d5d7984db5e9bb53bd92ecac80db4ae78dcb7dc08e1b08d15c3ce5be874d860e0de1fad",
        "dd8d45156e89765f94b3c6a485be133d2be6e176a0b5cf6e36d1761fcea3d058f5e066ad395acede584966c5865e4348",
        "c7b3187f2946815d8f8e7fc6613bd076a2463c758e9f68e7d221e268b4d2d9f61d8e18ee6678a323687d72dfd5a3d36b",
        "d08d087adb922791611b6e3424e32de532b8115943f0444a6704edd5f257191f414330efddbff2fcab1b717bb53ed07c",
        "468df40b017bf2d01d087af39c04495deb6c3e30deaeddcca49be5ce492bbe73b85f2e8bf57063bbe3a729dda4c32d6b",
        "4bfced98bb90c08dcc4b6da7db468f8af5cbbe2f91aa08ba303c1537d0580a81967e6fd0e7a747f69f792877c58d49cf",
        "db778c7d25e99c37f679b25c8b18ed265abf57df0002341e47b891545841e0e6ceac59dd0bcd79ff7ecab3d3ac8ae879",
        "0399e726c2aa20326f89e819036d876eec90feaf482f3d6956ff02170ddded071010520000000049454e44ae426082",
        ];
        let bytes: Vec<u8> = HEX
            .concat()
            .as_bytes()
            .chunks(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "不是 PNG");
        let (w, h, gray) = png_gray(&bytes).expect("解码 PNG 失败");
        assert_eq!((w, h), (60, 20));
        assert_eq!(gray.len(), w * h);
        // 放大 8 倍后是 480x160
        let up = upscale_bilinear(&gray, w, h, 8);
        assert_eq!(up.len(), (w * 8) * (h * 8));
        let q = percentile(&up, 55.0);
        assert!(q > 0 && q < 255, "分位数不该落在两端：{q}");
        let med = median3(&up, w * 8, h * 8);
        assert_eq!(med.len(), up.len());
        let pgm = pgm_bytes(w * 8, h * 8, &med);
        assert_eq!(&pgm[..10], b"P5\n480 160", "PGM 头不对");
        // tesseract 不在就跳过 OCR 断言（不装 OCR 也能跑测试）
        let has_tess = std::process::Command::new("tesseract")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !has_tess {
            return;
        }
        let cand = ocr_captcha(&bytes);
        assert!(!cand.is_empty(), "真实验证码一张都没认出来");
        for t in &cand {
            assert_eq!(t.chars().count(), 4, "OCR 结果不是 4 位：{t}");
            assert!(t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
        }
    }

    #[test]
    fn exchange_plans_from_cards() {
        // 结构按 a.pick-card + data-package 的常见写法构造（站点维护中，未真机核对）
        let html = r#"
        <div class="pick-list">
          <a href="javascript:;" class="pick-card active" data-package="241"
             data-money="10" data-flow="25600">
            <div class="t">10元包</div><div class="s">25600MB</div>
          </a>
          <a href="javascript:;" class='pick-card' data-package='242'
             data-name="20元包 60GB" data-price="20" data-size="60GB">忽略文本</a>
          <a href="javascript:;" class="card" data-package="999">不是套餐卡</a>
        </div>"#;
        let plans = parse_plans(html);
        assert_eq!(plans.len(), 2, "只认 a.pick-card，且按 serid 去重");
        assert_eq!(plans[0].serid, "241");
        assert_eq!(plans[0].price_yuan, 10.0);
        assert_eq!(plans[0].flow_mb, 25600.0);
        assert!(plans[0].name.contains("10元包"));
        assert_eq!(plans[1].serid, "242");
        assert_eq!(plans[1].price_yuan, 20.0);
        assert_eq!(plans[1].flow_mb, 60.0 * 1024.0);
        assert_eq!(plans[1].name, "20元包 60GB");

        // 从文本里兜底解析价格/流量（没有 data-* 数字属性时）
        let text_only = r#"<a class="pick-card" data-package="243">15元包 100GB</a>"#;
        let p = parse_plans(text_only);
        assert_eq!(p[0].price_yuan, 15.0);
        assert_eq!(p[0].flow_mb, 100.0 * 1024.0);

        // 页面没有套餐卡 → 空，绝不造套餐
        assert!(parse_plans("<html>维护中</html>").is_empty());
    }

    #[test]
    fn merge_all_year_bills() {
        let a = SelfBills {
            summary: SelfBillSummary { use_time_min: 100.0, use_flow_mb: 200.0, use_money: 10.0, base_money: 5.0 },
            rows: vec![SelfBillRow {
                start: "2025-12-01".into(),
                end: "2026-01-01".into(),
                plan: "0元16G".into(),
                money: 0.0,
                minutes: 60.0,
                flow_mb: 100.0,
            }],
        };
        let b = SelfBills {
            summary: SelfBillSummary { use_time_min: 50.0, use_flow_mb: 80.0, use_money: 0.0, base_money: 0.0 },
            rows: vec![SelfBillRow {
                start: "2026-10-01".into(),
                end: "2026-11-01".into(),
                plan: "10元包 25600MB".into(),
                money: 10.0,
                minutes: 30.0,
                flow_mb: 20.0,
            }],
        };
        let m = merge_bills(vec![a, b], vec![2026, 2025], vec!["2024: 维护".into()]);
        assert_eq!(m.summary.use_time_min, 150.0);
        assert_eq!(m.summary.use_flow_mb, 280.0);
        assert_eq!(m.summary.use_money, 10.0);
        assert_eq!(m.rows.len(), 2);
        assert_eq!(m.rows[0].start, "2026-10-01", "按开始日期倒序");
        assert_eq!(m.years_ok, vec![2026, 2025]);
        assert_eq!(m.years_failed, vec!["2024: 维护".to_string()]);
    }

    #[test]
    fn image_helpers() {
        // 8 倍放大后尺寸对
        let g = vec![0u8, 255, 255, 0];
        let big = upscale_bilinear(&g, 2, 2, 8);
        assert_eq!(big.len(), 16 * 16);
        // 全黑图的分位数是 0，全白是 255
        assert_eq!(percentile(&[0u8; 10], 40.0), 0);
        assert_eq!(percentile(&[255u8; 10], 55.0), 255);
        // 中值滤波：孤立白点被抹掉，成片白保留
        let mut img = vec![0u8; 9 * 9];
        img[4 * 9 + 4] = 255;
        let med = median3(&img, 9, 9);
        assert_eq!(med[4 * 9 + 4], 0, "孤立噪点应被中值抹掉");
        let solid = vec![255u8; 9 * 9];
        assert_eq!(median3(&solid, 9, 9)[0], 255);
        // PGM 头
        let p = pgm_bytes(2, 1, &[0, 255]);
        assert!(p.starts_with(b"P5\n2 1\n255\n"));
        assert_eq!(p.len(), 11 + 2);
    }
}
