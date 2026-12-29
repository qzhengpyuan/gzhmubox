//! 统一身份认证（CAS）登录：完全不经过浏览器。
//!
//! 学校这套 CAS 是「Apereo CAS + 前端 RSA 加密」的改版：
//! - `GET /cas/login?service=...` 给出带 `execution` 令牌的登录页；
//! - `GET /cas/encrypt/getRasKey` 给出 RSA 公钥，账号与密码在前端用 JSEncrypt 加密；
//! - `GET /cas/captcha?id=<uuid>` 返回 `data:image/png;base64,...` 的验证码；
//! - `POST /cas/login?service=...` 带 `username` / `password` / `captcha` / `_eventId=submit` / `execution`。
//!
//! 原来把网页塞进 WebKit 里让用户登，那套在 Linux WebKitGTK 上跑不动学校的前端；
//! 现在改成自己发请求，登录成功后拿到 TGC，再去 WebVPN 换 `wengine_vpn_ticket`。

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use rand::thread_rng;
use rsa::{pkcs8::DecodePublicKey, Pkcs1v15Encrypt, RsaPublicKey};
use std::sync::Mutex;

const SSO: &str = "https://sso.gzhmu.edu.cn";
const CAS_LOGIN: &str = "https://sso.gzhmu.edu.cn/cas/login";
pub const WEBVPN: &str = "https://webvpn.gzhmu.edu.cn/";

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// 整个登录过程共用的 cookie 罐（不落盘，除非调用 `save_session`）。
static JAR: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// 一次登录流程里的临时状态：execution 令牌与 RSA 公钥。
static CTX: Mutex<Option<(String, String)>> = Mutex::new(None);

/// 第二段（WebVPN 代理路径上的 CAS）的临时状态：登录 URL 与 RSA 公钥。
static CTX2: Mutex<Option<(String, String, String)>> = Mutex::new(None);

fn jar_snapshot() -> Vec<(String, String)> {
    JAR.lock().map(|j| j.clone()).unwrap_or_default()
}

fn jar_set(name: &str, value: &str) {
    if let Ok(mut j) = JAR.lock() {
        j.retain(|(k, _)| k != name);
        j.push((name.to_string(), value.to_string()));
    }
}

fn jar_clear() {
    if let Ok(mut j) = JAR.lock() {
        j.clear();
    }
}

fn jar_header() -> String {
    jar_snapshot()
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// 从 `Set-Cookie` 头里抠出 name=value（忽略 Path/Domain/HttpOnly 等属性）。
fn absorb(set_cookies: impl Iterator<Item = String>) {
    for raw in set_cookies {
        let first = raw.split(';').next().unwrap_or("");
        if let Some((k, v)) = first.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            if !k.is_empty() {
                jar_set(k, v);
            }
        }
    }
}

fn client() -> Result<reqwest::Client, String> {
    crate::http::async_builder()
        .user_agent(UA)
        .timeout(std::time::Duration::from_secs(20))
        // 校内站点（jwgl/self/sso）绝不能走环境里的 http_proxy：FlClash 一开就会把内网
        // 请求丢给 127.0.0.1:7897，表现为「请求失败 / 连接被拒绝」。
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("HTTP 客户端创建失败：{e}"))
}

struct Hop {
    status: u16,
    location: Option<String>,
    body: String,
    /// 实际连到的地址（宿主机:端口）；走代理/VPN 时能看出请求到底去了哪。
    remote: String,
    /// 响应头里的 Server，出问题时用来分辨是学校服务器还是中间层。
    server: String,
}

async fn go(method: reqwest::Method, url: &str, form: Option<Vec<(&str, String)>>) -> Result<Hop, String> {
    go_inner(method, url, form, true, &[]).await
}

/// 直连、不经过 WebVPN 路由。CAS 登录/取票必须用它：begin_for 的第一跳是
/// sso.gzhmu.edu.cn，若被 route 改写成 WebVPN 地址，而 WebVPN 还没登录，就会拿到 483，
/// 表现为手机端验证码都取不到。
async fn go_direct(method: reqwest::Method, url: &str, form: Option<Vec<(&str, String)>>) -> Result<Hop, String> {
    go_inner(method, url, form, false, &[]).await
}

async fn go_inner(
    method: reqwest::Method,
    url: &str,
    form: Option<Vec<(&str, String)>>,
    route_it: bool,
    extra: &[(&str, String)],
) -> Result<Hop, String> {
    // 校外时把教务地址换成 WebVPN 加密地址；Location 也跟着换，否则 302 一出代理就断了。
    // CAS 自身走 go_direct，不能被换。
    let target = if route_it { route(url) } else { url.to_string() };
    // 出错时日志里要能看到「打到哪、返回什么」，否则用户发来的日志只有一句失败。
    let label = format!("{} {}", method.as_str(), target);
    let c = client()?;
    let mut req = c.request(method, &target);
    let jar = jar_header();
    if !jar.is_empty() {
        req = req.header(reqwest::header::COOKIE, jar);
    }
    for (k, v) in extra {
        req = req.header(*k, v.as_str());
    }
    if let Some(f) = form {
        let body = f
            .iter()
            .map(|(k, v)| format!("{}={}", urlencode(k), urlencode(v)))
            .collect::<Vec<_>>()
            .join("&");
        req = req
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body);
    }
    let resp = req.send().await.map_err(|e| {
        crate::logs::warn("http", format!("{label} 请求失败：{e}"));
        format!("请求失败：{e}")
    })?;
    let status = resp.status().as_u16();
    absorb(
        resp.headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(|s| s.to_string()),
    );
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        // 这里就换成绝对地址并走同一条路由：调用方拿到的 Location 一定是「下一跳该发去的地方」。
        .map(|s| if route_it { route(&absolute(&target, s)) } else { absolute(&target, s) });
    let remote = resp.remote_addr().map(|a| a.to_string()).unwrap_or_default();
    let server = resp
        .headers()
        .get(reqwest::header::SERVER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = resp.text().await.unwrap_or_default();
    if status >= 400 {
        crate::logs::warn(
            "http",
            format!("{label} -> {status} 实际 {remote} Server {server}"),
        );
    }
    Ok(Hop { status, location, body, remote, server })
}

fn origin(url: &str) -> String {
    match url.find("://") {
        Some(i) => {
            let rest = &url[i + 3..];
            let host = rest.split('/').next().unwrap_or(rest);
            format!("{}{}", &url[..i + 3], host)
        }
        None => SSO.to_string(),
    }
}

fn absolute(base: &str, loc: &str) -> String {
    if loc.starts_with("http") {
        loc.to_string()
    } else if loc.starts_with('/') {
        format!("{}{}", origin(base), loc)
    } else {
        format!("{}/{}", base.trim_end_matches('/'), loc)
    }
}

/// 只在校内解析得到的站点：教务。统一身份认证必须始终直连（见 go_direct），
/// 自助服务有自己的传输层，不能经这里改写。
const CAMPUS_HOSTS: [&str; 1] = ["jwgl.gzhmu.edu.cn"];

/// 校内地址 → WebVPN 加密地址。已经是 WebVPN 地址、或不是校内站点时返回 None。
///
/// 校外（教务直连不通）时所有教务请求都得先换成这个地址，否则请求会打到
/// 校外解析不到的域名上，表现为「请求失败」而不是「没登录」。
fn vpn_target(url: &str) -> Option<String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    if !CAMPUS_HOSTS.contains(&host_of(url)) {
        return None;
    }
    crate::webvpn::encrypt_url(url).ok()
}

/// URL 里的主机名（去端口）。`jwgl.gzhmu.edu.cn.evil.com` 这种前缀伪装必须匹配不上，
/// 所以只取 `://` 到第一个 `/` 之间那段做全等比较，不做包含判断。
fn host_of(url: &str) -> &str {
    let rest = match url.split_once("://") {
        Some((_, r)) => r,
        None => return "",
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    match authority.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h,
        _ => authority,
    }
}

/// 直连可达性缓存：每个请求都探一次会把登录流程拖成十几秒，所以 60 秒内复用上一次结果。
static DIRECT_AT: Mutex<Option<(std::time::Instant, bool)>> = Mutex::new(None);

/// 切换通道后清掉探测缓存，否则最长 60 秒内仍按上一次的结果走。
pub fn invalidate_direct_cache() {
    let mut g = DIRECT_AT.lock().unwrap_or_else(|e| e.into_inner());
    *g = None;
}

/// 现在能不能直接连教务站点（校内直连）。给别的模块判定用，60 秒内复用上次探测结果。
pub fn campus_direct() -> bool {
    direct_ok()
}

/// 统一身份认证能不能从校内直连：校内地址是 10.168.198.124。
/// 公网 DNS 也会把 sso.gzhmu.edu.cn 解析到公网并打开登录页（2026-12-29 实测），
/// 所以不能只看页面能不能打开，必须确认解析结果落在校内网段；否则校外会被
/// 误判成校内、走直连教务后连不上，验证码通过也报「教务会话没建起来」。
/// 认证网关不可达时（热点占用 192.168.12.0/24、有线宿舍口、分流代理）靠它判断
/// 人在校园网，别把校内误判成校外去走 WebVPN。
pub fn cas_direct() -> bool {
    use std::net::ToSocketAddrs;
    let host = SSO.trim_start_matches("https://").trim_end_matches('/');
    let Ok(addrs) = (host, 443u16).to_socket_addrs() else {
        return false;
    };
    if !addrs.into_iter().any(|a| is_campus_ip(a.ip())) {
        return false;
    }
    let Ok(c) = crate::http::blocking()
        .timeout(std::time::Duration::from_millis(2500))
        .no_proxy()
        // 这套 CAS 对空 UA 直接回 500（curl 实测：不带 UA 500，带 UA 200）
        .user_agent(UA)
        .build()
    else {
        return false;
    };
    let Ok(r) = c.get(CAS_LOGIN).send() else {
        return false;
    };
    r.status().as_u16() == 200
        && r.text().map(|t| is_cas_login_page(&t)).unwrap_or(false)
}

fn is_campus_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => v6.is_loopback(),
    }
}

/// 页面像不像 CAS 登录表单：WebVPN 的 483 空白页、教务的脚本跳转页都不算。
fn is_cas_login_page(body: &str) -> bool {
    body.contains("统一身份认证") && body.contains("captcha")
}

fn direct_ok() -> bool {
    let mode = crate::channel::mode();
    if mode != crate::channel::AUTO {
        return crate::channel::use_direct(&mode, true);
    }
    let mut g = DIRECT_AT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = *g {
        if at.elapsed() < std::time::Duration::from_secs(60) {
            return v;
        }
    }
    // 校内一律直连：此时教务还没登录，direct_reachable() 会因为 xsMain 被甩回
    // 认证页而返回 false，若拿它判定就会把刚拿到的 TGC 请求改走 WebVPN，表现为
    // 「账号密码已通过，但教务会话没建立起来」。网关不可达时先退到统一身份认证，
    // 再退回教务主页探测：热点抢占 192.168.12.0/24、有线宿舍口、分流代理都会让
    // 网关探测失败，但 CAS（10.168.198.124）在校内一直直连可达。
    let v = crate::net::inside_campus() || cas_direct() || crate::edu::direct_reachable();
    *g = Some((std::time::Instant::now(), v));
    v
}

/// 这个地址该发去哪里：校内直连发原地址，校外发 WebVPN 加密地址。
fn route(url: &str) -> String {
    let Some(vpn) = vpn_target(url) else {
        return url.to_string();
    };
    crate::channel::resolve_route(&crate::channel::mode(), direct_ok(), url, Some(&vpn))
}

/// 登录第一阶段：取 `execution`、RSA 公钥、验证码图（base64，可直接塞进 `<img>`）。
#[derive(serde::Serialize)]
pub struct Challenge {
    pub captcha: String,
}

pub async fn begin() -> Result<Challenge, String> {
    begin_for(WEBVPN).await
}

/// 同一套流程，换一个 CAS 的 `service`：门户（portal）与其它业务系统各用各的服务票。
pub async fn begin_for(service_url: &str) -> Result<Challenge, String> {
    jar_clear();
    let service = urlencode(service_url);
    let hop = go_direct(reqwest::Method::GET, &format!("{CAS_LOGIN}?service={service}"), None).await?;
    if hop.status != 200 {
        return Err(format!("打不开登录页（HTTP {}）", hop.status));
    }
    let execution = RE_EXEC
        .captures(&hop.body)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| "登录页里没找到 execution 令牌".to_string())?;

    let key_hop = go_direct(reqwest::Method::GET, &format!("{SSO}/cas/encrypt/getRasKey"), None).await?;
    let key_json: serde_json::Value =
        serde_json::from_str(&key_hop.body).map_err(|_| "公钥接口返回的不是 JSON".to_string())?;
    let pubkey = key_json
        .get("data")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "公钥接口里没有 data".to_string())?
        .to_string();

    let id = uuid::new_uuid();
    let cap_hop = go_direct(reqwest::Method::GET, &format!("{SSO}/cas/captcha?id={id}"), None).await?;
    let cap_json: serde_json::Value =
        serde_json::from_str(&cap_hop.body).map_err(|_| "验证码接口返回的不是 JSON".to_string())?;
    let data_url = cap_json
        .get("data")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("验证码接口没给图：{}", truncate(&cap_hop.body, 120)))?;
    let png = data_url.split_once(',').map(|x| x.1).unwrap_or(data_url).to_string();

    if let Ok(mut ctx) = CTX.lock() {
        *ctx = Some((execution, pubkey));
    }
    Ok(Challenge { captcha: png })
}

fn rsa_encrypt(pubkey_b64: &str, plain: &str) -> Result<String, String> {
    let der = B64
        .decode(pubkey_b64.trim())
        .map_err(|e| format!("公钥 base64 解不开：{e}"))?;
    let key = RsaPublicKey::from_public_key_der(&der).map_err(|e| format!("公钥解析失败：{e}"))?;
    let mut rng = thread_rng();
    let ct = key
        .encrypt(&mut rng, Pkcs1v15Encrypt, plain.as_bytes())
        .map_err(|e| format!("RSA 加密失败：{e}"))?;
    Ok(B64.encode(ct))
}

/// 登录第二阶段：提交账号密码与验证码。成功返回 `Ok(true)` 并把会话留在 cookie 罐里。
pub async fn login(account: &str, password: &str, captcha: &str) -> Result<(), String> {
    login_for(WEBVPN, account, password, captcha).await
}

/// 把登录表单（RSA 加密后的账号密码 + 验证码）POST 给 CAS，返回那一次响应。
/// 账号密码只在内存里加密后送出，不落盘；`CTX` 里是 `begin_for` 取回的 execution 与公钥。
async fn post_login(
    service_url: &str,
    account: &str,
    password: &str,
    captcha: &str,
) -> Result<Hop, String> {
    let (execution, pubkey) = CTX
        .lock()
        .ok()
        .and_then(|c| c.clone())
        .ok_or_else(|| "还没取到登录页，请先点「换一张」刷新".to_string())?;
    let user_enc = rsa_encrypt(&pubkey, account)?;
    let pass_enc = rsa_encrypt(&pubkey, password)?;
    let service = urlencode(service_url);
    let form = vec![
        ("username", user_enc),
        ("password", pass_enc),
        ("captcha", captcha.trim().to_string()),
        ("_eventId", "submit".to_string()),
        ("geolocation", String::new()),
        ("execution", execution),
    ];
    go_direct(
        reqwest::Method::POST,
        &format!("{CAS_LOGIN}?service={service}"),
        Some(form),
    )
    .await
}

/// 与 `login` 相同，但登录后跟的是指定的 `service`。
pub async fn login_for(
    service_url: &str,
    account: &str,
    password: &str,
    captcha: &str,
) -> Result<(), String> {
    let hop = post_login(service_url, account, password, captcha).await?;

    // 成功：302 到 service（带 ticket）；失败：200 回到登录页带错误文案
    if (300..400).contains(&hop.status) {
        let mut next = hop
            .location
            .clone()
            .ok_or_else(|| "登录返回了重定向但没给地址".to_string())?;
        // 跟着 CAS 的服务票走完，把 WebVPN 的会话也一起拿到
        for _ in 0..10 {
            let url = absolute(SSO, &next);
            let h = go(reqwest::Method::GET, &url, None).await?;
            match (h.status, h.location.clone()) {
                (300..=399, Some(loc)) => next = absolute(&url, &loc),
                _ => break,
            }
        }
        return Ok(());
    }
    let msg = pick_error(&hop.body).unwrap_or_else(|| format!("登录失败（HTTP {}）", hop.status));
    Err(msg)
}

/// 与 `login_for` 相同，但不跟随后续跳转，而是把 CAS 给的服务票（`ticket=ST-...`）返回。
/// 门户走的是 OAuth：拿到票之后还要用它去换 `authorize_code` → `access_token`。
pub async fn login_for_ticket(
    service_url: &str,
    account: &str,
    password: &str,
    captcha: &str,
) -> Result<String, String> {
    let hop = post_login(service_url, account, password, captcha).await?;
    if (300..400).contains(&hop.status) {
        let loc = hop.location.clone().unwrap_or_default();
        return match loc.split_once("ticket=") {
            Some((_, t)) => Ok(t.split('&').next().unwrap_or(t).to_string()),
            None => Err(format!("重定向里没有 ticket：{loc}")),
        };
    }
    let msg = pick_error(&hop.body).unwrap_or_else(|| format!("登录失败（HTTP {}）", hop.status));
    Err(msg)
}

/// 用已有的 TGC 走一遍 CAS 的 service 登录，把服务侧会话（比如 jwgl 的
/// JSESSIONID/bzb_jsxsd）真正建起来。第一跳 CAS 必须直连；之后的跳转交给 `go`，
/// 校外时 jwgl 那一跳会被 route 换成 WebVPN 地址。
pub async fn establish_service(service_url: &str) -> Result<(), String> {
    if jar_snapshot().iter().all(|(k, _)| k != "TGC") {
        return Err("没有 CAS 登录态（TGC）".to_string());
    }
    let mut cur = format!("{CAS_LOGIN}?service={}", urlencode(service_url));
    let mut hop = go_direct(reqwest::Method::GET, &cur, None).await?;
    for _ in 0..12 {
        let Some(loc) = hop.location.clone() else {
            return Ok(());
        };
        cur = absolute(&cur, &loc);
        hop = go(reqwest::Method::GET, &cur, None).await?;
    }
    Ok(())
}

/// 提交账号密码验证码，**只认 CAS 那一跳**：302 带票就算账号密码通过。
/// 随后用这张票把服务侧会话建起来，但这一步失败不影响“账号密码正确”的结论，
/// 由调用方的 `connect()` 决定是否报错。
pub async fn login_accept(
    service_url: &str,
    account: &str,
    password: &str,
    captcha: &str,
) -> Result<(), String> {
    let hop = post_login(service_url, account, password, captcha).await?;
    if (300..400).contains(&hop.status) {
        // 票已经发出；不消费它的话，connect() 重新 GET 会让 CAS 再发一张，
        // 校内直连能碰巧成功，校外/慢链路下经常两头都没建起 jwgl 会话。
        let _ = establish_service(service_url).await;
        return Ok(());
    }
    Err(pick_error(&hop.body).unwrap_or_else(|| format!("登录失败（HTTP {}）", hop.status)))
}

/// 拿 CAS 的服务票去 WebVPN 换一个 wengine_vpn_ticket。
///
/// 正确入口是 `CAS /cas/login?service=<webvpn>`：带着 TGC 去要票，CAS 直接
/// 302 出 `?ticket=ST-...`，跟过去 WebVPN 就把会话建好了。
/// （从 WebVPN 首页 `/login` 绕是不行的：那条路要再登一次 CAS，会转圈。）
pub async fn webvpn_handshake() -> Result<String, String> {
    if jar_snapshot().iter().all(|(k, _)| k != "TGC") {
        return Err("没有 CAS 登录态（TGC），先登录一次".to_string());
    }
    let service = urlencode(WEBVPN);
    let mut url = format!("{CAS_LOGIN}?service={service}");
    let mut got_ticket = false;
    // 第一跳 CAS 必须直连；之后的跳转会落到 WebVPN，交给 go 正常路由。
    let mut h = go_direct(reqwest::Method::GET, &url, None).await?;
    for _ in 0..12 {
        let Some(loc) = h.location.clone() else {
            break;
        };
        if loc.contains("ticket=ST-") {
            got_ticket = true;
        }
        let next = absolute(&url, &loc);
        if next == url {
            break;
        }
        url = next;
        h = go(reqwest::Method::GET, &url, None).await?;
    }
    if !got_ticket {
        return Err("CAS 没给服务票（登录态可能过期了）".to_string());
    }
    // 票拿到了不等于 WebVPN 会话建起来了：代理路径上的 CAS OAuth 看不到直连 TGC，
    // 最后会停在它自己的登录页（带 execution 表单）。这时旧 wengine cookie 还在，
    // 只看 cookie 会假报成功；必须交给第二段重新登录。
    if url.contains("/cas/login")
        || h.body.contains("name=\"execution\"")
        || h.body.contains("name='execution'")
    {
        return Err("WebVPN 授权要重新登录（TGC 续不了 WebVPN）".to_string());
    }
    let n = jar_snapshot().len();
    if vpn_ready() {
        Ok(format!("WebVPN 会话已建立（cookie {n} 条）"))
    } else {
        Err("WebVPN 没给出 wengine_vpn_ticket".to_string())
    }
}

/// 第二段登录：WebVPN 自己那套 OAuth 会在**代理路径上**再要一次 CAS 登录
/// （`https://webvpn.gzhmu.edu.cn/https/<加密 sso 主机>/cas/login?service=...`），
/// 那一次它看不到我们直连 CAS 拿到的 TGC，所以只能再填一次验证码。
///
/// 这里走一遍 `/login` 的重定向链，落到那张登录页上，把 execution、公钥、验证码取回来。
pub async fn begin_vpn() -> Result<String, String> {
    let mut url = format!("{WEBVPN}login");
    let mut page = String::new();
    let mut login_url = String::new();
    for _ in 0..10 {
        let h = go(reqwest::Method::GET, &url, None).await?;
        match (h.status, h.location.clone()) {
            (300..=399, Some(loc)) => url = absolute(&url, &loc),
            _ => {
                if h.body.contains("name=\"execution\"") {
                    login_url = url.clone();
                    page = h.body;
                }
                break;
            }
        }
    }
    if login_url.is_empty() || !login_url.contains("/cas/login") {
        return Err("没找到 WebVPN 授权要用的 CAS 登录页".to_string());
    }
    let execution = RE_EXEC
        .captures(&page)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| "授权页里没找到 execution 令牌".to_string())?;
    let cas_base = login_url
        .split("/cas/login")
        .next()
        .ok_or_else(|| "授权页地址不对".to_string())?
        .to_string();

    let key_hop = go(reqwest::Method::GET, &format!("{cas_base}/cas/encrypt/getRasKey"), None).await?;
    let key_json: serde_json::Value =
        serde_json::from_str(&key_hop.body).map_err(|_| "授权页的公钥不是 JSON".to_string())?;
    let pubkey = key_json
        .get("data")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "授权页公钥接口里没有 data".to_string())?
        .to_string();

    let id = uuid::new_uuid();
    let cap_hop = go(reqwest::Method::GET, &format!("{cas_base}/cas/captcha?id={id}"), None).await?;
    let cap_json: serde_json::Value =
        serde_json::from_str(&cap_hop.body).map_err(|_| "授权页验证码不是 JSON".to_string())?;
    let data_url = cap_json
        .get("data")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("授权页没给验证码图：{}", truncate(&cap_hop.body, 120)))?;
    let png = data_url.split_once(',').map(|x| x.1).unwrap_or(data_url).to_string();

    if let Ok(mut ctx) = CTX2.lock() {
        *ctx = Some((login_url, execution, pubkey));
    }
    Ok(png)
}

/// 第二段登录提交：账号密码复用第一段的那份，验证码必须重填。
pub async fn login_vpn(account: &str, password: &str, captcha: &str) -> Result<(), String> {
    let (login_url, execution, pubkey) = CTX2
        .lock()
        .ok()
        .and_then(|c| c.clone())
        .ok_or_else(|| "还没取到授权页，请先点「换一张」".to_string())?;
    let form = vec![
        ("username", rsa_encrypt(&pubkey, account)?),
        ("password", rsa_encrypt(&pubkey, password)?),
        ("captcha", captcha.trim().to_string()),
        ("_eventId", "submit".to_string()),
        ("geolocation", String::new()),
        ("execution", execution),
    ];
    let hop = go(reqwest::Method::POST, &login_url, Some(form)).await?;
    if !(300..400).contains(&hop.status) {
        return Err(pick_error(&hop.body).unwrap_or_else(|| format!("授权失败（HTTP {}）", hop.status)));
    }
    let mut url = absolute(&login_url, hop.location.as_deref().unwrap_or("/"));
    for _ in 0..12 {
        let h = go(reqwest::Method::GET, &url, None).await?;
        let Some(loc) = h.location.clone() else { break };
        let next = absolute(&url, &loc);
        if next == url {
            break;
        }
        url = next;
    }
    if vpn_ready() {
        Ok(())
    } else {
        Err("授权走完了但没拿到 wengine_vpn_ticket".to_string())
    }
}

/// 用当前会话取一个 WebVPN 地址（明文路径）。
pub async fn get_vpn(path: &str) -> Result<String, String> {
    let url = if path.starts_with("http") {
        path.to_string()
    } else {
        format!("https://webvpn.gzhmu.edu.cn{}", path)
    };
    let h = go(reqwest::Method::GET, &url, None).await?;
    if h.status == 200 {
        Ok(h.body)
    } else {
        Err(format!("HTTP {}（{}）", h.status, truncate(&h.body, 80)))
    }
}

/// WebVPN 的会话票拿到没有。
pub fn vpn_ready() -> bool {
    jar_snapshot().iter().any(|(k, _)| k.contains("wengine_vpn_ticket"))
}

/// WebVPN 会话是否真的可用：cookie 里有没有 wengine 不算数，打开首页看它是不是
/// 把我们送回登录页。代理 CAS 那一套用的是它自己的登录态，跟直连 TGC 不共享。
pub async fn vpn_session_ok() -> bool {
    let Ok(h) = go(reqwest::Method::GET, WEBVPN, None).await else {
        return false;
    };
    if h.status >= 400 {
        return false;
    }
    if h.location
        .as_deref()
        .map(|l| l.contains("/login"))
        .unwrap_or(false)
    {
        return false;
    }
    !h.body.contains("name=\"execution\"") && !h.body.contains("name='execution'")
}

/// 用当前 cookie 罐取一个页面（登录后探查用）。返回 `(状态码, 正文)`。
pub async fn get_with_jar(url: &str) -> Result<(u16, String), String> {
    let hop = go(reqwest::Method::GET, url, None).await?;
    Ok((hop.status, hop.body))
}

/// 用已有的 TGC 换一张指定 `service` 的服务票（不重新输账号密码，也不用验证码）。
/// 只有 CAS 认为你还登录着才会成功；否则返回 Err（需要重新登录）。
pub async fn ticket_for(service_url: &str) -> Result<String, String> {
    let service = urlencode(service_url);
    let hop = go_direct(reqwest::Method::GET, &format!("{CAS_LOGIN}?service={service}"), None).await?;
    if hop.status == 200 {
        return Err("统一身份认证要求重新登录（TGC 已失效）".into());
    }
    let loc = hop.location.unwrap_or_default();
    if let Some(i) = loc.find("ticket=") {
        let t = &loc[i + 7..];
        let t = t.split('&').next().unwrap_or(t);
        if !t.is_empty() {
            return Ok(t.to_string());
        }
    }
    Err(format!("没拿到服务票（HTTP {}）", hop.status))
}

/// 用当前 cookie 罐发一个表单 POST（教务的查询接口都是这种）。返回 `(状态码, 正文)`。
pub async fn post_form_with_jar(url: &str, form: Vec<(&str, String)>) -> Result<(u16, String), String> {
    let hop = go(reqwest::Method::POST, url, Some(form)).await?;
    Ok((hop.status, hop.body))
}

/// 带自定义请求头的 GET（WebVPN 对纯 GET 的 HTML 会换成壳页，XHR 头才透传）。
pub async fn get_with_headers(url: &str, headers: Vec<(&'static str, String)>) -> Result<(u16, String), String> {
    let hop = go_inner(reqwest::Method::GET, url, None, true, &headers).await?;
    Ok((hop.status, hop.body))
}

/// 带自定义请求头的 POST：学校个别接口要看 Referer / X-Requested-With。
pub async fn post_form_with_headers(
    url: &str,
    form: Vec<(&str, String)>,
    headers: Vec<(&'static str, String)>,
) -> Result<(u16, String), String> {
    let hop = go_inner(reqwest::Method::POST, url, Some(form), true, &headers).await?;
    Ok((hop.status, hop.body))
}

/// 同上，但跟着 POST 的 3xx 走。教务的查询接口在部分账号/会话下会
/// 先 302 到结果页，不跟就只能看到 “HTTP 302”。最多跟 4 跳，最终仍 3xx 就原样返回。
pub async fn post_form_follow(url: &str, form: Vec<(&str, String)>) -> Result<(u16, String), String> {
    let (st, body, _, _) = post_form_follow_hop(url, form).await?;
    Ok((st, body))
}

/// 同 `post_form_follow`，额外带回实际连接的地址与 Server 头，排障用。
pub async fn post_form_follow_hop(
    url: &str,
    form: Vec<(&str, String)>,
) -> Result<(u16, String, String, String), String> {
    let retry = form.clone();
    let mut hop = go(reqwest::Method::POST, url, Some(form)).await?;
    // 校外 WebVPN 的 wengine 票过期时，POST 会被甩回 webvpn/login。
    // 用 CAS 的 TGC 重新握一次手，再重发这一次请求。
    if (300..400).contains(&hop.status)
        && hop.location.as_deref().map_or(false, |l| l.contains("webvpn.gzhmu.edu.cn/login"))
    {
        let hs = webvpn_handshake().await;
        if let Err(e) = hs {
            return Err(format!(
                "WebVPN 授权已过期，请回「教务」页重新登录一次（{e}）"
            ));
        }
        hop = go(reqwest::Method::POST, url, Some(retry)).await?;
    }
    if !(300..400).contains(&hop.status) {
        return Ok((hop.status, hop.body, hop.remote, hop.server));
    }
    let mut cur = absolve(url, hop.location.as_deref().unwrap_or_default());
    if cur.is_empty() {
        return Ok((hop.status, hop.body, hop.remote, hop.server));
    }
    for _ in 0..4 {
        let h = go(reqwest::Method::GET, &cur, None).await?;
        if (300..400).contains(&h.status) {
            match h.location.clone() {
                Some(next) if !next.is_empty() => cur = absolve(&cur, &next),
                _ => return Ok((h.status, h.body, h.remote, h.server)),
            }
        } else {
            return Ok((h.status, h.body, h.remote, h.server));
        }
    }
    Ok((hop.status, hop.body, hop.remote, hop.server))
}

fn absolve(base: &str, loc: &str) -> String {
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return loc.to_string();
    }
    if loc.starts_with('/') {
        return format!("{}{}", origin(base), loc);
    }
    let trimmed = base.split('?').next().unwrap_or(base);
    let dir = match trimmed.rfind('/') {
        Some(i) => &trimmed[..=i],
        None => trimmed,
    };
    format!("{dir}{loc}")
}

/// 抓一个页面，跟 3xx 与页面里的 `window.location.href='…'` 脚本跳转。
/// 教务（jwgl jsxsd）用后者把未登录用户甩回 CAS，靠它才能走完整链路。
pub async fn fetch_page(url: &str) -> Result<(u16, String), String> {
    let mut cur = url.to_string();
    for _ in 0..8 {
        let hop = go(reqwest::Method::GET, &cur, None).await?;
        if (300..400).contains(&hop.status) {
            match hop.location {
                Some(l) => { cur = absolve(&cur, &l); continue; }
                None => return Ok((hop.status, hop.body)),
            }
        }
        if let Some(next) = script_jump(&hop.body) {
            cur = absolve(&cur, &next);
            continue;
        }
        return Ok((hop.status, hop.body));
    }
    Err("跳转次数过多".into())
}

fn script_jump(body: &str) -> Option<String> {
    let key = "window.location.href=";
    let i = body.find(key)?;
    let rest = &body[i + key.len()..];
    let q = rest.find(['\'', '"'])?;
    let quote = rest.as_bytes()[q] as char;
    let after = &rest[q + 1..];
    let end = after.find(quote)?;
    let url = after[..end].trim();
    if url.is_empty() { None } else { Some(url.to_string()) }
}

pub fn cookies() -> Vec<(String, String)> {
    jar_snapshot()
}

pub fn logout() {
    jar_clear();
    let _ = std::fs::remove_file(session_file());
}

pub fn session_file() -> std::path::PathBuf {
    crate::paths::file("portal-session.json")
}

pub fn save_session() -> Result<usize, String> {
    let jar = jar_snapshot();
    if jar.is_empty() {
        return Err("还没有会话可存".to_string());
    }
    let path = session_file();
    std::fs::write(&path, serde_json::to_string_pretty(&jar).unwrap_or_default())
        .map_err(|e| format!("写会话失败：{e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(jar.len())
}

pub fn load_session() -> usize {
    let Ok(t) = std::fs::read_to_string(session_file()) else { return 0 };
    let Ok(list) = serde_json::from_str::<Vec<(String, String)>>(&t) else { return 0 };
    if let Ok(mut j) = JAR.lock() {
        *j = list.clone();
    }
    list.len()
}

// ---------- 小工具 ----------

static RE_EXEC: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"name="execution"\s+value="([^"]+)""#).expect("execution 正则")
});

/// 从登录失败页里挑出人能看懂的提示。
fn pick_error(html: &str) -> Option<String> {
    for key in [
        "验证码错误",
        "用户名或密码错误",
        "密码错误",
        "账号或密码错误",
        "用户不存在",
        "账号不存在",
        "账号已被锁定",
        "验证码已过期",
        "请输入验证码",
    ] {
        if html.contains(key) {
            return Some(key.to_string());
        }
    }
    None
}

fn truncate(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n { format!("{t}…") } else { t }
}

pub fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

mod uuid {
    pub fn new_uuid() -> String {
        let mut bytes = [0u8; 16];
        getrandom(&mut bytes);
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let h = |i: usize| format!("{:02x}", bytes[i]);
        format!(
            "{}{}{}{}-{}{}-{}{}-{}{}-{}{}{}{}{}{}",
            h(0), h(1), h(2), h(3), h(4), h(5), h(6), h(7), h(8), h(9), h(10), h(11), h(12), h(13), h(14), h(15)
        )
    }

    fn getrandom(buf: &mut [u8]) {
        use rand::RngCore;
        rand::thread_rng().fill_bytes(buf);
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn campus_hosts_are_encrypted() {
        let u = vpn_target("https://jwgl.gzhmu.edu.cn/jsxsd/kscj/cjcx_list").unwrap();
        assert!(u.starts_with("https://webvpn.gzhmu.edu.cn/https/"), "{u}");
        assert!(u.ends_with("/jsxsd/kscj/cjcx_list"), "{u}");
    }

    #[test]
    fn cas_service_ticket_keeps_scheme_and_query() {
        // CAS 发回来的 service 是 http + 尾斜杠 + ticket，加密后 scheme 段必须还是 http
        let u = vpn_target("http://jwgl.gzhmu.edu.cn/jsxsd/?ticket=ST-1").unwrap();
        assert!(u.starts_with("https://webvpn.gzhmu.edu.cn/http/"), "{u}");
        assert!(u.ends_with("/jsxsd/?ticket=ST-1"), "{u}");
    }

    #[test]
    fn only_campus_hosts_get_rewritten() {
        // CAS 登录/取票始终直连，不能再被改写成 WebVPN 地址，否则未登录 WebVPN 时必得 483
        assert!(vpn_target("https://sso.gzhmu.edu.cn/cas/login").is_none());
        assert!(vpn_target("https://self.gzhmu.edu.cn/login/").is_none());
        assert!(vpn_target("https://webvpn.gzhmu.edu.cn/https/abc/x").is_none());
        assert!(vpn_target("https://www.gzhmu.edu.cn/").is_none());
        // 前缀伪装不算同一个站点
        assert!(vpn_target("https://jwgl.gzhmu.edu.cn.evil.com/jsxsd/").is_none());
        assert_eq!(host_of("https://jwgl.gzhmu.edu.cn:8443/a/b"), "jwgl.gzhmu.edu.cn");
    }

    #[test]
    fn cas_page_is_recognized() {
        // 校内 CAS 登录页：带标题文字与验证码
        assert!(is_cas_login_page(
            "<html><title>统一身份认证</title><img id=\"captcha\" src=\"/cas/captcha\"></html>"
        ));
        // WebVPN 在校内回的 483 空白页
        assert!(!is_cas_login_page("<!DOCTYPE html><html lang=\"zh-CN\"><head>"));
        // 教务未登录时回的脚本跳转页
        assert!(!is_cas_login_page(
            "<script>window.location.href='https://sso.gzhmu.edu.cn/cas/login?service=x'</script>"
        ));
    }

    #[test]
    fn public_cas_ip_is_not_campus() {
        // 校外公网 DNS 现在把 sso.gzhmu.edu.cn 解到公网，不能当成校内
        assert!(!is_campus_ip("210.38.57.13".parse().unwrap()));
        assert!(!is_campus_ip("120.236.166.131".parse().unwrap()));
        assert!(!is_campus_ip("2001:250:3045:4000::13".parse().unwrap()));
        assert!(is_campus_ip("10.168.198.124".parse().unwrap()));
        assert!(is_campus_ip("192.168.12.3".parse().unwrap()));
    }
}
