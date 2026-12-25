use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gzhmubox::service::{App, BodyReport, ItemView, RefreshReport, Stats};
use tauri::{Emitter, Manager, State};

// 嵌入式前端资源（ui/）由此 crate 编译期打包；改前端后本文件需有内容变更才会重编。

/// 返回给前端的统一结果：ok=true 时带 data，否则带 error。
#[derive(serde::Serialize)]
struct Resp<T: serde::Serialize> {
    ok: bool,
    data: Option<T>,
    error: Option<String>,
}

fn ok<T: serde::Serialize>(v: T) -> Resp<T> {
    Resp { ok: true, data: Some(v), error: None }
}

fn err<T: serde::Serialize>(e: impl ToString) -> Resp<T> {
    Resp { ok: false, data: None, error: Some(e.to_string()) }
}

#[tauri::command]
async fn cmd_refresh(app: State<'_, Arc<App>>) -> Result<Resp<RefreshReport>, String> {
    let a = app.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || a.refresh()).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<RefreshReport>(e),
        Err(e) => err::<RefreshReport>(e),
    })
}

#[tauri::command]
async fn cmd_query(
    app: State<'_, Arc<App>>,
    site: String,
    days: i64,
    text: String,
    scope: Option<String>,
    limit: usize,
) -> Result<Resp<Vec<ItemView>>, String> {
    let a = app.inner().clone();
    let scope = scope.unwrap_or_else(|| "title".to_string());
    let r = tauri::async_runtime::spawn_blocking(move || {
        a.query(&site, days, &text, limit, &scope)
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<Vec<ItemView>>(e),
        Err(e) => err::<Vec<ItemView>>(e),
    })
}

#[tauri::command]
async fn cmd_today(app: State<'_, Arc<App>>) -> Result<Resp<Vec<ItemView>>, String> {
    let a = app.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || a.today()).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<Vec<ItemView>>(e),
        Err(e) => err::<Vec<ItemView>>(e),
    })
}

#[tauri::command]
async fn cmd_watched(
    app: State<'_, Arc<App>>,
    days: i64,
    limit: usize,
) -> Result<Resp<Vec<ItemView>>, String> {
    let a = app.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || a.watched(days, limit)).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<Vec<ItemView>>(e),
        Err(e) => err::<Vec<ItemView>>(e),
    })
}

#[tauri::command]
async fn cmd_search(
    app: State<'_, Arc<App>>,
    q: String,
    limit: usize,
) -> Result<Resp<Vec<ItemView>>, String> {
    let a = app.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || a.search(&q, limit)).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<Vec<ItemView>>(e),
        Err(e) => err::<Vec<ItemView>>(e),
    })
}

#[tauri::command]
async fn cmd_body(app: State<'_, Arc<App>>, url: String) -> Result<Resp<String>, String> {
    let a = app.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || a.body(&url)).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_fetch_bodies(
    app: tauri::AppHandle,
    state: State<'_, Arc<App>>,
    limit: usize,
) -> Result<Resp<BodyReport>, String> {
    let a = state.inner().clone();
    let handle = app.clone();
    let progress: Arc<dyn Fn(usize, usize) + Send + Sync> = Arc::new(move |d, t| {
        let _ = handle.emit("body-progress", (d, t));
    });
    let r = tauri::async_runtime::spawn_blocking(move || a.fetch_bodies(limit, Some(progress))).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<BodyReport>(e),
        Err(e) => err::<BodyReport>(e),
    })
}

#[tauri::command]
async fn cmd_stats(app: State<'_, Arc<App>>) -> Result<Resp<Stats>, String> {
    let a = app.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || a.stats()).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<Stats>(e),
        Err(e) => err::<Stats>(e),
    })
}

#[tauri::command]
fn cmd_keywords(app: State<'_, Arc<App>>) -> Resp<Vec<String>> {
    ok(app.keywords())
}

#[tauri::command]
fn cmd_kw_text(app: State<'_, Arc<App>>) -> Resp<String> {
    ok(app.kw_text())
}

#[tauri::command]
fn cmd_kw_groups(app: State<'_, Arc<App>>) -> Resp<Vec<gzhmubox::keywords::Group>> {
    ok(app.kw_groups())
}

#[tauri::command]
fn cmd_set_kw_groups(
    app: State<'_, Arc<App>>,
    groups: Vec<gzhmubox::keywords::Group>,
) -> Resp<()> {
    match app.set_kw_groups(&groups) {
        Ok(v) => ok(v),
        Err(e) => err::<()>(e),
    }
}

#[tauri::command]
fn cmd_set_kw_text(app: State<'_, Arc<App>>, text: String) -> Resp<()> {
    match app.set_kw_text(&text) {
        Ok(v) => ok(v),
        Err(e) => err::<()>(e),
    }
}

#[tauri::command]
fn cmd_set_keywords(app: State<'_, Arc<App>>, keywords: Vec<String>) -> Resp<()> {
    match app.set_keywords(&keywords) {
        Ok(v) => ok(v),
        Err(e) => err::<()>(e),
    }
}

#[tauri::command]
fn cmd_sites(app: State<'_, Arc<App>>) -> Resp<Vec<(String, String)>> {
    ok(app.sites_json())
}


#[tauri::command]
async fn cmd_attachments(
    app: State<'_, Arc<App>>,
    url: String,
) -> Result<Resp<Vec<gzhmubox::article::Attachment>>, String> {
    let a = app.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || a.attachments(&url)).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<Vec<gzhmubox::article::Attachment>>(e),
        Err(e) => err::<Vec<gzhmubox::article::Attachment>>(e),
    })
}

#[tauri::command]
async fn cmd_download_attachment(
    app: State<'_, Arc<App>>,
    url: String,
    name: String,
    dir: Option<String>,
) -> Result<Resp<String>, String> {
    let a = app.inner().clone();
    let r = tauri::async_runtime::spawn_blocking(move || {
        let d = dir.unwrap_or_else(|| a.default_download_dir());
        a.download_attachment(&url, &name, &d)
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
fn cmd_download_dir(app: State<'_, Arc<App>>) -> Resp<String> {
    ok(app.default_download_dir())
}

#[tauri::command]
fn cmd_open_path(app: tauri::AppHandle, path: String) -> Resp<()> {
    // 用系统默认程序打开（桌面是文件管理器，Android 是 ACTION_VIEW）
    use tauri_plugin_opener::OpenerExt;
    match app.opener().open_path(&path, None::<&str>) {
        Ok(()) => ok(()),
        Err(e) => err::<()>(format!("打不开 {path}：{e}")),
    }
}


/// 打开校园门户登录窗口。用户在里面自己登录（验证码也自己填），
/// 程序只在之后读取状态与 cookie，不替用户提交任何表单。
/// 在门户窗口里执行一段 JS，把结果当字符串返回。
/// 登录态由 WebView 自己带着，不需要导出 cookie。
/// 通用：在指定窗口里跑一段 JS 并把结果取回来。
async fn eval_in_window(app: &tauri::AppHandle, label: &str, js: &str) -> Result<String, String> {
    let w = app
        .get_webview_window(label)
        .ok_or_else(|| format!("窗口 {label} 未打开"))?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    w.eval_with_callback(js.to_string(), move |res: String| {
        let _ = tx.send(res);
    })
    .map_err(|e| e.to_string())?;
    match rx.recv_timeout(std::time::Duration::from_secs(15)) {
        Ok(r) => Ok(r),
        Err(_) => Err("等待页面响应超时".to_string()),
    }
}

// ---------- 校园网 ----------
// 账号密码存在 ~/.config/gzhmubox/net.json（权限 600），只有勾了"记住"才写。

#[tauri::command]
fn cmd_net_load() -> Result<Resp<gzhmubox::net::NetSaved>, String> {
    let saved = match gzhmubox::cred::get("net") {
        Some(c) => gzhmubox::net::NetSaved { account: c.account, password: c.password, remember: true },
        None => gzhmubox::net::NetSaved::default(),
    };
    Ok(ok(saved))
}

#[tauri::command]
fn cmd_net_save(account: String, password: String, remember: bool) -> Result<Resp<()>, String> {
    let out = if remember {
        gzhmubox::cred::remember("net", &account, &password)
    } else {
        gzhmubox::cred::forget("net")
    };
    out.map_err(|e| format!("保存账号失败：{e}"))?;
    Ok(ok(()))
}

// ---------- 设置页：已保存的账号 ----------

#[tauri::command]
fn cmd_cred_list() -> Result<Resp<Vec<gzhmubox::cred::CredInfo>>, String> {
    Ok(ok(gzhmubox::cred::list()))
}

#[tauri::command]
fn cmd_cred_clear(service: String) -> Result<Resp<()>, String> {
    gzhmubox::cred::forget(&service).map_err(|e| format!("清除失败：{e}"))?;
    Ok(ok(()))
}

#[tauri::command]
fn cmd_cred_clear_all() -> Result<Resp<()>, String> {
    gzhmubox::cred::clear_all().map_err(|e| format!("清除失败：{e}"))?;
    Ok(ok(()))
}

#[tauri::command]
async fn cmd_net_login(app: tauri::AppHandle, account: String, password: String, remember: bool)
    -> Result<Resp<String>, String>
{
    let a = account.clone();
    let pw = password.clone();
    let out = tauri::async_runtime::spawn_blocking(move || gzhmubox::net::login(&a, &pw))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e)?;
    if out.ok {
        gzhmubox::net_auto::resume();
        if let Err(e) = cmd_net_save(account, password, remember) {
            let _ = e; // 保存失败不影响登录结果
        }
        let _ = app.emit("net-changed", ());
        Ok(ok(out.message))
    } else {
        Ok(err::<String>(out.message))
    }
}

#[tauri::command]
async fn cmd_net_logout(app: tauri::AppHandle) -> Result<Resp<String>, String> {
    gzhmubox::net_auto::pause();
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::net::logout)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e)?;
    let _ = app.emit("net-changed", ());
    Ok(ok(r))
}

#[tauri::command]
fn cmd_net_auto_get() -> Result<Resp<bool>, String> {
    Ok(ok(gzhmubox::net_auto::is_enabled()))
}

#[tauri::command]
fn cmd_net_auto_set(on: bool) -> Result<Resp<bool>, String> {
    gzhmubox::net_auto::set_enabled(on);
    Ok(ok(on))
}

#[tauri::command]
async fn cmd_net_devices(
    app: tauri::AppHandle,
    account: String,
) -> Result<Resp<Vec<gzhmubox::net::OnlineDevice>>, String> {
    // 优先用界面当前填的学号：不勾「记住」也能查设备；没填才回退到保存值。
    let account = if account.trim().is_empty() {
        gzhmubox::cred::get("net").map(|c| c.account).unwrap_or_default()
    } else {
        account.trim().to_string()
    };
    if account.is_empty() {
        return Ok(err::<Vec<gzhmubox::net::OnlineDevice>>("先填学号"));
    }
    let a = account.clone();
    let list = tauri::async_runtime::spawn_blocking(move || gzhmubox::net::devices(&a))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e)?;
    let _ = app.emit("net-changed", account);
    Ok(ok(list))
}

/// 查本人余额与流量（需要先认证）。
#[tauri::command]
async fn cmd_net_usage(
    app: State<'_, Arc<App>>,
    account: String,
) -> Result<Resp<gzhmubox::net::AccountInfo>, String> {
    let home = app.home.clone();
    let r = tauri::async_runtime::spawn_blocking(move || {
        let info = gzhmubox::net::user_info(&account)?;
        // 顺手记一条快照，界面用它画用量趋势
        gzhmubox::usage::record(
            &home,
            gzhmubox::usage::Point {
                date: chrono::Local::now().format("%Y-%m-%d").to_string(),
                used_gb: gzhmubox::usage::flow_gb(&info.use_flow).unwrap_or(0.0),
                avail_gb: gzhmubox::usage::flow_gb(&info.available_flow).unwrap_or(0.0),
                balance: gzhmubox::usage::balance_yuan(&info.balance).unwrap_or(0.0),
            },
        );
        Ok::<_, String>(info)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err(e),
    })
}

/// 本机记下来的用量快照（每天一条），界面画趋势用。
#[tauri::command]
fn cmd_net_history(app: State<'_, Arc<App>>) -> Resp<Vec<gzhmubox::usage::Point>> {
    ok(gzhmubox::usage::load(&app.home))
}

/// 查本人上线记录（需要先认证）。
#[tauri::command]
async fn cmd_net_records(account: String) -> Result<Resp<Vec<gzhmubox::net::OnlineRecord>>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::net::online_records(&account))
        .await
        .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err(e),
    })
}




// ---------- 自助服务（self.gzhmu.edu.cn） ----------
// 登录、状态、用量、账单、设备、安全设置、业务办理。
// 阻塞请求一律丢进 spawn_blocking，和校园网那边的写法保持一致。

#[tauri::command]
async fn cmd_self_login(
    account: String,
    password: String,
    captcha: Option<String>,
) -> Result<Resp<gzhmubox::selfsvc::SelfLogin>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        gzhmubox::selfsvc::login(&account, &password, captcha.as_deref())
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<gzhmubox::selfsvc::SelfLogin>(e),
        Err(e) => err::<gzhmubox::selfsvc::SelfLogin>(e),
    })
}

#[tauri::command]
async fn cmd_self_captcha() -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::selfsvc::fresh_captcha).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_self_status() -> Result<Resp<gzhmubox::selfsvc::SelfStatus>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::selfsvc::status).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<gzhmubox::selfsvc::SelfStatus>(e),
        Err(e) => err::<gzhmubox::selfsvc::SelfStatus>(e),
    })
}

#[tauri::command]
async fn cmd_self_online_log(
    start: String,
    end: String,
    offset: i64,
    limit: i64,
) -> Result<Resp<gzhmubox::selfsvc::SelfPage<gzhmubox::selfsvc::SelfOnline>>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        gzhmubox::selfsvc::online_log(&start, &end, offset, limit)
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<gzhmubox::selfsvc::SelfPage<gzhmubox::selfsvc::SelfOnline>>(e),
        Err(e) => err::<gzhmubox::selfsvc::SelfPage<gzhmubox::selfsvc::SelfOnline>>(e),
    })
}

#[tauri::command]
async fn cmd_self_bills(year: i64) -> Result<Resp<gzhmubox::selfsvc::SelfBills>, String> {
    let at = std::time::Instant::now();
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::selfsvc::bills(year)).await;
    Ok(match r {
        Ok(Ok(v)) => {
            gzhmubox::logs::info("cmd_self_bills", format!("{}ms ok", at.elapsed().as_millis()));
            ok(v)
        }
        Ok(Err(e)) => {
            gzhmubox::logs::warn("cmd_self_bills", format!("{}ms 失败：{e}", at.elapsed().as_millis()));
            err::<gzhmubox::selfsvc::SelfBills>(e)
        }
        Err(e) => {
            gzhmubox::logs::warn("cmd_self_bills", format!("{}ms 失败：{e}", at.elapsed().as_millis()));
            err::<gzhmubox::selfsvc::SelfBills>(e)
        }
    })
}

#[tauri::command]
async fn cmd_self_payments(
    offset: i64,
    limit: i64,
) -> Result<Resp<gzhmubox::selfsvc::SelfPage<gzhmubox::selfsvc::SelfPayment>>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::selfsvc::payments(offset, limit)).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<gzhmubox::selfsvc::SelfPage<gzhmubox::selfsvc::SelfPayment>>(e),
        Err(e) => err::<gzhmubox::selfsvc::SelfPage<gzhmubox::selfsvc::SelfPayment>>(e),
    })
}

#[tauri::command]
async fn cmd_self_devices() -> Result<Resp<Vec<gzhmubox::selfsvc::SelfDevice>>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::selfsvc::devices).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<Vec<gzhmubox::selfsvc::SelfDevice>>(e),
        Err(e) => err::<Vec<gzhmubox::selfsvc::SelfDevice>>(e),
    })
}

#[tauri::command]
async fn cmd_self_bills_all() -> Result<Resp<gzhmubox::selfsvc::SelfBillsAll>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::selfsvc::bills_all).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<gzhmubox::selfsvc::SelfBillsAll>(e),
        Err(e) => err::<gzhmubox::selfsvc::SelfBillsAll>(e),
    })
}

#[tauri::command]
async fn cmd_self_plans() -> Result<Resp<Vec<gzhmubox::selfsvc::SelfPlan>>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::selfsvc::plans).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<Vec<gzhmubox::selfsvc::SelfPlan>>(e),
        Err(e) => err::<Vec<gzhmubox::selfsvc::SelfPlan>>(e),
    })
}

/// 把前端拼好的 CSV 交给原生保存对话框，写到用户选的位置。
/// 前端不直接触发浏览器下载（WebKitGTK 里不可靠）。
#[tauri::command]
async fn cmd_export_csv(
    app: tauri::AppHandle,
    filename: String,
    csv: String,
) -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        use tauri_plugin_dialog::DialogExt as _;
        let clean = filename.replace(['/', '\\'], "_");
        let name = if clean.trim().is_empty() { "export.csv".to_string() } else { clean };
        let picked = app
            .dialog()
            .file()
            .add_filter("CSV 表格", &["csv"])
            .set_file_name(name)
            .blocking_save_file();
        let Some(fp) = picked else { return Ok("已取消导出".to_string()) };
        let path = fp.into_path().map_err(|e| format!("保存路径无效：{e}"))?;
        std::fs::write(&path, csv.as_bytes()).map_err(|e| format!("写文件失败：{e}"))?;
        Ok(format!("已导出到 {}", path.display()))
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => {
            gzhmubox::logs::warn("cmd_export_csv", format!("导出失败：{e}"));
            err::<String>(e)
        }
        Err(e) => {
            gzhmubox::logs::warn("cmd_export_csv", format!("导出失败：{e}"));
            err::<String>(e)
        }
    })
}

#[tauri::command]
async fn cmd_self_unbind(mac: String) -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::selfsvc::unbind(&mac)).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_self_change_password(
    old_password: String,
    new_password: String,
    confirm: String,
) -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        gzhmubox::selfsvc::change_password(&old_password, &new_password, &confirm)
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_self_set_question(
    password: String,
    questions: Vec<(String, String)>,
) -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        gzhmubox::selfsvc::set_question(&password, &questions)
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_self_bind_email(email: String) -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::selfsvc::bind_email(&email)).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_self_exchange(
    serid: String,
    captcha: String,
) -> Result<Resp<gzhmubox::selfsvc::SelfExchange>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        gzhmubox::selfsvc::exchange(&serid, &captcha)
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<gzhmubox::selfsvc::SelfExchange>(e),
        Err(e) => err::<gzhmubox::selfsvc::SelfExchange>(e),
    })
}

#[tauri::command]
async fn cmd_self_stop(flag: i32, date: Option<String>) -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        gzhmubox::selfsvc::stop(flag, date.as_deref())
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_self_reopen(flag: i32, date: Option<String>) -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        gzhmubox::selfsvc::reopen(flag, date.as_deref())
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_self_undo_stop() -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::selfsvc::undo_stop).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_self_undo_reopen() -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::selfsvc::undo_reopen).await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<String>(e),
        Err(e) => err::<String>(e),
    })
}

/// 业务办理记录（换购、报停、复通、改资料、储值）。
#[tauri::command]
async fn cmd_self_operator_log(
    start: String,
    end: String,
    offset: i64,
    limit: i64,
) -> Result<Resp<gzhmubox::selfsvc::SelfOpLog>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        gzhmubox::selfsvc::operator_logs(&start, &end, offset, limit)
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<gzhmubox::selfsvc::SelfOpLog>(e),
        Err(e) => err::<gzhmubox::selfsvc::SelfOpLog>(format!("任务异常：{e}")),
    })
}

/// 退出自助服务：清掉进程内会话并删掉落盘的 cookie。
#[tauri::command]
async fn cmd_self_logout() -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(|| {
        gzhmubox::selfsvc::logout();
        "已退出登录".to_string()
    })
    .await;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<String>(e),
    })
}


/// 窗口大小记忆：只记尺寸、不记位置（位置由 tauri.conf.json 的 center 决定）。
/// 不用 window-state 插件 —— 它连位置一起还原，换分辨率后窗口会被甩到屏幕外。
#[derive(serde::Serialize, serde::Deserialize)]
struct WinSize {
    w: u32,
    h: u32,
}

/// 启动时窗口会先按 tauri.conf.json 的尺寸创建并触发一次 Resized；
/// 如果这次 Resized 抢在恢复之前写盘，就会把上次的尺寸覆盖成默认值，
/// 下次启动读回来还是默认大小。恢复完成前一律不写。
static WINDOW_READY: AtomicBool = AtomicBool::new(false);

fn window_size_file() -> std::path::PathBuf {
    crate::paths::file("window.json")
}

/// 当前窗口大小（逻辑像素）。存逻辑值，换 DPI 后视觉大小一致；
/// 最小化时 inner_size 会是 0，这种值不写盘。
fn current_logical_size(w: &tauri::WebviewWindow) -> Option<(u32, u32)> {
    let sz = w.inner_size().ok()?;
    let sf = w.scale_factor().unwrap_or(1.0);
    let l = sz.to_logical::<f64>(sf);
    let (a, b) = (l.width.round(), l.height.round());
    if a < 400.0 || b < 300.0 {
        return None;
    }
    Some((a as u32, b as u32))
}

fn save_window_size(w: &tauri::WebviewWindow) {
    if !WINDOW_READY.load(Ordering::Relaxed) {
        return;
    }
    // 最大化/全屏时记下来的是整屏尺寸，下次就变成"一开屏就是整屏"，不记这种
    if w.is_maximized().unwrap_or(false) || w.is_fullscreen().unwrap_or(false) {
        return;
    }
    let Some((w0, h0)) = current_logical_size(w) else { return };
    if let Ok(s) = serde_json::to_string(&WinSize { w: w0, h: h0 }) {
        let _ = std::fs::write(window_size_file(), s);
    }
}

/// 拖动边框时 Resized 会连发上百次，800 毫秒一次的节流足够，也不会丢最后一次。
fn save_window_size_throttled(w: &tauri::WebviewWindow) {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let now = std::time::Instant::now();
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *last {
            if now.duration_since(t) < std::time::Duration::from_millis(800) {
                return;
            }
        }
        *last = Some(now);
    }
    save_window_size(w);
}

/// 读回上次的大小并按当前屏幕收一收（换了小屏/改过缩放就按屏幕比例缩）。
fn restore_window_size(w: &tauri::WebviewWindow) -> bool {
    let Ok(txt) = std::fs::read_to_string(window_size_file()) else { return false };
    let Ok(sz) = serde_json::from_str::<WinSize>(txt.trim()) else { return false };
    let (mut nw, mut nh) = (sz.w, sz.h);
    if let Ok(Some(m)) = w.primary_monitor() {
        let sf = w.scale_factor().unwrap_or(1.0);
        let ml = m.size().to_logical::<f64>(sf);
        // 留出标题栏与任务栏的余量，别贴满整屏
        let cap_w = (ml.width * 0.96) as u32;
        let cap_h = (ml.height * 0.92) as u32;
        nw = nw.min(cap_w.max(1100));
        nh = nh.min(cap_h.max(640));
    }
    if nw < 1100 || nh < 640 {
        return false;
    }
    let _ = w.set_size(tauri::LogicalSize::new(nw, nh));
    // 位置不记：每次按主屏居中摆，和多屏/换分辨率都不会跑到屏幕外
    #[cfg(desktop)]
    let _ = w.center();
    if std::env::var("GZHMUBOX_DIAG").is_ok() {
        eprintln!("[window] 恢复上次大小 {nw}x{nh}");
    }
    true
}

/// 建窗后再兜一次底：有的 X11/高 DPI 组合把逻辑尺寸翻倍，窗口会比屏幕还大，
/// 登录框整个落在可视区外面。这里直接拿物理尺寸和屏幕物理尺寸比。
/// 窗口被"记住的大小"撑到屏幕外时收回来（窗口状态插件会把上次的尺寸还原，
/// 换过显示器或分辨率后就会出现界面被裁掉——实测 2200×1280 在 1920×1080 上）。
fn clamp_if_oversized(w: &tauri::WebviewWindow) {
    let Ok(Some(m)) = w.primary_monitor() else { return };
    let ms = m.size();
    let Ok(cur) = w.inner_size() else { return };
    if cur.width > ms.width || cur.height > ms.height {
        let _ = w.set_size(tauri::PhysicalSize::new(
            (ms.width as f64 * 0.92) as u32,
            (ms.height as f64 * 0.86) as u32,
        ));
        // center() 是桌面端 API，Android/iOS 上没有
        #[cfg(desktop)]
        let _ = w.center();
        if std::env::var("GZHMUBOX_DIAG").is_ok() {
            eprintln!("[clamp] 复原窗口超屏 {}x{} -> 收回到屏幕内", cur.width, cur.height);
        }
    }
}

/// 启动后过一会儿把所有已存在的窗口检查一遍（窗口状态插件在 setup 之后才还原）。
/// 窗口坐标跑到屏幕外（负坐标或超出边界）就挪回可见区。
fn ensure_onscreen(w: &tauri::WebviewWindow) {
    let Ok(Some(m)) = w.primary_monitor() else { return };
    let (ms, mp) = (m.size(), m.position());
    let Ok(p) = w.outer_position() else { return };
    let Ok(sz) = w.outer_size() else { return };
    let (x, y) = (p.x as i64, p.y as i64);
    let (mw, mh) = (ms.width as i64, ms.height as i64);
    if x < 0 || y < 0 || x + sz.width as i64 > mw || y + sz.height as i64 > mh {
        let nx = (mp.x as i64 + (mw - sz.width as i64) / 2).max(mp.x as i64);
        let ny = (mp.y as i64 + (mh - sz.height as i64) / 2).max(mp.y as i64);
        let _ = w.set_position(tauri::PhysicalPosition::new(nx as i32, ny as i32));
    }
}

fn spawn_window_guard(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1800)).await;
            for (label, w) in app.webview_windows() {
            clamp_if_oversized(&w);
            ensure_onscreen(&w);
            if std::env::var("GZHMUBOX_DIAG").is_ok() {
                eprintln!("[guard] 检查窗口 {label}");
            }
        }
    });
}

/// 窗口尺寸按屏幕逻辑尺寸收一收：Tauri 的 inner_size 是逻辑像素，
/// 高 DPI 或小屏上 1180×820 会被放大成比屏幕还大，登录框直接跑到可视区外面，
/// 看着就是一片白。

/// 关掉 WebVPN 窗口（回到校园网内时用：这时 webvpn 只会返回 483 空白页）。
/// 把门户/WebVPN 窗口带回入口页（首页有时会被路由到 JSON 接口，看着就是一屏原文）。
/// 看 WebVPN 窗口现在停在哪、页面上有什么，顺便判断登没登录。
/// 在 WebVPN 窗口里发一个 GET，返回页面正文。
///
/// 为什么不在 Rust 里发：登录态（会话 cookie）只在 WebView 里，
/// 拷不出来；所以让页面自己 fetch，我们只取结果。
/// 挑一个「已经站在 webvpn 域上」的窗口发请求。
///
/// 校外登录门户时，门户窗口本身就停在 webvpn 加密地址上（校园网窗口可以不开），
/// 所以优先用 `webvpn` 窗口，没有就退回 `portal` 窗口。cookie 是按 app 共享的，
/// 两个窗口谁发起请求都一样。
/// 校外模式下一次性拉：流量、设备、上线记录。
/// 和 `webvpn_fetch` 一样在 WebVPN 窗口里发请求，但**不加密 URL**：
/// WebVPN 自己的接口（如 `/user/portal_groups`）本来就是明文路径。
/// WebVPN 的资源清单：`GET /user/portal_groups` 返回的树。
#[derive(serde::Serialize)]
pub struct VpnGroup {
    pub name: String,
    pub items: Vec<VpnItem>,
}

#[derive(serde::Serialize)]
pub struct VpnItem {
    pub name: String,
    pub kind: String,
    /// 已经在 webvpn 域下的路径，或待加密的校内地址
    pub url: String,
}

fn vpn_groups_file() -> std::path::PathBuf {
    // 原来是 /tmp，Android 上没有可写的 /tmp
    crate::paths::file("webvpn-groups.json")
}

/// 把 `/user/portal_groups` 的 JSON 摊平成「分组 → 条目」。
fn parse_groups(raw: &str) -> Vec<VpnGroup> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return vec![];
    };
    let Some(list) = v.get("data").and_then(|d| d.as_array()) else {
        return vec![];
    };
    let mut out = vec![];
    for g in list {
        let name = g
            .get("group")
            .and_then(|x| x.get("group_name"))
            .and_then(|x| x.as_str())
            .unwrap_or("其他")
            .to_string();
        let mut items = vec![];
        for it in g.get("resource").and_then(|r| r.as_array()).cloned().unwrap_or_default() {
            let item_name = it.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if item_name.is_empty() {
                continue;
            }
            let kind = it
                .get("resource_type")
                .and_then(|x| x.as_str())
                .unwrap_or("vpn")
                .to_string();
            // 不同版本字段名不一样，按可能性依次取
            let mut target = String::new();
            for key in ["url", "detail", "address", "host", "vpn_url", "resource_url"] {
                if let Some(t) = it.get(key).and_then(|x| x.as_str()) {
                    if !t.trim().is_empty() {
                        target = t.trim().to_string();
                        break;
                    }
                }
            }
            items.push(VpnItem { name: item_name, kind, url: target });
        }
        out.push(VpnGroup { name, items });
    }
    out
}

/// 服务区里的「WebVPN 资源」：优先现抓，抓不到就读上次落盘的清单。
/// 把 WebView 里已有的 gzhmu 域 cookie 抄到 `~/.config/gzhmubox/webvpn.json`（600）。
/// 抄下来之后，数据请求就可以走 reqwest，不必再依赖 WebVPN 自己的前端。
/// 门户登录的本地记录：统一放在 credentials.json（见 crate::cred），这里只做形状转换。
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub struct PortalCred {
    pub account: String,
    pub password: String,
    pub remember: bool,
}

fn read_portal_cred() -> PortalCred {
    match gzhmubox::cred::get("edu") {
        Some(c) => PortalCred { account: c.account, password: c.password, remember: true },
        None => PortalCred::default(),
    }
}

fn write_portal_cred(c: &PortalCred) -> Result<(), String> {
    if c.remember {
        gzhmubox::cred::remember("edu", &c.account, &c.password)
    } else {
        gzhmubox::cred::forget("edu")
    }
}

/// 这次登录走哪条路：在校内网就走直连，校外才走 WebVPN。
///
async fn edu_direct() -> bool {
    // 判定只留一处（`sso::campus_direct`）：网关可达、或统一身份认证能直接打开，
    // 都算校内。只看网关会被热点/宿舍有线口误判，校内走 WebVPN 必然 483。
    tauri::async_runtime::spawn_blocking(gzhmubox::sso::campus_direct)
        .await
        .unwrap_or(false)
}

/// 取一次登录挑战：登录页令牌 + RSA 公钥 + 验证码图。
///
/// 顺带把「这次走哪条路」告诉前端（`mode`）：校内直连只要一次登录，
/// 校外 WebVPN 还要第二段授权；两条路的验证码是不同的 CAS 会话取的。
#[tauri::command]
async fn cmd_sso_begin() -> Resp<serde_json::Value> {
    let direct = edu_direct().await;
    let service = if direct {
        gzhmubox::edu::SERVICE
    } else {
        gzhmubox::sso::WEBVPN
    };
    match gzhmubox::sso::begin_for(service).await {
        Ok(c) => ok(serde_json::json!({
            "captcha": c.captcha,
            "mode": if direct { "direct" } else { "webvpn" },
        })),
        Err(e) => err(e),
    }
}

/// 提交账号、密码、验证码。
///
/// 校内：CAS 直连教务（`service` = 教务地址），一次登录就把教务会话建起来，**完全不碰 WebVPN**
/// （学校内网访问 webvpn 直接 483，绕过去只会得到「登录了但页面没数据」）。
/// 校外：走 WebVPN 两段 —— 第一段 CAS 拿 TGC，第二段 WebVPN 自己的 OAuth 再要一次验证码。
#[tauri::command]
async fn cmd_sso_login(
    account: String,
    password: String,
    captcha: String,
    remember: bool,
) -> Resp<serde_json::Value> {
    if account.trim().is_empty() || password.is_empty() || captcha.trim().is_empty() {
        return err("账号、密码、验证码都要填");
    }
    let at = std::time::Instant::now();
    let direct = edu_direct().await;

    if direct {
        if let Err(e) = gzhmubox::sso::login_accept(
            gzhmubox::edu::SERVICE,
            &account,
            password.trim(),
            &captcha,
        )
        .await
        {
            gzhmubox::logs::warn("cmd_sso_login", format!("校内直连登录失败：{e}"));
            return err(e);
        }
        let cred = PortalCred { account: account.clone(), password: password.clone(), remember };
        if let Err(e) = write_portal_cred(&cred) {
            eprintln!("[sso] {e}");
        }
        if let Err(e) = gzhmubox::edu::connect().await {
            gzhmubox::logs::warn("cmd_sso_login", format!("教务会话没建起来：{e}"));
            return err(format!(
                "账号密码已通过，但教务会话没建起来；若校园网还没认证，先在「校园网」页登录再试：{e}"
            ));
        }
        let saved = gzhmubox::sso::save_session()
            .map(|n| format!("，会话已存（{n} 条）"))
            .unwrap_or_default();
        let resp = ok(serde_json::json!({
            "message": format!("教务已登录（校园网直连）{saved}"),
            "need_stage2": false,
            "mode": "direct",
            "session": saved,
        }));
        gzhmubox::logs::info("cmd_sso_login", format!("{}ms ok direct", at.elapsed().as_millis()));
        return resp;
    }

    if let Err(e) = gzhmubox::sso::login(&account, password.trim(), &captcha).await {
        gzhmubox::logs::warn("cmd_sso_login", format!("统一身份认证登录失败：{e}"));
        return err(e);
    }
    let cred = PortalCred { account: account.clone(), password: password.clone(), remember };
    if let Err(e) = write_portal_cred(&cred) {
        eprintln!("[sso] {e}");
    }
    let _ = gzhmubox::sso::webvpn_handshake().await;

    // 第一段登录成功不代表能进 WebVPN：它自己那套 OAuth 还要在代理路径上再登一次。
    // 判据不能只看 wengine cookie —— 旧票会一直在，必须实际打开 WebVPN 首页确认
    // 没被送回登录页（vpn_session_ok）；否则直接进第二段，而不是假报已登录。
    if gzhmubox::sso::vpn_session_ok().await {
        // WebVPN 通了就把教务会话也建起来（校外时 sso::go 会自动把教务地址换成代理地址）
        let _ = gzhmubox::edu::connect().await;
        let saved = gzhmubox::sso::save_session().map(|n| format!("，会话已存（{n} 条）")).unwrap_or_default();
        let groups = fetch_group_json().await;
        let (message, list) = match &groups {
            Some(t) => (
                format!("登录成功（{} 项资源）", count_items(t)),
                parse_groups(t),
            ),
            None => ("登录成功".to_string(), Vec::new()),
        };
        let resp = ok(serde_json::json!({
            "message": message,
            "need_stage2": false,
            "mode": "webvpn",
            "session": saved,
            "groups": list,
        }));
        gzhmubox::logs::info("cmd_sso_login", format!("{}ms ok webvpn", at.elapsed().as_millis()));
        return resp;
    }
    match gzhmubox::sso::begin_vpn().await {
        Ok(cap) => {
            gzhmubox::logs::info("cmd_sso_login", format!("{}ms 等 WebVPN 授权验证码", at.elapsed().as_millis()));
            ok(serde_json::json!({
                "message": "统一身份认证过了。WebVPN 还有一段授权，要再填一次验证码。",
                "need_stage2": true,
                "mode": "webvpn",
                "captcha": cap,
            }))
        }
        Err(e) => {
            gzhmubox::logs::warn("cmd_sso_login", format!("WebVPN 授权打不开：{e}"));
            ok(serde_json::json!({
                "message": format!("登录成功，但 WebVPN 授权打不开：{e}"),
                "need_stage2": false,
                "mode": "webvpn",
            }))
        }
    }
}

/// 第二段：WebVPN 代理 CAS 的登录（账号密码复用第一段，验证码重填）。
#[tauri::command]
async fn cmd_sso_login_vpn(account: String, password: String, captcha: String) -> Resp<serde_json::Value> {
    if captcha.trim().is_empty() {
        return err("验证码要填");
    }
    if let Err(e) = gzhmubox::sso::login_vpn(&account, password.trim(), &captcha).await {
        return err(e);
    }
    let _ = gzhmubox::edu::connect().await;
    let saved = gzhmubox::sso::save_session().map(|n| format!("会话已存（{n} 条）")).unwrap_or_default();
    match fetch_group_json().await {
        Some(t) => ok(serde_json::json!({
            "message": format!("WebVPN 授权完成（{} 项资源）", count_items(&t)),
            "session": saved,
            "groups": parse_groups(&t),
        })),
        None => err("授权走完了，但资源清单还是拿不到（会话可能又过期了）"),
    }
}

/// 再取一张第二段的验证码。
#[tauri::command]
async fn cmd_sso_begin_vpn() -> Resp<serde_json::Value> {
    match gzhmubox::sso::begin_vpn().await {
        Ok(cap) => ok(serde_json::json!({ "captcha": cap })),
        Err(e) => err(e),
    }
}

/// 拉资源清单；成功落盘并回原文。
async fn fetch_group_json() -> Option<String> {
    let t = gzhmubox::sso::get_vpn("/user/portal_groups").await.ok()?;
    if !t.trim_start().starts_with('{') {
        return None;
    }
    let _ = std::fs::write(vpn_groups_file(), &t);
    Some(t)
}

fn count_items(raw: &str) -> usize {
    parse_groups(raw).iter().map(|g| g.items.len()).sum()
}

#[tauri::command]
async fn cmd_sso_status() -> Resp<serde_json::Value> {
    let jar = gzhmubox::sso::cookies();
    let logged_in = gzhmubox::edu::session_valid().await;
    ok(serde_json::json!({
        "logged_in": logged_in,
        "count": jar.len(),
        "has_session_file": gzhmubox::sso::session_file().exists(),
    }))
}

#[tauri::command]
fn cmd_sso_saved() -> Resp<PortalCred> {
    ok(read_portal_cred())
}

#[tauri::command]
fn cmd_sso_logout() -> Resp<bool> {
    gzhmubox::sso::logout();
    gzhmubox::edu::reset_session_check();
    ok(true)
}


/// 在 WebVPN 窗口里打开一条资源（传原始 target，内部负责加密）。
/// 判断当前是否在校园网里、以及本机 IP。
#[tauri::command]
async fn cmd_net_diag() -> Result<Resp<gzhmubox::net::NetDiag>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::net::diag).await;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<gzhmubox::net::NetDiag>(e),
    })
}

#[tauri::command]
async fn cmd_net_status(account: Option<String>) -> Result<Resp<gzhmubox::net::NetStatus>, String> {
    let input = account.unwrap_or_default();
    let input = input.trim().to_string();
    let r = tauri::async_runtime::spawn_blocking(move || {
        // 界面当前填的学号优先：没勾「记住」时也能判断本机是否已认证。
        let saved = match gzhmubox::cred::get("net") {
            Some(c) => gzhmubox::net::NetSaved { account: c.account, password: c.password, remember: true },
            None => gzhmubox::net::NetSaved::default(),
        };
        let account = if input.is_empty() { saved.account } else { input };
        // 账号为空也要走 status()：它会算 WiFi/移动数据、网关可达性和提示，
        // 提前 return 会让界面显示假的“未连 WiFi”。
        gzhmubox::net::status(&account)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(ok(r))
}

/// 查询登录状态：当前窗口地址 + 是否已登录 + cookie 数量。
/// 关闭门户窗口。
/// 读磁盘上已保存的登录态（程序重启后还能知道上次有没有登录）。
/// 只抓指定的几条（前端选中哪几条就抓哪几条）。
#[tauri::command]
async fn cmd_fetch_bodies_for(
    app: tauri::AppHandle,
    state: State<'_, Arc<App>>,
    urls: Vec<String>,
) -> Result<Resp<BodyReport>, String> {
    let a = state.inner().clone();
    let handle = app.clone();
    let progress: Arc<dyn Fn(usize, usize) + Send + Sync> = Arc::new(move |d, t| {
        let _ = handle.emit("body-progress", (d, t));
    });
    let r = tauri::async_runtime::spawn_blocking(move || {
        a.fetch_bodies_for(&urls, Some(progress))
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<BodyReport>(e),
        Err(e) => err::<BodyReport>(e),
    })
}

#[tauri::command]
fn cmd_open_url(app: tauri::AppHandle, url: String) -> Resp<()> {
    use tauri_plugin_opener::OpenerExt;
    match app.opener().open_url(url.clone(), None::<&str>) {
        Ok(()) => ok(()),
        Err(e) => err::<()>(format!("打不开 {url}：{e}")),
    }
}

// ---------- 校外：WebVPN 资源（走自己的 CAS 会话，不开窗口） ----------

/// 把一个校内地址套进 WebVPN 再取回内容。
async fn vpn_get(url: &str) -> Result<String, String> {
    let enc = gzhmubox::webvpn::encrypt_url(url)?;
    gzhmubox::sso::get_vpn(&enc).await
}

fn vpn_login_hint() -> &'static str {
    "WebVPN 还没登录：先在「登录」里用统一身份认证登一次（验证码自己填）"
}

#[tauri::command]
async fn cmd_webvpn_groups() -> Resp<serde_json::Value> {
    if !gzhmubox::sso::vpn_ready() {
        return err(vpn_login_hint());
    }
    let live = gzhmubox::sso::get_vpn("/user/portal_groups").await;
    if let Ok(t) = &live {
        if t.trim_start().starts_with('{') {
            let _ = std::fs::write(vpn_groups_file(), t);
            return ok(serde_json::json!({ "groups": parse_groups(t), "from": "live" }));
        }
    }
    match std::fs::read_to_string(vpn_groups_file()) {
        Ok(t) => ok(serde_json::json!({ "groups": parse_groups(&t), "from": "cache" })),
        Err(_) => err("拿不到 WebVPN 资源清单：会话可能过期了，重新登录一次试试"),
    }
}

/// 把一条资源的最终地址还给前端（浏览器里要自己登过一次 WebVPN 才打得开）。
/// 教务系统入口：校内直连，校外换成 WebVPN 加密地址。
/// 只负责给地址，不带任何会话 —— 登录交给浏览器。
#[derive(serde::Serialize)]
struct EduEntry {
    url: String,
    on_campus: bool,
}

/// 门户：有没有可用 token（过期就没了，要重新用 CAS 票换）。
#[tauri::command]
fn cmd_portal_status() -> Resp<serde_json::Value> {
    ok(serde_json::json!({ "token": gzhmubox::portal::has_token() }))
}

/// 门户首页要用的东西：个人信息、未读汇总、业务直通车、常用链接。
#[tauri::command]
async fn cmd_portal_overview() -> Resp<gzhmubox::portal::Overview> {
    match gzhmubox::portal::overview().await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

/// 清掉门户 token（下次取数据会重新换一张）。
#[tauri::command]
fn cmd_portal_logout() -> Resp<serde_json::Value> {
    gzhmubox::portal::forget();
    ok(serde_json::json!({ "token": false }))
}

#[tauri::command]
fn cmd_edu_session() -> Resp<serde_json::Value> {
    // 只判 cookie 在不在：状态探测要走网络，失败时不该把已登录的用户挡在“先登录”外面。
    ok(serde_json::json!({ "session": gzhmubox::edu::session_ready() }))
}

#[tauri::command]
async fn cmd_edu_status() -> Resp<serde_json::Value> {
    // 这里要回答的不是「本地 cookie 还在不在」，而是「现在这次请求还能不能过」。
    // 校内直连时 cookie 真就等于能用；校外走 WebVPN 时 cookie 里那张票可能早废了，
    // 只有真发一次请求才知道，所以非校内且票还在时探一次，4 秒探不动就按不可用算，
    // 别把教务页拖住。
    let cookie = gzhmubox::edu::session_ready();
    let direct = gzhmubox::sso::campus_direct();
    let vpn_ticket = gzhmubox::sso::vpn_ready();
    // 有没有 cookie 不等于教务会话还活着：WebVPN 旧票、过期 TGC 都能留在 jar 里。
    // 直接探一次教务页（校内直连 / 校外 WebVPN 都走同一条路），4 秒探不动按失效算。
    let live = if cookie {
        match tokio::time::timeout(
            std::time::Duration::from_secs(4),
            gzhmubox::edu::session_ok(),
        )
        .await
        {
            Ok(v) => v,
            Err(_) => false,
        }
    } else {
        false
    };
    let verified = live;
    ok(serde_json::json!({
        "session": verified,
        "cookie": cookie,
        "verified": verified,
        "direct": direct,
        "vpn_ticket": vpn_ticket,
        "vpn_live": live,
    }))
}

/// 教务登录：与门户共用同一套 CAS，service 换成教务的。
#[tauri::command]
async fn cmd_edu_login(account: String, password: String, captcha: String) -> Resp<serde_json::Value> {
    if account.trim().is_empty() || password.is_empty() || captcha.trim().is_empty() {
        return err("账号、密码、验证码都要填");
    }
    let at = std::time::Instant::now();
    if let Err(e) = gzhmubox::edu::login(&account, password.trim(), captcha.trim()).await {
        gzhmubox::logs::warn("cmd_edu_login", format!("失败：{e}"));
        return err(e);
    }
    gzhmubox::logs::info("cmd_edu_login", format!("{}ms ok", at.elapsed().as_millis()));
    ok(serde_json::json!({ "message": "教务登录成功" }))
}

#[tauri::command]
async fn cmd_edu_logout() -> Resp<()> {
    gzhmubox::sso::logout();
    gzhmubox::edu::reset_session_check();
    ok(())
}

#[tauri::command]
async fn cmd_edu_grades() -> Resp<gzhmubox::edu::Cached<Vec<gzhmubox::edu::Grade>>> {
    let at = std::time::Instant::now();
    match gzhmubox::edu::grades().await {
        Ok(v) => {
            gzhmubox::logs::info("cmd_edu_grades", format!("{}ms ok", at.elapsed().as_millis()));
            ok(v)
        }
        Err(e) => {
            gzhmubox::logs::warn("cmd_edu_grades", format!("{}ms 失败：{e}", at.elapsed().as_millis()));
            err(e)
        }
    }
}

#[tauri::command]
async fn cmd_edu_exams(term: Option<String>) -> Resp<gzhmubox::edu::Cached<gzhmubox::edu::ExamSheet>> {
    match gzhmubox::edu::exams(term).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[tauri::command]
async fn cmd_edu_profile() -> Resp<gzhmubox::edu::Cached<Vec<gzhmubox::edu::Kv>>> {
    match gzhmubox::edu::profile().await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[tauri::command]
async fn cmd_edu_plan() -> Resp<gzhmubox::edu::Cached<gzhmubox::edu::Plan>> {
    match gzhmubox::edu::plan().await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

// ---------------------------------------------------------------- 首页（校园信息）

#[tauri::command]
async fn cmd_campus_lib(force: Option<bool>) -> Resp<gzhmubox::edu::Cached<Vec<gzhmubox::campus::LibCampus>>> {
    match gzhmubox::campus::lib_hours(force.unwrap_or(false)).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[tauri::command]
async fn cmd_campus_phones(force: Option<bool>) -> Resp<gzhmubox::edu::Cached<Vec<gzhmubox::campus::Phone>>> {
    match gzhmubox::campus::phones(force.unwrap_or(false)).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[tauri::command]
async fn cmd_campus_transit(force: Option<bool>) -> Resp<gzhmubox::edu::Cached<Vec<gzhmubox::campus::Transit>>> {
    match gzhmubox::campus::transit(force.unwrap_or(false)).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[tauri::command]
async fn cmd_campus_calendar(
    term: Option<String>,
    force: Option<bool>,
) -> Resp<gzhmubox::edu::Cached<gzhmubox::campus::Calendar>> {
    match gzhmubox::campus::calendar(term, force.unwrap_or(false)).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[tauri::command]
async fn cmd_campus_maps() -> Resp<Vec<(String, String, u32, u32)>> {
    ok(gzhmubox::campus::map_specs()
        .into_iter()
        .map(|(k, t, w, h)| (k.to_string(), t.to_string(), w, h))
        .collect())
}

#[tauri::command]
async fn cmd_campus_map(key: String) -> Resp<gzhmubox::edu::Cached<gzhmubox::campus::MapImage>> {
    match gzhmubox::campus::map(&key).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

/// 学校各类网站的入口，首页「校园」页签排成分组链接用。
///
/// 数据在 src/links.rs：它是「点开哪个网址」的清单，比消息区爬虫的 sources::SITES 宽，
/// 教务系统、统一身份认证、WebVPN、附属医院这些不进爬虫的站点也在这里。
#[derive(serde::Serialize)]
pub struct SiteLink {
    pub group: String,
    pub name: String,
    pub url: String,
}

#[tauri::command]
fn cmd_campus_sites() -> Resp<Vec<SiteLink>> {
    let mut out = Vec::new();
    for g in gzhmubox::links::GROUPS {
        for (name, url) in g.items {
            out.push(SiteLink {
                group: g.name.to_string(),
                name: name.to_string(),
                url: url.to_string(),
            });
        }
    }
    ok(out)
}

#[tauri::command]
async fn cmd_edu_progress(term: String) -> Resp<gzhmubox::edu::Progress> {
    // 不在这里拦「未登录」：edu::progress 失败时会回落到本地缓存，学校夜间维护期间
    // 正是靠这条路把课表留在界面上。真没缓存时它会自己把错误带回来。
    let r = match gzhmubox::edu::progress(&term).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    };
    r
}

#[tauri::command]
async fn cmd_edu_personal() -> Result<Resp<gzhmubox::edu::Personal>, String> {
    if !gzhmubox::edu::session_ready() {
        return Ok(err("还没登录教务"));
    }
    let r = tauri::async_runtime::spawn_blocking(|| {
        tauri::async_runtime::block_on(gzhmubox::edu::personal())
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err(e),
    })
}

/// 选课列表。force 只给自检与界面上的 ↻ 用：进页签默认吃本地快照，省一次真请求。
#[tauri::command]
async fn cmd_xk_list(
    batch: String,
    query: Option<gzhmubox::xk::SheetQuery>,
    force: Option<bool>,
) -> Resp<gzhmubox::xk::SelectSheet> {
    if !gzhmubox::edu::session_ready() {
        return err("还没登录教务");
    }
    let q = query.unwrap_or_default();
    match gzhmubox::xk::list(&batch, q, force.unwrap_or(false)).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

/// 选 / 退一门（或多门）课。一次点击只发一次请求，不并发、不重试。
#[tauri::command]
async fn cmd_xk_submit(
    app: tauri::AppHandle,
    batch: String,
    ids: Vec<String>,
    pick: bool,
) -> Resp<String> {
    if !gzhmubox::edu::session_ready() {
        return err("还没登录教务");
    }
    match gzhmubox::xk::submit(&batch, &ids, pick).await {
        Ok(v) => {
            // 选完课表会变：把课表与学分进度缓存打掉，免得还显示旧的。
            let _ = &app;
            gzhmubox::edu::drop_schedule_cache();
            ok(v)
        }
        Err(e) => err(e),
    }
}

/// 退课。学校的退选在选课结果页上，不等选课轮次，所以单独一条命令。
#[tauri::command]
async fn cmd_xk_drop(app: tauri::AppHandle, ids: Vec<String>) -> Resp<String> {
    if !gzhmubox::edu::session_ready() {
        return err("还没登录教务");
    }
    match gzhmubox::xk::drop(&ids).await {
        Ok(v) => {
            let _ = &app;
            gzhmubox::edu::drop_schedule_cache();
            ok(v)
        }
        Err(e) => err(e),
    }
}

/// 这一轮已选上的课（读「选课结果」表的旧接口：/xkgl/xsxkjgcx）。
#[tauri::command]
async fn cmd_xk_picked() -> Resp<Vec<Vec<String>>> {
    if !gzhmubox::edu::session_ready() {
        return err("还没登录教务");
    }
    match gzhmubox::edu::picked().await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

/// 导入课程表：原生选文件框 → 读 .xlsx。data 为 None 表示用户取消了。
#[tauri::command]
async fn cmd_xk_import(app: tauri::AppHandle) -> Resp<Option<gzhmubox::xkplan::ImportPreview>> {
    let r = tauri::async_runtime::spawn_blocking(move || -> Result<Option<gzhmubox::xkplan::ImportPreview>, String> {
        use tauri_plugin_dialog::DialogExt as _;
        let picked = app
            .dialog()
            .file()
            .add_filter("Excel 表格", &["xlsx", "xls"])
            .blocking_pick_file();
        let Some(fp) = picked else { return Ok(None) };
        let path = fp.into_path().map_err(|e| format!("路径无效：{e}"))?;
        let bytes = std::fs::read(&path).map_err(|e| format!("读文件失败：{e}"))?;
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        gzhmubox::xkplan::import_preview(&bytes, &name).map(Some)
    })
    .await;
    match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err(e),
        Err(e) => err(e),
    }
}

/// 读抢课计划（含上次运行状态与日志）。
#[tauri::command]
async fn cmd_xk_plan() -> Resp<gzhmubox::xkplan::Plan> {
    ok(gzhmubox::xkplan::load())
}

/// 存抢课计划：勾选的课、时段时间、两个开关都在这里落盘。
#[tauri::command]
async fn cmd_xk_plan_save(mut plan: gzhmubox::xkplan::Plan) -> Resp<gzhmubox::xkplan::Plan> {
    plan.imported_at = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    let plan = gzhmubox::xkplan::resume_edit(plan);
    match gzhmubox::xkplan::save(&plan).map(|_| gzhmubox::xkplan::load()) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

/// 从教务处通知正文里取时段，导入时省得手抄。
#[tauri::command]
async fn cmd_xk_notice(text: String) -> Resp<gzhmubox::xkplan::NoticeTimes> {
    ok(gzhmubox::xkplan::notice_times(&text))
}

/// 立即查一轮：只读列表、认目标课，不提交。
#[tauri::command]
async fn cmd_xk_plan_peek() -> Resp<Vec<gzhmubox::xkplan::Attempt>> {
    if let Err(e) = gzhmubox::xkplan::reachable() {
        return err(e);
    }
    match gzhmubox::xkplan::peek().await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

/// 开始抢课：置 running 后交给后台任务，界面靠轮询 cmd_xk_plan 看日志。
#[tauri::command]
async fn cmd_xk_plan_start() -> Resp<String> {
    if gzhmubox::xkplan::is_running() {
        return err("已经有一轮在跑");
    }
    if let Err(e) = gzhmubox::xkplan::reachable() {
        return err(e);
    }
    let mut p = gzhmubox::xkplan::load();
    if p.targets.is_empty() {
        return err("还没有勾选目标课程");
    }
    if p.windows.is_empty() {
        return err("还没有填选课开放时间：先把学校通知里的时间导进来");
    }
    p.running = true;
    p.done = false;
    p.last_msg = "已开始".into();
    p.last_at = chrono::Local::now().format("%m-%d %H:%M:%S").to_string();
    if let Err(e) = gzhmubox::xkplan::save(&p) {
        return err(e);
    }
    tauri::async_runtime::spawn(async move {
        gzhmubox::xkplan::run(move |msg| {
            let mut q = gzhmubox::xkplan::load();
            q.last_msg = msg;
            q.last_at = chrono::Local::now().format("%m-%d %H:%M:%S").to_string();
            let _ = gzhmubox::xkplan::save(&q);
        })
        .await;
    });
    ok("已开始".to_string())
}

/// 停止：只置标志，循环自己收尾。
#[tauri::command]
async fn cmd_xk_plan_stop() -> Resp<String> {
    gzhmubox::xkplan::stop();
    let mut p = gzhmubox::xkplan::load();
    p.running = false;
    p.last_msg = "已停止".into();
    p.last_at = chrono::Local::now().format("%m-%d %H:%M:%S").to_string();
    let _ = gzhmubox::xkplan::save(&p);
    ok("已停止".to_string())
}

#[tauri::command]
async fn cmd_edu_slots(tzdid: String) -> Resp<Vec<gzhmubox::edu::Slot>> {
    if !gzhmubox::edu::session_ready() {
        return err("还没登录教务");
    }
    match gzhmubox::edu::slots(&tzdid).await {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

/// 整学期课表（教学进度 + 学期理论课表合并）：周网格与课程清单共用这一次请求。
#[tauri::command]
async fn cmd_edu_timetable(term: String) -> Resp<gzhmubox::edu::Schedule> {
    // 登录态判断交给 edu::schedule，它读不到时会回缓存。
    //
    // 必须在 async 上下文里直接 await，不能塞进 spawn_blocking + block_on：
    // 那条路上的 tokio 定时器不会被驱动，timetable() 里的 sleep(200ms) 会永久挂住，
    // 界面就停在「正在读取整学期课表…」（2026-12-03 实测踩过）。
    let term = term.trim().to_string();
    if term.is_empty() {
        return err("先选一个学期");
    }
    let at = std::time::Instant::now();
    let r = match gzhmubox::edu::schedule(&term).await {
        Ok(v) => {
            gzhmubox::logs::info("cmd_edu_timetable", format!("{}ms ok", at.elapsed().as_millis()));
            ok(v)
        }
        Err(e) => {
            gzhmubox::logs::warn("cmd_edu_timetable", format!("{}ms 失败：{e}", at.elapsed().as_millis()));
            err(e)
        }
    };
    r
}

/// 导出整学期课表为 `.ics`。`save_path` 只给自检/脚本用；界面上不传，走保存对话框。
#[tauri::command]
async fn cmd_edu_ics(
    app: tauri::AppHandle,
    term: String,
    save_path: Option<String>,
) -> Result<Resp<String>, String> {
    if !gzhmubox::edu::session_ready() {
        return Ok(err("还没登录教务"));
    }
    let term = term.trim().to_string();
    if term.is_empty() {
        return Ok(err("先选一个学期"));
    }
    // 同 cmd_edu_timetable：schedule 必须在这里 await，block_on 里定时器不跑会挂住。
    let sc = match gzhmubox::edu::schedule(&term).await {
        Ok(v) => v,
        Err(e) => return Ok(err(e)),
    };
    let r = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        if sc.slots.is_empty() && !sc.failed.is_empty() {
            return Err(format!(
                "{} 门课的上课安排都没读到（{}），先确认教务会话还在",
                sc.failed.len(),
                sc.failed.join("、")
            ));
        }
        let lessons: Vec<gzhmubox::ics::Lesson> = sc
            .slots
            .iter()
            .map(|s| gzhmubox::ics::Lesson {
                course: s.course.clone(),
                code: s.code.clone(),
                date: s.date.clone(),
                period_from: s.period_from,
                period_to: s.period_to,
                week: s.week.clone(),
                place: s.place.clone(),
                teacher: s.teacher.clone(),
                content: s.content.clone(),
            })
            .collect();
        let cal = gzhmubox::ics::build(&term, &lessons);
        let dest = match save_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => std::path::PathBuf::from(p),
            None => {
                use tauri_plugin_dialog::DialogExt as _;
                let picked = app
                    .dialog()
                    .file()
                    .add_filter("日历文件", &["ics"])
                    .set_file_name(format!("课表-{term}.ics"))
                    .blocking_save_file();
                let Some(fp) = picked else {
                    return Ok("已取消导出".to_string());
                };
                fp.into_path().map_err(|e| format!("保存路径无效：{e}"))?
            }
        };
        std::fs::write(&dest, cal.text.as_bytes()).map_err(|e| format!("写文件失败：{e}"))?;
        let mut msg = format!("已导出 {} 个日程到 {}", cal.events, dest.display());
        if cal.allday > 0 {
            msg.push_str(&format!("，另 {} 个全天（学校只给日期、没排节次）", cal.allday));
        }
        if cal.skipped > 0 {
            msg.push_str(&format!("，跳过 {} 条连日期都没有的", cal.skipped));
        }
        if let Some(e) = &sc.theory_error {
            msg.push_str(&format!("；理论课表没读成：{e}"));
        }
        if !sc.failed.is_empty() {
            msg.push_str(&format!(
                "；{} 门课没读到：{}",
                sc.failed.len(),
                sc.failed.join("、")
            ));
        }
        Ok(msg)
    })
    .await;
    Ok(match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err(e),
        Err(e) => err(e.to_string()),
    })
}

#[tauri::command]
fn cmd_edu_url() -> Resp<EduEntry> {
    const DIRECT: &str = "https://jwgl.gzhmu.edu.cn/jsxsd";
    let on_campus = gzhmubox::net::gateway_reachable();
    if on_campus {
        return ok(EduEntry { url: DIRECT.to_string(), on_campus: true });
    }
    match gzhmubox::webvpn::encrypt_url(DIRECT) {
        Ok(url) => ok(EduEntry { url, on_campus: false }),
        Err(e) => err(e),
    }
}

#[tauri::command]
fn cmd_webvpn_url(target: String) -> Resp<String> {
    let url = gzhmubox::webvpn::resource_url(&target);
    if url.is_empty() {
        return err("这条资源没有给地址");
    }
    ok(url)
}

/// 不在校园网时，用 WebVPN 会话取流量 / 设备 / 上线记录。
#[tauri::command]
async fn cmd_net_vpn_refresh(account: String) -> Resp<gzhmubox::net::VpnBundle> {
    use gzhmubox::net;
    if account.trim().is_empty() {
        return err("先填学号");
    }
    if gzhmubox::net::gateway_reachable() {
        return err("现在在校园网内，直接用校内接口就行，不需要 WebVPN");
    }
    if !gzhmubox::sso::vpn_ready() {
        return err(vpn_login_hint());
    }
    let cfg_raw = match vpn_get(&net::config_url()).await {
        Ok(t) => t,
        Err(e) => return err(format!("WebVPN 请求失败：{e}")),
    };
    let cfg = match net::parse_config(&cfg_raw) {
        Ok(c) => c,
        Err(e) => return err(format!("读页面配置失败：{e}")),
    };
    let info = match vpn_get(&net::user_info_url(&cfg, &account)).await {
        Ok(t) => net::parse_user_info(&t).unwrap_or_default(),
        Err(_) => Default::default(),
    };
    let mut devices = match vpn_get(&net::devices_url(&account)).await {
        Ok(t) => net::parse_devices(&t),
        Err(_) => Vec::new(),
    };
    devices.sort_by(|a, b| b.is_owner.cmp(&a.is_owner));
    let records = match vpn_get(&net::records_url(&cfg, &account)).await {
        Ok(t) => net::parse_records(&t).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    eprintln!(
        "[vpn] info={} 设备={} 记录={}",
        if info.account.is_empty() { "空" } else { info.account.as_str() },
        devices.len(),
        records.len()
    );
    ok(gzhmubox::net::VpnBundle { info, devices, records })
}

#[tauri::command]
async fn cmd_power_buildings(area: String) -> Result<Resp<Vec<gzhmubox::power::Building>>, String> {
    let name = if area == "2" { "越秀校区" } else { "番禺校区" };
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::power::buildings(&area, name))
        .await
        .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<Vec<gzhmubox::power::Building>>(e),
    })
}

#[tauri::command]
async fn cmd_power_card() -> Result<Resp<gzhmubox::power::CardInfo>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::power::card_info)
        .await
        .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<gzhmubox::power::CardInfo>(e),
    })
}

#[tauri::command]
async fn cmd_power_status() -> Result<Resp<gzhmubox::power::Status>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::power::status)
        .await
        .map_err(|e| e.to_string())?;
    Ok(ok(r))
}

#[tauri::command]
async fn cmd_power_refresh() -> Result<Resp<gzhmubox::power::Snapshot>, String> {
    let r = tauri::async_runtime::spawn_blocking(|| {
        let cfg = gzhmubox::power::load_config();
        // 楼栋被存成空串时查询一律回 60037「无法获取房间信息」，看起来像会话失效，
        // 其实只是没选楼栋。这里直接说清楚，别让界面去怀疑微信会话。
        if cfg.buildingid.trim().is_empty() || cfg.building.trim().is_empty() {
            return Err("还没选楼栋：先在下方「楼栋」里选一栋再保存，然后刷新。".to_string());
        }
        if cfg.room.trim().is_empty() {
            return Err("还没填房间号：先在下方「房间」里填好再保存，然后刷新。".to_string());
        }
        gzhmubox::power::refresh(&cfg)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<gzhmubox::power::Snapshot>(e),
    })
}

#[tauri::command]
async fn cmd_power_save(cfg: gzhmubox::power::Config) -> Result<Resp<gzhmubox::power::Config>, String> {
    // 空楼栋会让查询永远 60037，并且覆盖掉原来能用的配置（2026-12-03 踩过），这里直接拦。
    if cfg.building.trim().is_empty() || cfg.buildingid.trim().is_empty() {
        return Ok(err("楼栋没选：先在「楼栋」里选一栋".to_string()));
    }
    if cfg.room.trim().is_empty() {
        return Ok(err("房间号不能空".to_string()));
    }
    let cfg2 = cfg.clone();
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::power::save_config(&cfg2))
        .await
        .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(()) => ok(cfg),
        Err(e) => err::<gzhmubox::power::Config>(e),
    })
}

#[tauri::command]
async fn cmd_power_net(sno: Option<String>) -> Result<Resp<gzhmubox::power::NetInfo>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || {
        let cfg = gzhmubox::power::load_config();
        let mut acc = sno.unwrap_or_default().trim().to_string();
        if acc.is_empty() {
            acc = cfg.sno.trim().to_string();
        }
        if acc.is_empty() {
            return Err("先在下面填学号再查网费".to_string());
        }
        gzhmubox::power::net_info(&acc)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<gzhmubox::power::NetInfo>(e),
    })
}

#[tauri::command]
async fn cmd_power_bills(start: String, end: String) -> Result<Resp<Vec<gzhmubox::power::Bill>>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::power::bills(&start, &end, 1, 10))
        .await
        .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<Vec<gzhmubox::power::Bill>>(e),
    })
}

#[tauri::command]
async fn cmd_power_identity() -> Result<Resp<gzhmubox::power::Identity>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::power::identity)
        .await
        .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<gzhmubox::power::Identity>(e),
    })
}

#[tauri::command]
async fn cmd_power_apps() -> Result<Resp<Vec<gzhmubox::power::AppEntry>>, String> {
    Ok(ok(gzhmubox::power::apps()))
}

#[tauri::command]
async fn cmd_power_action(
    kind: String,
    pwd: String,
    newpwd: Option<String>,
) -> Result<Resp<String>, String> {
    let r = tauri::async_runtime::spawn_blocking(move || match kind.as_str() {
        "check" => gzhmubox::power::check_pwd(&pwd),
        "lost" => gzhmubox::power::lost_card(&pwd),
        "unlost" => gzhmubox::power::unlost_card(&pwd),
        "pwd" => {
            let np = newpwd.unwrap_or_default();
            if np.is_empty() {
                return Err("新密码不能为空".to_string());
            }
            gzhmubox::power::change_pwd(&pwd, &np)
        }
        other => Err(format!("不认识的操作：{other}")),
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<String>(e),
    })
}

#[tauri::command]
async fn cmd_power_month() -> Result<Resp<gzhmubox::power::MonthStat>, String> {
    let r = tauri::async_runtime::spawn_blocking(|| {
        let month = chrono::Local::now().format("%Y%m").to_string();
        gzhmubox::power::month_stat(&month)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<gzhmubox::power::MonthStat>(e),
    })
}

#[tauri::command]
async fn cmd_power_session() -> Result<Resp<gzhmubox::power::SessionStatus>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::power::session_status)
        .await
        .map_err(|e| e.to_string())?;
    Ok(ok(r))
}

#[tauri::command]
async fn cmd_power_connect() -> Result<Resp<gzhmubox::power::SessionStatus>, String> {
    let r = tauri::async_runtime::spawn_blocking(gzhmubox::power::connect)
        .await
        .map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(v) => ok(v),
        Err(e) => err::<gzhmubox::power::SessionStatus>(e),
    })
}

// ---------- 日志 / 环境 / 缓存 / 更新 / 通道 ----------

#[derive(serde::Serialize)]
struct AppInfo {
    version: &'static str,
    tauri: &'static str,
    platform: &'static str,
    arch: &'static str,
    android: bool,
    channel: String,
    channel_resolved: String,
    data_dir: String,
    log_dir: String,
    db_bytes: u64,
    cache_files: usize,
    cache_bytes: u64,
    build_time: String,
}

#[derive(serde::Serialize)]
struct LogTail {
    lines: Vec<String>,
    total: usize,
    file: String,
}

#[derive(serde::Serialize)]
struct LogExport {
    path: String,
    bytes: u64,
    lines: usize,
}

#[derive(serde::Serialize)]
struct CacheItem {
    name: String,
    bytes: u64,
}

#[derive(serde::Serialize)]
struct CacheStats {
    total_bytes: u64,
    cache_bytes: u64,
    db_bytes: u64,
    files: usize,
    items: Vec<CacheItem>,
}

fn cache_entries() -> Vec<CacheItem> {
    let dir = gzhmubox::paths::data_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<CacheItem> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if !(name.starts_with("cache-") && name.ends_with(".json")) {
                return None;
            }
            let bytes = e.metadata().ok()?.len();
            Some(CacheItem { name, bytes })
        })
        .collect();
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    out
}

fn cache_stats() -> CacheStats {
    let dir = gzhmubox::paths::data_dir();
    let all = cache_entries();
    let cache_bytes = all.iter().map(|i| i.bytes).sum();
    let db_bytes = std::fs::metadata(dir.join("items.db")).map(|m| m.len()).unwrap_or(0);
    CacheStats {
        total_bytes: cache_bytes + db_bytes,
        cache_bytes,
        db_bytes,
        files: all.len(),
        items: all.into_iter().take(50).collect(),
    }
}

/// 二进制自身的修改时间：打包后的版本号不一定跟着变，用它区分装的是哪一版。
fn build_time() -> String {
    let Ok(exe) = std::env::current_exe() else { return String::new() };
    let Ok(meta) = std::fs::metadata(exe) else { return String::new() };
    let Ok(at) = meta.modified() else { return String::new() };
    let local: chrono::DateTime<chrono::Local> = at.into();
    local.format("%Y-%m-%d %H:%M").to_string()
}

#[tauri::command]
fn cmd_app_info() -> Resp<AppInfo> {
    let dir = gzhmubox::paths::data_dir();
    let channel = gzhmubox::channel::mode();
    let direct = gzhmubox::channel::use_direct(&channel, gzhmubox::sso::campus_direct());
    let stats = cache_stats();
    ok(AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        tauri: tauri::VERSION,
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        android: cfg!(target_os = "android"),
        channel,
        channel_resolved: if direct { "direct" } else { "vpn" }.to_string(),
        data_dir: dir.display().to_string(),
        log_dir: dir.join("logs").display().to_string(),
        db_bytes: stats.db_bytes,
        cache_files: stats.files,
        cache_bytes: stats.cache_bytes,
        build_time: build_time(),
    })
}

#[tauri::command]
fn cmd_log_tail(limit: Option<u32>) -> Resp<LogTail> {
    let limit = limit.unwrap_or(200).clamp(1, 500) as usize;
    let (lines, total) = gzhmubox::logs::tail(limit);
    let file = gzhmubox::logs::today_file().map(|p| p.display().to_string()).unwrap_or_default();
    ok(LogTail { lines, total, file })
}

#[tauri::command]
fn cmd_log_export() -> Resp<LogExport> {
    match gzhmubox::logs::export() {
        Ok((path, bytes, lines)) => ok(LogExport { path: path.display().to_string(), bytes, lines }),
        Err(e) => err(e),
    }
}

#[tauri::command]
fn cmd_log_clear() -> Resp<()> {
    gzhmubox::logs::clear();
    ok(())
}

#[tauri::command]
fn cmd_cache_stats() -> Resp<CacheStats> {
    ok(cache_stats())
}

#[tauri::command]
fn cmd_cache_clear() -> Resp<CacheStats> {
    let dir = gzhmubox::paths::data_dir();
    for item in cache_entries() {
        if let Err(e) = std::fs::remove_file(dir.join(&item.name)) {
            return err(format!("清理 {} 失败：{e}", item.name));
        }
    }
    ok(cache_stats())
}

#[tauri::command]
async fn cmd_check_update() -> Resp<gzhmubox::update::UpdateInfo> {
    let version = env!("CARGO_PKG_VERSION");
    let r = tauri::async_runtime::spawn_blocking(move || gzhmubox::update::fetch(version)).await;
    match r {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => err::<gzhmubox::update::UpdateInfo>(e),
        Err(e) => err::<gzhmubox::update::UpdateInfo>(format!("检查更新失败：{e}")),
    }
}

#[tauri::command]
fn cmd_channel_mode_get() -> Resp<String> {
    ok(gzhmubox::channel::mode())
}

#[tauri::command]
fn cmd_channel_mode_set(mode: String) -> Resp<String> {
    match gzhmubox::channel::set(&mode) {
        Ok(m) => ok(m),
        Err(e) => err(e),
    }
}

pub fn run() {
    // WebKitGTK 会读 libproxy/环境变量里的代理，登门户和开 WebVPN 都会因此
    // 报「Peer failed to perform TLS handshake」。学校的站一律直连，这里把
    // 本进程的代理环境变量清掉（只影响本程序，不动系统代理）。
    for k in [
        "http_proxy", "https_proxy", "all_proxy", "ftp_proxy",
        "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "FTP_PROXY",
    ] {
        // SAFETY: 启动最早期、还没起任何线程，这里改环境变量不会与他人竞争。
        unsafe { std::env::remove_var(k) };
    }
    // 上次登录留下的会话（只有 TGC/WebVPN 票，不含密码）能直接用就不用重新登
    gzhmubox::sso::load_session();

    let builder = tauri::Builder::default();
    // 桌面端只允许一个实例：再次启动时把已有窗口叫到前台，然后本进程退出。
    // 手机端是多实例语义，不挂这个插件（依赖也按目标平台裁剪）。
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }));
    builder
        // 不启用 window-state 插件：它会把上次的尺寸/位置原样还原，
        // 换分辨率后窗口就跑到屏幕外或大于屏幕，WebKit 只画原区域，
        // 表现为「界面被裁」和「大片黑」。尺寸自己记（只记大小、不记位置）：
        // 见 save_window_size / restore_window_size。
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            // 事件给的是 Window，取回 WebviewWindow 再用同一套取值口径（inner_size 等）
            let Some(w) = window.app_handle().get_webview_window("main") else { return };
            match event {
                tauri::WindowEvent::Resized(_) => save_window_size_throttled(&w),
                tauri::WindowEvent::CloseRequested { .. } => save_window_size(&w),
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            cmd_refresh,
            cmd_query,
            cmd_today,
            cmd_watched,
            cmd_search,
            cmd_body,
            cmd_fetch_bodies,
            cmd_stats,
            cmd_keywords,
            cmd_kw_groups,
            cmd_set_kw_groups,
            cmd_kw_text,
            cmd_set_kw_text,
            cmd_set_keywords,
            cmd_sites,
            cmd_attachments,
            cmd_download_attachment,
            cmd_download_dir,
            cmd_open_path,
            cmd_open_url,
            cmd_app_info,
            cmd_log_tail,
            cmd_log_export,
            cmd_log_clear,
            cmd_cache_stats,
            cmd_cache_clear,
            cmd_check_update,
            cmd_channel_mode_get,
            cmd_channel_mode_set,
            cmd_net_load,
            cmd_net_save,
            cmd_cred_list,
            cmd_cred_clear,
            cmd_cred_clear_all,
            cmd_net_login,
            cmd_net_logout,
            cmd_net_auto_get,
            cmd_net_auto_set,
            cmd_net_devices,
            cmd_net_status,
            cmd_net_diag,
            cmd_net_usage,
            cmd_net_history,
            cmd_net_records,
            cmd_net_vpn_refresh,
            cmd_webvpn_groups,
            cmd_sso_begin,
            cmd_sso_login,
            cmd_sso_login_vpn,
            cmd_sso_begin_vpn,
            cmd_sso_status,
            cmd_sso_saved,
            cmd_sso_logout,
            cmd_webvpn_url,
            cmd_portal_status,
            cmd_portal_overview,
            cmd_portal_logout,
            cmd_edu_session,
            cmd_edu_status,
            cmd_edu_login,
            cmd_edu_logout,
            cmd_edu_grades,
            cmd_edu_exams,
            cmd_edu_profile,
            cmd_edu_plan,
            cmd_campus_lib,
            cmd_campus_phones,
            cmd_campus_transit,
            cmd_campus_calendar,
            cmd_campus_maps,
            cmd_campus_map,
            cmd_campus_sites,
            cmd_edu_progress,
            cmd_edu_personal,
            cmd_xk_list,
            cmd_xk_submit,
            cmd_xk_drop,
            cmd_xk_picked,
            cmd_xk_import,
            cmd_xk_plan,
            cmd_xk_plan_save,
            cmd_xk_notice,
            cmd_xk_plan_peek,
            cmd_xk_plan_start,
            cmd_xk_plan_stop,
            cmd_edu_slots,
            cmd_edu_timetable,
            cmd_edu_ics,
            cmd_edu_url,
            cmd_fetch_bodies_for,
            cmd_self_login,
            cmd_self_captcha,
            cmd_self_status,
            cmd_self_online_log,
            cmd_self_bills,
            cmd_self_payments,
            cmd_self_operator_log,
            cmd_self_devices,
            cmd_self_bills_all,
            cmd_self_plans,
            cmd_export_csv,
            cmd_self_unbind,
            cmd_self_change_password,
            cmd_self_set_question,
            cmd_self_bind_email,
            cmd_self_exchange,
            cmd_self_stop,
            cmd_self_reopen,
            cmd_self_undo_stop,
            cmd_self_undo_reopen,
            cmd_self_logout,
            cmd_power_status,
            cmd_power_refresh,
            cmd_power_save,
            cmd_power_buildings,
            cmd_power_card,
            cmd_power_net,
            cmd_power_bills,
            cmd_power_identity,
            cmd_power_apps,
            cmd_power_action,
            cmd_power_month,
            cmd_power_session,
            cmd_power_connect,
        ])
        .setup(|app| {
            // 数据目录要在拿到 AppHandle 之后算：Android 上没有 HOME，
            // 只能问系统要应用私有目录（/data/user/0/<包名>/files）。
            let dir = data_dir(app.handle());
            crate::paths::set(dir.clone());
            crate::logs::init(dir.clone());
            crate::logs::install_panic_hook();
            crate::net_auto::start(app.handle().clone());
            let state = match App::new(dir.clone()) {
                Ok(v) => Arc::new(v),
                Err(e) => {
                    eprintln!("初始化数据目录失败（{}）: {e}", dir.display());
                    return Err(e.into());
                }
            };
            app.manage(state);

            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_title("广医box");
                // 上次关闭时的大小（位置仍走 conf 的 center，不还原坐标）
                restore_window_size(&w);
                WINDOW_READY.store(true, Ordering::Relaxed);
                // 主窗口同样可能被 DPI 放大到超出屏幕，超了就按物理尺寸收一收
                if let Ok(Some(m)) = w.primary_monitor() {
                    let ms = m.size();
                    if let Ok(cur) = w.inner_size() {
                        if cur.width > ms.width || cur.height > ms.height {
                            let _ = w.set_size(tauri::PhysicalSize::new(
                                (ms.width as f64 * 0.92) as u32,
                                (ms.height as f64 * 0.86) as u32,
                            ));
                            #[cfg(desktop)]
                            let _ = w.center();
                        }
                    }
                }
            }
            spawn_window_guard(app.handle().clone());
            // 抢课计划勾了「重启后接着跑」就自己接上：不然关一次窗口，明早的自动提交就没了。
            {
                let p = gzhmubox::xkplan::load();
                if p.auto_start && !p.done && !p.running && !gzhmubox::xkplan::is_running() {
                    let mut q = p.clone();
                    q.running = true;
                    if gzhmubox::xkplan::save(&q).is_ok() {
                        tauri::async_runtime::spawn(async move {
                            gzhmubox::xkplan::run(move |msg| {
                                let mut r = gzhmubox::xkplan::load();
                                r.last_msg = msg;
                                r.last_at = chrono::Local::now().format("%m-%d %H:%M:%S").to_string();
                                let _ = gzhmubox::xkplan::save(&r);
                            })
                            .await;
                        });
                    }
                }
            }
            // 开发自检：GZHMUBOX_SELFCHECK 里放一段 JS，窗口加载完执行后打印结果并退出。
            if let Ok(js) = std::env::var("GZHMUBOX_SELFCHECK") {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    // 支持用 ### 分成多段：先做动作，等页面回过神，再读结果
                    let steps: Vec<String> = js.split("\n###\n").map(|x| x.to_string()).collect();
                    std::thread::sleep(std::time::Duration::from_millis(2500));
                    for (i, code) in steps.iter().enumerate() {
                        if i > 0 {
                            std::thread::sleep(std::time::Duration::from_millis(1200));
                        }
                        match eval_in_window(&handle, "main", code).await {
                            Ok(r) => println!("[selfcheck{i}] {r}"),
                            Err(e) => println!("[selfcheck-error{i}] {e}"),
                        }
                    }
                    if std::env::var("GZHMUBOX_SELFCHECK_HOLD").ok().as_deref() != Some("1") {
                        handle.exit(0);
                    }
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Tauri 应用启动失败");
}

/// 数据目录：桌面沿用 ~/.config/gzhmubox，移动端用系统给的应用目录。
fn data_dir(app: &tauri::AppHandle) -> std::path::PathBuf {
    #[cfg(desktop)]
    {
        // Linux/macOS 有 HOME，沿用 ~/.config/gzhmubox；Windows 没有 HOME，
        // 交给 Tauri 取 %APPDATA%\gzhmubox，否则会写到程序当前目录
        if std::env::var_os("HOME").is_some() {
            crate::paths::data_dir()
        } else {
            app.path()
                .app_config_dir()
                .unwrap_or_else(|_| crate::paths::data_dir())
        }
    }
    #[cfg(not(desktop))]
    {
        app.path()
            .app_config_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("/data/data/cn.gzmu.gzhmubox/files".to_string()))
    }
}
