//! 教务系统（强智 jsxsd）：统一身份认证登录 + 成绩 / 考试 / 学籍 / 教学进度。
//!
//! 与门户（`sso` + WebVPN）不同，教务是校内直连站点，但登录同样走 CAS：
//! 未登录时它不返回 302，而是回一段 `window.location.href='…cas/login?service=…'`
//! 的脚本页，所以取页面一律用 `sso::fetch_page`（它同时跟 3xx 和脚本跳转）。
//!
//! 服务串是 `http://jwgl.gzhmu.edu.cn/jsxsd/`（http，带尾部斜杠）；票只对这一个
//! 服务有效，换成 https 或换路径都会被 CAS 判无效。

use serde::{Deserialize, Serialize};

/// 教务站点根（页面一律走 https；CAS 的 service 串却是 http，不要统一）。
pub(crate) const BASE: &str = "https://jwgl.gzhmu.edu.cn/jsxsd";
/// CAS 的 service 参数，必须与教务跳统一认证时送的一模一样。
pub const SERVICE: &str = "http://jwgl.gzhmu.edu.cn/jsxsd/";

/// 一条成绩。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Grade {
    pub term: String,
    pub code: String,
    pub name: String,
    pub score: String,
    pub flag: String,
    pub credit: String,
    pub hours: String,
    pub gpa: String,
    pub retake_term: String,
    pub exam_way: String,
    pub exam_type: String,
}

/// 一场考试。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Exam {
    pub campus: String,
    pub exam_campus: String,
    pub session: String,
    pub code: String,
    pub name: String,
    pub teacher: String,
    pub time: String,
    pub room: String,
    pub seat: String,
    pub ticket_no: String,
    pub note: String,
}

/// 某学期的考试安排。学校接口必须带学期（`xnxqid`），不带就回空表，
/// 所以学期的来源与课表一样取页面默认值，而不是写死当期。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ExamSheet {
    pub term: String,
    /// 考试查询页上的可选学期（新旧都列出来），界面据此渲染学期下拉。
    pub terms: Vec<String>,
    pub items: Vec<Exam>,
}

/// 学籍卡片上的一行（键值对，顺序按页面来）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Kv {
    pub k: String,
    pub v: String,
    /// 这一项是张子表（家庭成员 / 学习简历 / 学籍异动 / 处分）：表头一行 + 数据行
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub head: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Vec<String>>,
}

/// 教学进度里的一门课。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Course {
    pub code: String,
    pub name: String,
    pub people: String,
    pub hours: String,
    pub unit: String,
    pub teachers: String,
    pub classes: String,
    /// 查明细要用的 id（页面里 `loadShjhmx('…')` 的第一个参数）。
    pub tzdid: String,
}

/// 某门课的一次上课安排。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Slot {
    pub week: String,
    pub kind: String,
    /// 原始编码，如 `11011` = 周一第 10-11 节。
    pub code: String,
    pub weekday: u8,
    pub period_from: u8,
    pub period_to: u8,
    pub content: String,
    pub hours: String,
    pub way: String,
    pub tool: String,
    pub teacher: String,
    pub place: String,
    pub date: String,
}

/// 教学进度整包：可选学期 + 课程列表。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Progress {
    pub terms: Vec<String>,
    /// 页面默认选中的学期（没传 term 时用它）。
    pub current: String,
    pub courses: Vec<Course>,
    /// 这份数据是从本地缓存来的（学校晚上维护、断网时用）
    #[serde(default)]
    pub cached: bool,
    #[serde(default)]
    pub cached_at: String,
}

/// 会话还能不能用（cookie 罐里有 CAS 票或教务自己的会话）。
/// WebVPN 票不算：它只能说明校外代理登录过，不代表 jwgl 的会话还活着。
pub fn session_ready() -> bool {
    crate::sso::cookies()
        .iter()
        .any(|(k, _)| k == "TGC" || k == "bzb_jsxsd" || k == "JSESSIONID")
}

static SESSION_CHECK: std::sync::Mutex<Option<(std::time::Instant, bool)>> =
    std::sync::Mutex::new(None);

/// 会话是不是真的还能用。cookie 罐里有票不等于票没过期：CAS 的 TGC 失效后
/// 页面仍会回一段跳登录页的脚本，只看 cookie 名会把界面骗成「已登录」。
/// 这里真的去取一次教务首页，并把结果缓存 60 秒，避免每次刷新都多一次请求。
pub async fn session_valid() -> bool {
    if !session_ready() {
        return false;
    }
    if let Ok(g) = SESSION_CHECK.lock() {
        if let Some((at, ok)) = *g {
            if at.elapsed() < std::time::Duration::from_secs(60) {
                return ok;
            }
        }
    }
    // connect() 在断网/WebVPN 半通时会卡很久，状态查询不能把整页 UI 拖死。
    let ok = match tokio::time::timeout(std::time::Duration::from_secs(6), connect()).await {
        Ok(r) => r.is_ok(),
        Err(_) => false,
    };
    if let Ok(mut g) = SESSION_CHECK.lock() {
        *g = Some((std::time::Instant::now(), ok));
    }
    ok
}

/// 登录/退出后清掉探测缓存，别让刚登录还沿用 60 秒前的「未登录」。
pub fn reset_session_check() {
    if let Ok(mut g) = SESSION_CHECK.lock() {
        *g = None;
    }
}

/// 教务站点能不能直连：只有校内网通（校外 jwgl 解析不到/连不上）。
///
/// 登录前用它决定这次走「校内直连」还是「校外 WebVPN」。不拿 eportal 网关代判：
/// 有线宿舍口、图书馆出口、开了分流代理时网关不一定可达，教务却通。
pub fn direct_reachable() -> bool {
    let Ok(c) = crate::http::blocking()
        .timeout(std::time::Duration::from_millis(2500))
        .no_proxy()
        .build()
    else {
        return false;
    };
    // 校外直连时网关/防火墙回的是 401/403，传输成功不代表能连教务：必须 200 且像教务主页。
    // （2026-12-03 实测：连热点后 xsMain.jsp 回 403，旧写法仍判定「可直接连」，于是校外也走直连、全线 403）
    let Ok(r) = c.get(format!("{BASE}/framework/xsMain.jsp")).send() else {
        return false;
    };
    if r.status().as_u16() != 200 {
        return false;
    }
    match r.text() {
        Ok(t) => t.contains("jsxsd") && !t.contains("cas/login") && !t.contains("401 Forbidden"),
        Err(_) => false,
    }
}

/// 当前这套 cookie 还能不能真的打开教务页。
///
/// 只看 cookie 名字会假报已登录（WebVPN 的旧票能一直留着）；登录状态页和
/// 成绩/考试页都必须用这个真探测的结果，别拿 `session_ready()` 糊弄。
pub async fn session_ok() -> bool {
    probe_session().await.unwrap_or(false)
}

async fn probe_session() -> Result<bool, String> {
    let (st, body) = crate::sso::fetch_page(&format!("{BASE}/framework/xsMain.jsp")).await?;
    Ok(st == 200 && !body.contains("cas/login") && body.contains("jsxsd"))
}

/// 用已有的 TGC 把教务会话建立起来（不用验证码）。拿到 TGC 之前调用会失败。
pub async fn connect() -> Result<(), String> {
    if probe_session().await.unwrap_or(false) {
        return Ok(());
    }
    // 手里通常已经有 TGC，只是还差一张服务票。先用它把 jwgl 会话建起来再试一次；
    // 这一步失败（比如 TGC 真过期）就按原样报“需要重新登录”。
    if crate::sso::establish_service(SERVICE).await.is_ok() && probe_session().await.unwrap_or(false) {
        return Ok(());
    }
    Err("教务会话没建立起来，需要重新登录统一身份认证".into())
}

/// 账号密码 + 验证码登录教务（与门户共用同一套 CAS）。
pub async fn login(account: &str, password: &str, captcha: &str) -> Result<(), String> {
    // 只认 CAS 那一跳：票由 connect() 去消费，避免 http://jwgl 那一步慢一点就误报成密码错
    crate::sso::login_accept(SERVICE, account, password, captcha).await?;
    connect().await?;
    reset_session_check();
    crate::sso::save_session().map(|_| ()).or_else(|_| Ok(()))
}

/// 成绩（全部学期）。
async fn grades_live() -> Result<Vec<Grade>, String> {
    let (st, body, remote, server) = grades_post().await?;
    if st != 200 {
        return Err(grades_http_error(st, &body, &remote, &server));
    }
    let list = parse_grades(&body);
    if list.is_empty() && body.contains("cas/login") {
        return Err("会话已过期，请重新登录".into());
    }
    Ok(list)
}

/// 提交成绩查询表单；遇到 3xx 先用现有 TGC 重新换一张教务服务票再试一次。
///
/// 这条接口在校内直连和校外 WebVPN 下都可能先被甩到登录页。一次重试能覆盖
/// 「TGC 还在、服务票过期」的情况；仍不行就把状态码交回去，由界面给出可操作提示。
async fn grades_post() -> Result<(u16, String, String, String), String> {
    let form = || {
        vec![
            ("kksj", String::new()),
            ("kcxz", String::new()),
            ("kcsx", String::new()),
            ("kcmc", String::new()),
            ("xsfs", "all".into()),
        ]
    };
    let first = crate::sso::post_form_follow_hop(&format!("{BASE}/kscj/cjcx_list"), form()).await?;
    if !(300..400).contains(&first.0) {
        return Ok(first);
    }
    let _ = crate::sso::establish_service(SERVICE).await;
    crate::sso::post_form_follow_hop(&format!("{BASE}/kscj/cjcx_list"), form()).await
}

/// 把成绩接口的非 200 变成用户能照做的提示，不再只报一个 HTTP 302。
fn grades_http_error(st: u16, body: &str, remote: &str, server: &str) -> String {
    if body.contains("cas/login") || body.contains("统一身份认证") {
        return "成绩接口跳到统一身份认证：会话已过期，请重新登录".into();
    }
    if (300..400).contains(&st) {
        return "成绩接口被重定向（HTTP 302）：教务或校园网会话失效，请重新登录".into();
    }
    // 会话失效时 WebVPN 对 POST 常回 404 而不是 302；别把包装页当“接口不存在”。
    if st == 404 && (body.contains("webvpn") || body.contains("wengine") || body.contains("wengine_vpn_ticket")) {
        return "成绩接口被 WebVPN 拦下（HTTP 404）：会话已过期，请重新登录".into();
    }
    // 带一行现场：校园网直连还是校外 WebVPN、响应开头是什么。只截短片段，便于截图反馈。
    let route = if crate::sso::campus_direct() { "校内直连" } else { "校外 WebVPN" };
    let snip: String = body.chars().filter(|c| !c.is_whitespace()).take(90).collect();
    let where_ = match (remote.is_empty(), server.is_empty()) {
        (false, false) => format!("目标 {remote}，Server {server}"),
        (false, true) => format!("目标 {remote}"),
        (true, false) => format!("Server {server}"),
        (true, true) => String::new(),
    };
    let tail = if snip.is_empty() { String::new() } else { format!("；响应开头：{snip}") };
    format!("成绩接口返回 HTTP {st}（{route}；{where_}，会话失效或接口改版，先退出重登再试）{tail}")
}

/// 汇总数字：门数、学分、平均学分绩点、平均成绩。
///
/// 不再直接用学校页头那一行：学校的「绩点统计时间」常常滞后（实测 2026-11-11 的页面
/// 还在写 72 门 / 134 学分 / 2.94，而成绩行已经是新的），所以一律由本地按成绩行重算，
/// 口径跟学校补算后的一致：门数与学分只算已通过的课；绩点按学分加权，绩点列为 0 视为
/// 「学校还没算」不进分母；平均成绩按学分加权，只算百分制且及格的课。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// 已通过的门数
    pub count: usize,
    /// 已通过课程的学分合计
    pub credits: f64,
    /// 平均学分绩点（学分加权）
    pub gpa: f64,
    /// 平均成绩（学分加权，只算百分制及格课）
    pub avg_score: f64,
}

/// 学校成绩页头部原样解析出来的旧统计，用来在界面上解释差异。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct SchoolStat {
    pub count: usize,
    pub credits: f64,
    pub gpa: f64,
    pub avg_score: f64,
    /// 页头上的「绩点统计时间：2026-11-11 11:00:43」原文，解析不到就是空串
    pub stamp: String,
}

/// 一个学期的成绩汇总（本地算，不是学校口径）。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TermStat {
    pub term: String,
    pub count: usize,
    /// 学分合计
    pub credits: f64,
    /// 按学分加权的绩点
    pub gpa_weighted: f64,
    /// 算术平均绩点
    pub gpa_mean: f64,
    /// 算术平均成绩
    pub avg_score: f64,
    /// 这一学期挂了（<60 或缺考）几门
    pub failed: usize,
    /// 学校没算绩点（绩点列是 0 但成绩及格）的课有几门
    pub gpa_missing: usize,
}

/// 「个人」页一次要拿的全部东西。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Personal {
    /// 按当前成绩行重算的汇总（口径见 Summary 的说明）
    pub summary: Summary,
    /// 学校页头那一行旧统计（可能滞后，界面上并排说明）
    pub school: SchoolStat,
    /// 本地算的分学期汇总（按学期从旧到新）
    pub terms: Vec<TermStat>,
    /// 挂科记录（成绩 <60 或缺考/不及格）
    pub fails: Vec<Grade>,
    /// 本学期（教学进度里的当前学期）课程清单
    pub courses: Vec<Course>,
    pub term: String,
}

/// 从成绩页头部抠「所修门数:72 所修总学分:134 平均学分绩点:2.94 平均成绩:80.94」。
pub fn parse_summary(html: &str) -> Summary {
    let text = cell_text(html);
    let grab = |label: &str| -> Option<f64> {
        let i = text.find(label)?;
        let rest = &text[i + label.len()..];
        let rest = rest.trim_start_matches([':', '：']);
        let num: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        num.parse().ok()
    };
    Summary {
        count: grab("所修门数").unwrap_or(0.0) as usize,
        credits: grab("所修总学分").unwrap_or(0.0),
        gpa: grab("平均学分绩点").unwrap_or(0.0),
        avg_score: grab("平均成绩").unwrap_or(0.0),
    }
}

fn num(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok()
}

/// 一门课是否算挂科：成绩 <60，或成绩字段是「缺考 / 不及格 / 无成绩」这类。
pub fn is_fail(g: &Grade) -> bool {
    let s = g.score.trim();
    if let Some(v) = num(s) {
        return v < 60.0;
    }
    ["缺考", "不及格", "无成绩", "未修", "旷考"].iter().any(|k| s.contains(k))
}

/// 一门课是否算「已通过」：百分制 ≥60，或等级制的合格 / 通过 / 优 / 良 / 中 / 及格。
pub fn is_pass(g: &Grade) -> bool {
    let s = g.score.trim();
    if s.is_empty() {
        return false;
    }
    // 先排除含否定的词：「不合格」里有「合格」，「不及格」里有「及格」。
    if ["不合格", "不及格", "缺考", "无成绩", "未修", "旷考"].iter().any(|k| s.contains(k)) {
        return false;
    }
    if let Some(v) = num(s) {
        return v >= 60.0;
    }
    ["合格", "通过", "优秀", "良好", "中等", "及格", "优", "良", "中"].iter().any(|k| s.contains(k))
}

/// 按成绩行重算汇总（口径见 Summary 的说明）。
pub fn summarize(grades: &[Grade]) -> Summary {
    let mut count = 0;
    let mut credits = 0.0;
    let mut gpa_w = 0.0;
    let mut gpa_c = 0.0;
    let mut avg_w = 0.0;
    let mut avg_c = 0.0;
    for g in grades {
        let c = num(&g.credit).unwrap_or(0.0);
        // 绩点：正数才参与加权；0 一律当「学校还没算」，挂了也一样（挂了只影响门数/学分）
        if let Some(p) = num(&g.gpa) {
            if p > 0.0 && c > 0.0 {
                gpa_w += p * c;
                gpa_c += c;
            }
        }
        if !is_pass(g) {
            continue;
        }
        count += 1;
        credits += c;
        if let Some(v) = num(&g.score) {
            if c > 0.0 {
                avg_w += v * c;
                avg_c += c;
            }
        }
    }
    Summary {
        count,
        credits,
        gpa: if gpa_c > 0.0 { gpa_w / gpa_c } else { 0.0 },
        avg_score: if avg_c > 0.0 { avg_w / avg_c } else { 0.0 },
    }
}

/// 从成绩页头部抠「绩点统计时间：2026-11-11 11:00:43」。
pub fn parse_stamp(html: &str) -> String {
    let text = cell_text(html);
    let Some(i) = text.find("绩点统计时间") else {
        return String::new();
    };
    let rest = text[i..].trim_start_matches(|c: char| c != ':' && c != '：');
    let rest = rest.trim_start_matches([':', '：']).trim_start();
    rest.chars().take(19).collect::<String>().trim().to_string()
}

/// 按学期汇总：学分加权绩点、算术平均绩点、平均成绩、挂科数、未算绩点数。
/// 学期按字符串升序（形如 2025-2026-1）。门数/学分只算已通过的课，与总汇总同一口径。
pub fn term_stats(grades: &[Grade]) -> Vec<TermStat> {
    let mut terms: Vec<String> = grades
        .iter()
        .map(|g| g.term.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    terms.sort();
    terms.dedup();
    terms
        .into_iter()
        .map(|term| {
            let rows: Vec<&Grade> = grades.iter().filter(|g| g.term.trim() == term).collect();
            let mut count = 0;
            let mut credits = 0.0;
            let mut gpa_sum = 0.0;
            let mut gpa_n = 0.0;
            let mut gpa_w = 0.0;
            // 只有绩点 >0 的课才参与加权，分母也只算这些课的学分：学校把不少课的绩点列
            // 留成 0（表示「还没算」），当成真 0 会系统性拉低加权绩点。
            let mut gpa_credits = 0.0;
            let mut avg_w = 0.0;
            let mut avg_c = 0.0;
            let mut failed = 0;
            let mut gpa_missing = 0;
            for g in &rows {
                let c = num(&g.credit).unwrap_or(0.0);
                let gpa = num(&g.gpa);
                if let Some(p) = gpa {
                    if p > 0.0 {
                        gpa_sum += p;
                        gpa_n += 1.0;
                        if c > 0.0 {
                            gpa_w += p * c;
                            gpa_credits += c;
                        }
                    }
                }
                if !is_pass(g) {
                    if is_fail(g) {
                        failed += 1;
                    }
                    continue;
                }
                count += 1;
                credits += c;
                if gpa.map(|p| p <= 0.0).unwrap_or(true) {
                    gpa_missing += 1;
                }
                if let Some(v) = num(&g.score) {
                    if c > 0.0 {
                        avg_w += v * c;
                        avg_c += c;
                    }
                }
            }
            TermStat {
                term,
                count,
                credits,
                gpa_weighted: if gpa_credits > 0.0 { gpa_w / gpa_credits } else { 0.0 },
                gpa_mean: if gpa_n > 0.0 { gpa_sum / gpa_n } else { 0.0 },
                avg_score: if avg_c > 0.0 { avg_w / avg_c } else { 0.0 },
                failed,
                gpa_missing,
            }
        })
        .collect()
}

/// 「个人」页数据：本地汇总 + 学期汇总 + 挂科 + 当前学期课程。
///
/// 以前这里自己再 POST 一次 cjcx_list。校外走 WebVPN 时它和成绩页的请求同时到，
/// 其中一个会被回成没有成绩行的包装页（HTTP 200），解析出 0 门，界面就显示
/// 「成绩里还没有已通过的课」，而下面的成绩表却有 73 门。
/// 现在直接复用 grades()：它自带 12 秒超时、失败重试和成绩缓存回落，
/// 汇总与成绩表因此永远同源，也不会多打一次会被串行化的 POST。
pub async fn personal() -> Result<Personal, String> {
    let rows = grades().await?;
    let grades = rows.data;
    if grades.is_empty() {
        return Err("成绩还没读到，等一会儿再按右上角刷新".into());
    }
    // 界面主数字按当前成绩行重算；学校页头的旧统计不参与展示。
    let summary = summarize(&grades);
    let terms = term_stats(&grades);
    let fails: Vec<Grade> = grades.iter().filter(|g| is_fail(g)).cloned().collect();
    let progress = progress("").await.unwrap_or_default();
    Ok(Personal {
        summary,
        school: SchoolStat::default(),
        terms,
        fails,
        term: progress.current.clone(),
        courses: progress.courses,
    })
}

/// 考试安排。
///
/// 接口是 POST `xsks/xsksap_list`，**必须带 `xnxqid`**：只送 `xqlb/xqmc/zzxxm`
/// 会回一张空表（HTTP 200），以前就是这样，界面上表现为「当前没有考试安排」。
/// 学期取查询页里默认选中的那个；被踢回 CAS 时页面是登录页，不能当空表返回。
async fn exams_live(term: Option<String>) -> Result<ExamSheet, String> {
    let (st, body) = crate::sso::fetch_page(&format!("{BASE}/xsks/xsksap_query")).await?;
    if st != 200 {
        return Err(format!("考试查询页返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    // 学期下拉：查询页自带全部选项；没指定学期时用页面默认选中的那个。
    let terms = parse_terms(&body);
    let want = term.unwrap_or_default().trim().to_string();
    let term = if want.is_empty() {
        parse_selected_term(&body).unwrap_or_else(current_term)
    } else {
        want
    };
    let form: Vec<(&str, String)> = vec![
        ("xqlbmc", String::new()),
        ("xnxqid", term.clone()),
        ("xqlb", String::new()),
        ("shouyedizhi", "/jsxsd".to_string()),
    ];
    let (st, body) = crate::sso::post_form_follow(&format!("{BASE}/xsks/xsksap_list"), form).await?;
    if st != 200 {
        return Err(format!("考试接口返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    Ok(ExamSheet { term, terms, items: parse_exams(&body) })
}

/// 学籍卡片。
async fn profile_live() -> Result<Vec<Kv>, String> {
    let (st, body) = crate::sso::fetch_page(&format!("{BASE}/grxx/xsxx")).await?;
    if st != 200 {
        return Err(format!("学籍接口返回 HTTP {st}"));
    }
    let list = parse_profile(&body);
    if list.is_empty() {
        return Err("学籍卡片没解析出内容".into());
    }
    Ok(list)
}

/// 教学进度（课表的替代入口）：拿可选学期 + 某学期的课程。
pub async fn progress(term: &str) -> Result<Progress, String> {
    // 未登录时别先去撞网络（校园网断开时会挂到超时），有缓存就直接给缓存
    if !session_ready() {
        if let Some(mut c) = progress_cache(term) {
            c.cached = true;
            return Ok(c);
        }
    }
    // 校外（连热点）又没有 WebVPN 会话：请求只会挂着等超时，直接给缓存
    if !crate::sso::campus_direct() && !crate::sso::vpn_ready() {
        if let Some(mut c) = progress_cache(term) {
            c.cached = true;
            return Ok(c);
        }
    }
    // 校外连了热点但还留着校内会话时，请求会一直挂着等超时；限一下，超时直接走缓存
    let live = match tokio::time::timeout(std::time::Duration::from_secs(10), progress_live(term)).await {
        Ok(r) => r,
        Err(_) => Err("教务请求超时（校外要先把 WebVPN 登上）".to_string()),
    };
    match live {
        Ok(mut p) if !p.courses.is_empty() => {
            p.cached = false;
            p.cached_at = now_stamp();
            write_cache("progress", &p.current.clone(), &p);
            Ok(p)
        }
        // 没登录 / 学校维护时教务会回空表而不是报错，空表同样按读失败处理
        Ok(p) => match progress_cache(term) {
            Some(mut c) => { c.cached = true; Ok(c) }
            None => Ok(p),
        },
        Err(e) => match progress_cache(term) {
            Some(mut c) => { c.cached = true; Ok(c) }
            None => Err(e),
        },
    }
}

/// 读本地进度缓存；传空 term 时缓存是按 current 存的，兜底扫一遍取最新那份。
fn progress_cache(term: &str) -> Option<Progress> {
    if let Some(c) = read_cache::<Progress>("progress", term) {
        return Some(c);
    }
    cache_dir()
        .read_dir()
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("cache-progress-") && n.ends_with(".json"))
        .filter_map(|n| {
            let t = n.trim_start_matches("cache-progress-").trim_end_matches(".json").to_string();
            read_cache::<Progress>("progress", &t)
        })
        .max_by_key(|c| c.cached_at.clone())
}

async fn progress_live(term: &str) -> Result<Progress, String> {
    let (st, body) = crate::sso::fetch_page(&format!("{BASE}/kbxx/xsskjhQuery")).await?;
    if st != 200 {
        return Err(format!("教学进度页返回 HTTP {st}"));
    }
    let terms = parse_terms(&body);
    let want = term.trim().to_string();
    if !want.is_empty() {
        let courses = course_list(&want).await?;
        return Ok(Progress { terms, current: want, courses, cached: false, cached_at: String::new() });
    }
    // 没指定学期：先按今天算出来的当期学期，再往后依次退（学校默认值常是还没开课的学期，
    // 而且连续快速查会触发服务端返回空，所以每次之间让一下）。
    // 学校页面的学期下拉本来就有默认选中项，先用它；按日期猜只作兜底。
    let guess = parse_selected_term(&body).unwrap_or_else(current_term);
    let mut order: Vec<String> = vec![guess];
    order.extend(terms.iter().cloned());
    order.dedup();
    let mut first_ok: Option<Progress> = None;
    for t in order.into_iter().take(5) {
        let courses = course_list(&t).await?;
        if !courses.is_empty() {
            return Ok(Progress { terms, current: t, courses, cached: false, cached_at: String::new() });
        }
        if first_ok.is_none() {
            first_ok = Some(Progress { terms: terms.clone(), current: t, courses, cached: false, cached_at: String::new() });
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    }
    first_ok.ok_or_else(|| "教学进度页没读到学期列表".to_string())
}

/// 按今天推算当期学年学期：8 月及以后是 X-(X+1)-1，2-7 月是 (X-1)-X-2。
pub fn current_term() -> String {
    use chrono::Datelike;
    let now = chrono::Local::now();
    let y = now.year();
    if now.month() >= 8 {
        format!("{y}-{}-1", y + 1)
    } else {
        format!("{}-{y}-2", y - 1)
    }
}

async fn course_list(term: &str) -> Result<Vec<Course>, String> {
    let form: Vec<(&str, String)> = vec![
        ("xnxqid", term.to_string()),
        ("kkyx", String::new()),
        ("kcmc", String::new()),
        ("skjs", String::new()),
        ("mold", String::new()),
        ("key", String::new()),
    ];
    let (st, list_html) =
        crate::sso::post_form_with_jar(&format!("{BASE}/kbxx/xsskjhxx"), form).await?;
    if st != 200 {
        return Err(format!("教学进度查询返回 HTTP {st}"));
    }
    Ok(parse_courses(&list_html))
}

/// 某门课的上课安排明细。
pub async fn slots(tzdid: &str) -> Result<Vec<Slot>, String> {
    let url = format!("{BASE}/kbxx/xsskjhxxmx?tzdid={}&inittzdid={}", tzdid, tzdid);
    let (st, body) = crate::sso::fetch_page(&url).await?;
    if st != 200 {
        return Err(format!("课程明细返回 HTTP {st}"));
    }
    Ok(parse_slots(&body))
}

/// 学期理论课表（/xskb/xskb_list.do）里的一格课。
///
/// 这一页不是「一行一次课」：星期由列序号给出，节次藏在 title='周次(节次)' 的
/// 文本里（如 10(周)[01-02-03-04-05节]），同一格可能叠着好几门课。它是教学进度的
/// 超集：像「抗体工程综合实验」这类在教学进度里查不到上课安排的课，只在这里有。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TheoryCell {
    pub course: String,
    /// 课程名后面括号里的班级（如 24生技03），没有就是空
    pub class: String,
    pub weeks: Vec<u8>,
    pub weekday: u8,
    pub period_from: u8,
    pub period_to: u8,
    pub place: String,
    pub teacher: String,
}

/// 表格与导出统一用的一节课：教学进度的明细，或理论课表补出来的一格（日期由周次推）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct GridSlot {
    pub course: String,
    pub code: String,
    pub date: String,
    pub weekday: u8,
    pub period_from: u8,
    pub period_to: u8,
    pub week: String,
    pub place: String,
    pub teacher: String,
    pub content: String,
}

/// 整学期课表：两处数据源合并后的结果。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Schedule {
    pub slots: Vec<GridSlot>,
    /// 上课安排没读到的课程名（不吞错，界面要能说出来缺了哪几门）
    pub failed: Vec<String>,
    /// 理论课表补出来的课次数
    pub theory: usize,
    /// 理论课表没读成的原因（教学进度那半边照样能用，所以不当整体失败）
    pub theory_error: Option<String>,
    /// 这份课表是从本地缓存来的
    #[serde(default)]
    pub cached: bool,
    #[serde(default)]
    pub cached_at: String,
}

/// 带「是不是本地缓存」的结果包装：界面据此标「离线缓存 · MM-DD HH:MM」。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Cached<T> {
    pub data: T,
    pub cached: bool,
    pub cached_at: String,
    /// 缓存格式版本：解析逻辑换代后旧缓存直接作废，免得把上次的错误结构画到界面上。
    #[serde(default)]
    pub v: u32,
}

pub(crate) const CACHE_VERSION: u32 = 3;

/// 没登录、或校外又没有 WebVPN 票：先去撞网络只会挂到超时，直接给缓存。
pub(super) fn offline() -> bool {
    !session_ready() || (!crate::sso::campus_direct() && !crate::sso::vpn_ready())
}

fn cached_of<T>(data: T, stamp: String) -> Cached<T> {
    Cached { data, cached: true, cached_at: stamp, v: CACHE_VERSION }
}

pub async fn grades() -> Result<Cached<Vec<Grade>>, String> {
    if offline() {
        if let Some(c) = grades_cache() {
            return Ok(c);
        }
    }
    let live = tokio::time::timeout(std::time::Duration::from_secs(12), grades_live())
        .await
        .unwrap_or_else(|_| Err("成绩请求超时（校外要先把 WebVPN 登上）".to_string()));
    match live {
        Ok(v) if !v.is_empty() => {
            let stamp = now_stamp();
            write_cache("grades", "all", &Cached { data: v.clone(), cached: false, cached_at: stamp.clone(), v: CACHE_VERSION });
            Ok(Cached { data: v, cached: false, cached_at: stamp, v: CACHE_VERSION })
        }
        // 学校维护/会话失效时可能回空表而不是错误：空表同样当读失败，回落缓存
        Ok(v) => match grades_cache() {
            Some(c) => Ok(c),
            None => Ok(Cached { data: v, cached: false, cached_at: now_stamp(), v: CACHE_VERSION }),
        },
        Err(e) => match grades_cache() {
            Some(c) => Ok(c),
            None => Err(e),
        },
    }
}

fn grades_cache() -> Option<Cached<Vec<Grade>>> {
    let c: Cached<Vec<Grade>> = read_cached("grades", "all")?;
    if c.data.is_empty() {
        return None;
    }
    Some(cached_of(c.data, c.cached_at))
}

pub async fn exams(term: Option<String>) -> Result<Cached<ExamSheet>, String> {
    let want = term.clone().unwrap_or_default();
    if offline() {
        if let Some(c) = exams_cache(&want) {
            return Ok(c);
        }
    }
    let live = tokio::time::timeout(std::time::Duration::from_secs(15), exams_live(term))
        .await
        .unwrap_or_else(|_| Err("考试安排请求超时（校外要先把 WebVPN 登上）".to_string()));
    match live {
        Ok(sheet) if !sheet.items.is_empty() => {
            let stamp = now_stamp();
            let key = if sheet.term.is_empty() { "default".to_string() } else { sheet.term.clone() };
            write_cache("exams", &key, &Cached { data: sheet.clone(), cached: false, cached_at: stamp.clone(), v: CACHE_VERSION });
            Ok(Cached { data: sheet, cached: false, cached_at: stamp, v: CACHE_VERSION })
        }
        Ok(sheet) => match fallback_exams_cache(&want) {
            Some(c) => Ok(c),
            None => Ok(Cached { data: sheet, cached: false, cached_at: now_stamp(), v: CACHE_VERSION }),
        },
        Err(e) => match fallback_exams_cache(&want) {
            Some(c) => Ok(c),
            None => Err(e),
        },
    }
}

/// 读某学期的考试缓存。指定学期只认这一份，不能退到别的学期：
/// 退到最新那份会让「换学期」看到同一张表，学期标签还写着新选的那个。
fn exams_cache(term: &str) -> Option<Cached<ExamSheet>> {
    if term.is_empty() {
        return exams_latest();
    }
    read_cached::<ExamSheet>("exams", term).map(|c| cached_of(c.data, c.cached_at))
}

/// 读失败时的兜底：没指定学期才允许拿最新一份顶上（学校维护时至少还有数），
/// 指定了学期就只认这个学期的缓存，绝不拿别的学期冒充。
fn fallback_exams_cache(term: &str) -> Option<Cached<ExamSheet>> {
    if term.is_empty() { exams_latest() } else { exams_cache(term) }
}

fn exams_latest() -> Option<Cached<ExamSheet>> {
    cache_dir()
        .read_dir()
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("cache-exams-") && n.ends_with(".json"))
        .filter_map(|n| {
            let t = n.trim_start_matches("cache-exams-").trim_end_matches(".json").to_string();
            read_cached::<ExamSheet>("exams", &t)
        })
        .max_by_key(|c| c.cached_at.clone())
        .map(|c| cached_of(c.data, c.cached_at))
}

pub async fn profile() -> Result<Cached<Vec<Kv>>, String> {
    if offline() {
        if let Some(c) = profile_cache() {
            return Ok(c);
        }
    }
    let live = tokio::time::timeout(std::time::Duration::from_secs(12), profile_live())
        .await
        .unwrap_or_else(|_| Err("学籍请求超时（校外要先把 WebVPN 登上）".to_string()));
    match live {
        Ok(v) if !v.is_empty() => {
            let stamp = now_stamp();
            write_cache("profile", "all", &Cached { data: v.clone(), cached: false, cached_at: stamp.clone(), v: CACHE_VERSION });
            Ok(Cached { data: v, cached: false, cached_at: stamp, v: CACHE_VERSION })
        }
        Ok(v) => match profile_cache() {
            Some(c) => Ok(c),
            None => Ok(Cached { data: v, cached: false, cached_at: now_stamp(), v: CACHE_VERSION }),
        },
        Err(e) => match profile_cache() {
            Some(c) => Ok(c),
            None => Err(e),
        },
    }
}

// ---------- 学分进度（培养方案及完成情况） ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlanItem {
    pub name: String,
    pub required: f64,
    pub done: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Plan {
    pub items: Vec<PlanItem>,
    pub required: f64,
    pub done: f64,
}

/// 培养方案页把每个课程平台的「应修 / 已修」写在同一格里，形如
/// 集中实践平台<br>(应修 33 / 已修 10)；按格子扫，不依赖表格行列结构。
/// 页面标签大小写混着写（<TD> 配 </TD>），所以按 ASCII 小写副本定位、
/// 再用同一偏移回原文切片（ASCII 小写不改字节位置）。
pub fn parse_plan(html: &str) -> Plan {
    let lower = ascii_lower(html);
    let mut plan = Plan::default();
    let mut i = 0;
    while let Some(pos) = lower[i..].find("<t") {
        let start = i + pos;
        let Some(open_rel) = lower[start..].find('>') else { break };
        let open_end = start + open_rel;
        let tag: String = lower[start + 1..open_end].chars().take(2).collect();
        // 只处理单元格：table/tbody 之类会把整段表头当成一格
        if tag != "td" && tag != "th" {
            i = open_end + 1;
            continue;
        }
        let body_start = open_end + 1;
        let close_rel = match (lower[body_start..].find("</td>"), lower[body_start..].find("</th>")) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let (raw, next) = match close_rel {
            Some(c) => (&html[body_start..body_start + c], body_start + c + 5),
            None => (&html[body_start..], lower.len()),
        };
        if raw.contains("应修") {
            if let Some(item) = plan_item(raw) {
                plan.items.push(item);
            }
        }
        i = next.max(body_start);
    }
    plan.required = plan.items.iter().map(|i| i.required).sum();
    plan.done = plan.items.iter().map(|i| i.done).sum();
    plan
}

/// ASCII 小写副本：只改 A-Z，字节长度与原文一一对应。
fn ascii_lower(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c })
        .collect()
}
fn plan_item(raw: &str) -> Option<PlanItem> {
    let text = strip_tags(raw);
    let idx = text.find("应修")?;
    // 「平台名 <br>(应修 …)」去掉标签后残留一个左括号，一并剥掉
    let name = text[..idx]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches([':', '：', '、', '(', '（'])
        .trim()
        .to_string();
    // 合计行由 items 求和得出，页面上若也有合计格就跳过，避免算两遍
    if name.is_empty() || name.contains("合计") || name.contains("总计") {
        return None;
    }
    let tail = &text[idx + "应修".len()..];
    let required = number_at(tail)?;
    let di = tail.find("已修")?;
    let done = number_at(&tail[di + "已修".len()..])?;
    Some(PlanItem { name, required, done })
}

/// 从一串文字里取第一个数字（允许小数点），取不到返回 None。
fn number_at(s: &str) -> Option<f64> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let digits: String = s[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits.trim_end_matches('.').parse().ok()
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    crate::parser::unescape_html(&out)
}

pub async fn plan() -> Result<Cached<Plan>, String> {
    if offline() {
        if let Some(c) = plan_cache() {
            return Ok(c);
        }
    }
    let live = tokio::time::timeout(std::time::Duration::from_secs(15), plan_live())
        .await
        .unwrap_or_else(|_| Err("培养方案请求超时（校外要先把 WebVPN 登上）".to_string()));
    match live {
        Ok(p) if !p.items.is_empty() => {
            let stamp = now_stamp();
            write_cache("plan", "all", &Cached { data: p.clone(), cached: false, cached_at: stamp.clone(), v: CACHE_VERSION });
            Ok(Cached { data: p, cached: false, cached_at: stamp, v: CACHE_VERSION })
        }
        Ok(p) => match plan_cache() {
            Some(c) => Ok(c),
            None => Ok(Cached { data: p, cached: false, cached_at: now_stamp(), v: CACHE_VERSION }),
        },
        Err(e) => match plan_cache() {
            Some(c) => Ok(c),
            None => Err(e),
        },
    }
}

async fn plan_live() -> Result<Plan, String> {
    let (st, body) = crate::sso::fetch_page(&format!("{BASE}/pyfa/topyfamx")).await?;
    if st != 200 {
        return Err(format!("培养方案页面返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    let p = parse_plan(&body);
    if p.items.is_empty() {
        return Err("培养方案页面里没解析出学分要求".into());
    }
    Ok(p)
}

/// 选课之后课表与学分进度都变了：把这两类缓存清掉，免得刷新还看到旧课。
pub fn drop_schedule_cache() {
    let d = cache_dir();
    let Ok(rd) = std::fs::read_dir(&d) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with("cache-schedule-") || name == "cache-plan-all.json" || name.starts_with("cache-progress-") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// 这一轮选课已选上的课：「选课结果」表（/xkgl/xsxkjgcx）。
pub async fn picked() -> Result<Vec<Vec<String>>, String> {
    let (st, body) = crate::sso::fetch_page(&format!("{BASE}/xkgl/xsxkjgcx")).await?;
    if st != 200 {
        return Err(format!("选课结果页返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    Ok(pick_rows(&body))
}

/// 选课结果表里可读的数据行：跳过表头、筛选下拉与「未查询到数据」这类占位行。
fn pick_rows(html: &str) -> Vec<Vec<String>> {
    head_rows(html)
        .into_iter()
        .filter(|c| c.len() >= 3)
        .filter(|c| !c.iter().any(|x| x.contains("未查询到数据")))
        .filter(|c| !c[0].contains("序号") && !c[0].contains("请选择") && !c[0].contains("--"))
        .filter(|c| c.iter().filter(|x| !x.is_empty()).count() >= 2)
        .collect()
}

fn plan_cache() -> Option<Cached<Plan>> {
    let c: Cached<Plan> = read_cached("plan", "all")?;
    if c.data.items.is_empty() {
        return None;
    }
    Some(cached_of(c.data, c.cached_at))
}

fn profile_cache() -> Option<Cached<Vec<Kv>>> {
    let c: Cached<Vec<Kv>> = read_cached("profile", "all")?;
    if c.data.is_empty() {
        return None;
    }
    Some(cached_of(c.data, c.cached_at))
}

// ---------- 本地缓存（夜间维护 / 断网时还能看课表） ----------
// 只缓存课表与教学进度这两类"读多写少"的结果；成绩、考试这类必须准的不缓存。

/// 缓存目录：正常走 paths 的统一定位，测试用 GZHMUBOX_CONFIG_DIR 换个地方。
fn cache_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("GZHMUBOX_CONFIG_DIR") {
        return std::path::PathBuf::from(d);
    }
    crate::paths::data_dir()
}

fn cache_path(kind: &str, term: &str) -> std::path::PathBuf {
    let d = cache_dir();
    let _ = std::fs::create_dir_all(&d);
    d.join(format!("cache-{kind}-{term}.json"))
}

fn read_cache<T: for<'de> serde::Deserialize<'de>>(kind: &str, term: &str) -> Option<T> {
    std::fs::read_to_string(cache_path(kind, term))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

/// 带版本的缓存读：版本不符就当没有（旧解析结果不能再拿来渲染）。
pub(super) fn read_cached<T: for<'de> serde::Deserialize<'de>>(kind: &str, term: &str) -> Option<Cached<T>> {
    let c: Cached<T> = read_cache(kind, term)?;
    if c.v != CACHE_VERSION {
        return None;
    }
    Some(c)
}

pub(super) fn write_cache<T: serde::Serialize>(kind: &str, term: &str, v: &T) {
    if let Ok(text) = serde_json::to_string(v) {
        let _ = std::fs::write(cache_path(kind, term), text);
    }
}

fn now_stamp() -> String {
    chrono::Local::now().format("%m-%d %H:%M").to_string()
}

pub fn parse_theory(html: &str) -> Vec<TheoryCell> {
    let mut out = Vec::new();
    let Some(i) = html.find("id=\"timetable\"").or_else(|| html.find("id='timetable'")) else {
        return out;
    };
    let tail = &html[i..];
    let end = tail.find("</table>").unwrap_or(tail.len());
    let table = &tail[..end];
    let mut rest = table;
    while let Some(j) = rest.find("<tr") {
        let t = &rest[j..];
        let Some(e) = t.find("</tr>") else { break };
        let row = &t[..e];
        rest = &t[e + 5..];
        let cells = row_cells(row);
        if cells.is_empty() || row.contains("星期一") {
            continue;
        }
        let (row_from, row_to) = periods_from_row_label(&cells[0].1);
        for (k, (is_th, inner)) in cells.iter().enumerate().skip(1) {
            if *is_th {
                continue;
            }
            let weekday = k as u8;
            if !(1..=7).contains(&weekday) {
                continue;
            }
            for cell in parse_theory_cell(inner, weekday, row_from, row_to) {
                out.push(cell);
            }
        }
    }
    out
}

/// 一格 td 里的所有课：可见的 kbcontent 块才有完整信息（教师、节次），
/// kbcontent1 是隐藏的重复副本，不解析。
fn parse_theory_cell(td: &str, weekday: u8, row_from: u8, row_to: u8) -> Vec<TheoryCell> {
    let mut out = Vec::new();
    let mut rest = td;
    while let Some(i) = rest.find("class=\"kbcontent\"") {
        let t = &rest[i + "class=\"kbcontent\"".len()..];
        let end = t.find("class=\"kbcontent\"").unwrap_or(t.len());
        let chunk = &t[..end];
        rest = &t[end..];
        for block in chunk.split("--------------------") {
            if !block.contains("周次") {
                continue;
            }
            if let Some(c) = theory_cell_from_block(block, weekday, row_from, row_to) {
                out.push(c);
            }
        }
        if rest.is_empty() {
            break;
        }
    }
    out
}

fn theory_cell_from_block(block: &str, weekday: u8, row_from: u8, row_to: u8) -> Option<TheoryCell> {
    let mut course = String::new();
    let mut class = String::new();
    let mut weeks = Vec::new();
    let mut periods = (0u8, 0u8);
    let mut place = String::new();
    let mut teacher = String::new();
    for (attrs, raw) in glyphs(block) {
        let title = attr_value(&attrs, "title");
        if title.contains("周次") {
            let text = cell_text(&raw);
            weeks = parse_weeks(&text);
            periods = parse_periods(&text);
        } else if title == "教室" {
            if place.is_empty() {
                place = cell_text(&raw);
            }
        } else if title == "教师" {
            if teacher.is_empty() {
                teacher = cell_text(&raw);
            }
        } else if title.is_empty() && course.is_empty() {
            let (n, c) = course_and_class(&raw);
            if !n.is_empty() {
                course = n;
                class = c;
            }
        }
    }
    if course.is_empty() || weeks.is_empty() {
        return None;
    }
    let (from, to) = if periods.0 > 0 { periods } else { (row_from, row_to) };
    Some(TheoryCell { course, class, weeks, weekday, period_from: from, period_to: to, place, teacher })
}

/// 课程名后面常跟 <br/>(24生技03)，拆成课程名与班级。
fn course_and_class(raw: &str) -> (String, String) {
    let mut parts = raw.splitn(2, "<br");
    let name = cell_text(parts.next().unwrap_or(""));
    // 从 "<br" 切开后剩下的是 "/>(24生技03)"，标签残余的 "/>" 要先剥掉
    let class = parts
        .next()
        .map(|r| {
            cell_text(r)
                .trim_matches(|c| matches!(c, '/' | '>' | '(' | ')' | '（' | '）' | ' '))
                .to_string()
        })
        .unwrap_or_default();
    (name, class)
}

/// 10(周)[01-02-03-04-05节] / 2,5-6(周) / 7(单周) → 周次列表。
pub fn parse_weeks(text: &str) -> Vec<u8> {
    let body = text.split('(').next().unwrap_or("").trim();
    let mut out = Vec::new();
    for part in body.split(',') {
        let p = part.trim();
        if let Some((a, b)) = p.split_once('-') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<u8>(), b.trim().parse::<u8>()) {
                for w in a..=b {
                    if (1..=30).contains(&w) {
                        out.push(w);
                    }
                }
            }
        } else if let Ok(w) = p.parse::<u8>() {
            if (1..=30).contains(&w) {
                out.push(w);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// …[01-02-03-04-05节] → (1, 5)；没有节次就返回 (0,0)，交给调用方回落。
pub fn parse_periods(text: &str) -> (u8, u8) {
    let Some(a) = text.find('[') else { return (0, 0) };
    let Some(b) = text[a..].find(']') else { return (0, 0) };
    let nums: Vec<u8> = text[a + 1..a + b]
        .split(|c: char| !c.is_ascii_digit())
        .filter(|x| !x.is_empty())
        .filter_map(|x| x.parse::<u8>().ok())
        .collect();
    match (nums.iter().min(), nums.iter().max()) {
        (Some(&mn), Some(&mx)) if mn >= 1 && mx <= 16 => (mn, mx),
        _ => (0, 0),
    }
}

/// 行首节次标签 第一二节 (01,02小节) 08:30-09:55 → (1, 2)，理论课表里绝大多数
/// 课程块自己带节次，只有缺节次时才用行的范围。
fn periods_from_row_label(label: &str) -> (u8, u8) {
    let Some(a) = label.find('(') else { return (0, 0) };
    let Some(b) = label[a..].find(')') else { return (0, 0) };
    let nums: Vec<u8> = label[a + 1..a + b]
        .split(|c: char| !c.is_ascii_digit())
        .filter(|x| !x.is_empty())
        .filter_map(|x| x.parse::<u8>().ok())
        .collect();
    match (nums.iter().min(), nums.iter().max()) {
        (Some(&mn), Some(&mx)) if mn >= 1 && mx <= 16 => (mn, mx),
        _ => (0, 0),
    }
}

/// 一行里的单元格（保留是 th 还是 td 以及原始 HTML）。
fn row_cells(row: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut rest = row;
    loop {
        let td = rest.find("<td");
        let th = rest.find("<th");
        let (is_th, start) = match (td, th) {
            (Some(a), Some(b)) if a < b => (false, a),
            (Some(_), Some(b)) => (true, b),
            (Some(a), None) => (false, a),
            (None, Some(b)) => (true, b),
            (None, None) => break,
        };
        let Some(open_end) = rest[start..].find('>') else { break };
        let tag_end = start + open_end + 1;
        let close = if is_th { "</th>" } else { "</td>" };
        let Some(ce) = rest[tag_end..].find(close) else { break };
        out.push((is_th, rest[tag_end..tag_end + ce].to_string()));
        rest = &rest[tag_end + ce + close.len()..];
    }
    out
}

/// 块里的 font 标签，返回（属性串，原始内容）。
fn glyphs(block: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = block;
    while let Some(i) = rest.find("<font") {
        let t = &rest[i..];
        let Some(be) = t.find('>') else { break };
        let Some(ce) = t[be..].find("</font>") else { break };
        out.push((t[..be].to_string(), t[be + 1..be + ce].to_string()));
        rest = &t[be + ce + "</font>".len()..];
    }
    out
}

fn attr_value(attrs: &str, name: &str) -> String {
    for q in ['\'', '"'] {
        let needle = format!("{name}={q}");
        if let Some(i) = attrs.find(&needle) {
            let s = &attrs[i + needle.len()..];
            if let Some(j) = s.find(q) {
                return s[..j].to_string();
            }
        }
    }
    String::new()
}

/// 学期理论课表：一次请求拿到整学期所有课程块（比逐门查教学进度快，也更全）。
pub async fn theory(term: &str) -> Result<Vec<TheoryCell>, String> {
    let url = format!("{BASE}/xskb/xskb_list.do?xnxq01id={term}");
    let (st, body) = crate::sso::fetch_page(&url).await?;
    if st != 200 {
        return Err(format!("学期理论课表返回 HTTP {st}"));
    }
    if body.contains("401 Forbidden") {
        // 2026-12-03 起这条路径直接回 401（其它 /jsxsd 页面照常 200），学校侧限制；
        // 单独给一句能看懂的错，别让它混成「解析不出上课安排」。
        return Err("学校拒绝了学期理论课表请求（401），先走本地缓存".into());
    }
    if body.contains("cas/login") || body.contains("统一身份认证") {
        return Err("会话已过期，请重新登录".into());
    }
    let cells = parse_theory(&body);
    if cells.is_empty() {
        return Err(format!("{term} 的学期理论课表没解析出上课安排"));
    }
    Ok(cells)
}

/// 第 1 周周一：从任意一条「有日期、有周次」的课次反推（教务页面只给周次，不给日期）。
fn week_monday(lessons: &[crate::ics::Lesson]) -> Option<chrono::NaiveDate> {
    use chrono::Datelike;
    for l in lessons {
        let Ok(d) = chrono::NaiveDate::parse_from_str(l.date.trim(), "%Y-%m-%d") else { continue };
        let Ok(w) = l.week.trim().parse::<i64>() else { continue };
        if !(1..=30).contains(&w) {
            continue;
        }
        let wd = d.weekday().num_days_from_monday() as i64 + 1;
        return Some(d - chrono::Duration::days((w - 1) * 7 + (wd - 1)));
    }
    None
}

fn lesson_weekday(l: &crate::ics::Lesson) -> u8 {
    use chrono::Datelike;
    chrono::NaiveDate::parse_from_str(l.date.trim(), "%Y-%m-%d")
        .map(|d| d.weekday().num_days_from_monday() as u8 + 1)
        .unwrap_or(0)
}

/// 整学期课表：以「学期理论课表」为主源（一次请求、整学期所有格子，含抗体工程综合实验
/// 这类教学进度查不到上课安排的课），日期从教学进度的任意一条有日期的课次反推。
///
/// 为什么不逐门查教学进度：同一接口连着查 17 次会被学校限流（回空列表甚至报错），
/// 慢且数据不全；理论课表一页就把整学期画全了，只是页面本身不给日期。
pub async fn schedule(term: &str) -> Result<Schedule, String> {
    if !session_ready() {
        let hit = read_cache::<Schedule>("schedule", term);
        if let Some(mut c) = hit {
            c.cached = true;
            return Ok(c);
        }
    }
    if !crate::sso::campus_direct() && !crate::sso::vpn_ready() {
        if let Some(mut c) = read_cache::<Schedule>("schedule", term) {
            c.cached = true;
            return Ok(c);
        }
    }
    // 理论课表被 401 挡掉时要逐门查教学进度，十一二秒是常态，别用 15 秒卡死。
    let live = match tokio::time::timeout(std::time::Duration::from_secs(30), schedule_live(term)).await {
        Ok(r) => r,
        Err(_) => Err("课表请求超时（教学进度接口慢，或校外 WebVPN 断了）".to_string()),
    };
    match live {
        Ok(mut s) if !s.slots.is_empty() => {
            // schedule_live 里从缓存兜回来的那份要保住「离线缓存」标记与抓取时间，
            // 不能再标成实时、也不该把缓存时间刷成现在。
            if !s.cached {
                s.cached_at = now_stamp();
                write_cache("schedule", term, &s);
            }
            Ok(s)
        }
        // 同上：空课表不覆盖缓存，也不当成"这学期没课"直接返回
        Ok(s) => match read_cache::<Schedule>("schedule", term) {
            Some(mut c) => { c.cached = true; Ok(c) }
            None => Ok(s),
        },
        Err(e) => match read_cache::<Schedule>("schedule", term) {
            Some(mut c) => { c.cached = true; Ok(c) }
            None => Err(e),
        },
    }
}

async fn schedule_live(term: &str) -> Result<Schedule, String> {
    let cells = match theory(term).await {
        Ok(v) => v,
        Err(e) => {
            // 理论课表读不到（页面改版/被关/401）先看有没有缓存：逐门问教学进度要
            // 17 门 × 200ms + 每门一次请求，两三分钟都回不来，界面就会一直停在「正在读取」。
            if let Some(mut c) = read_cache::<Schedule>("schedule", term) {
                c.cached = true;
                c.theory_error = Some(format!("学期理论课表没读到，用本地缓存：{e}"));
                return Ok(c);
            }
            // 没缓存才退回教学进度：课会少几门，但界面不至于空。
            let tt = timetable(term).await?;
            return Ok(schedule_from_progress(tt, Some(format!("学期理论课表没读到，已退回教学进度：{e}"))));
        }
    };
    let mon = anchor_monday(term).await;
    let mut groups: std::collections::BTreeMap<(String, u8, u8), Vec<TheoryCell>> = Default::default();
    for c in cells {
        for w in &c.weeks {
            groups
                .entry((c.course.clone(), *w, c.weekday))
                .or_default()
                .push(TheoryCell { weeks: vec![*w], ..c.clone() });
        }
    }
    let mut slots = Vec::new();
    let mut added = 0;
    for ((course, w, weekday), mut cells) in groups {
        // 同一门课在页面上会被画在它跨过的每一行里，节次串也可能被裁成
        // 08-12 / 10-13 之类；按 (课程, 周, 星期) 合并相交段，一格只留一个块。
        cells.sort_by_key(|c| (c.period_from, c.period_to));
        let mut spans: Vec<(u8, u8)> = Vec::new();
        for c in &cells {
            match spans.last_mut() {
                Some((_, to)) if c.period_from <= *to => {
                    if c.period_to > *to {
                        *to = c.period_to;
                    }
                }
                _ => spans.push((c.period_from, c.period_to)),
            }
        }
        for (from, to) in spans {
            let rep = cells
                .iter()
                .find(|c| c.period_from <= from && c.period_to >= to)
                .unwrap_or(&cells[0]);
            let date = mon
                .map(|m| m + chrono::Duration::days(((w as i64) - 1) * 7 + (weekday as i64) - 1))
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_default();
            slots.push(GridSlot {
                course: course.clone(),
                code: String::new(),
                date,
                weekday,
                period_from: from,
                period_to: to,
                week: w.to_string(),
                place: rep.place.clone(),
                teacher: rep.teacher.clone(),
                content: if rep.class.is_empty() { String::new() } else { format!("{}班", rep.class) },
            });
            added += 1;
        }
    }
    slots.sort_by(|a, b| {
        a.week.cmp(&b.week).then(a.weekday.cmp(&b.weekday)).then(a.period_from.cmp(&b.period_from))
    });
    Ok(Schedule { slots, failed: Vec::new(), theory: added, theory_error: None, cached: false, cached_at: String::new() })
}

/// 退回教学进度时的组装（每条明细本来就有日期，不需要再推）。
fn schedule_from_progress(tt: Timetable, note: Option<String>) -> Schedule {
    let slots: Vec<GridSlot> = tt
        .lessons
        .iter()
        .map(|l| GridSlot {
            course: l.course.clone(),
            code: l.code.clone(),
            date: l.date.clone(),
            weekday: lesson_weekday(l),
            period_from: l.period_from,
            period_to: l.period_to,
            week: l.week.clone(),
            place: l.place.clone(),
            teacher: l.teacher.clone(),
            content: l.content.clone(),
        })
        .collect();
    Schedule { slots, failed: tt.failed, theory: 0, theory_error: note, cached: false, cached_at: String::new() }
}

/// 第 1 周周一：教学进度页面里每行都带日期，随便取一门课的一两条就能反推。
/// 最多试 4 门，单门之间让 200ms，读不到就宁可没有日期也不要乱猜。
async fn anchor_monday(term: &str) -> Option<chrono::NaiveDate> {
    let p = progress(term).await.ok()?;
    for (i, c) in p.courses.iter().take(4).enumerate() {
        if i > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        let Ok(list) = slots(&c.tzdid).await else { continue };
        let lessons: Vec<crate::ics::Lesson> = list
            .into_iter()
            .map(|s| crate::ics::Lesson { date: s.date, week: s.week, ..Default::default() })
            .collect();
        if let Some(m) = week_monday(&lessons) {
            return Some(m);
        }
    }
    None
}

/// 整学期课次（导 `.ics` 用）：教学进度里每门课的每条上课安排。
pub struct Timetable {
    pub lessons: Vec<crate::ics::Lesson>,
    /// 上课安排没读到的课程名（不回空、不吞错，界面要能说出来缺了哪几门）
    pub failed: Vec<String>,
}

pub async fn timetable(term: &str) -> Result<Timetable, String> {
    let p = progress(term).await?;
    if p.courses.is_empty() {
        return Err(format!("{} 没有课表数据", term));
    }
    let mut lessons = Vec::new();
    let mut failed = Vec::new();
    let n = p.courses.len();
    for (i, c) in p.courses.iter().enumerate() {
        // 学校对「连续快速查同一接口」会回空列表，200ms 是实测出来的下限；
        // 单门回空先隔 300ms 补查一次，还是空才算这学期真没排固定时间。
        let mut got = slots(&c.tzdid).await;
        if matches!(&got, Ok(v) if v.is_empty()) {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            got = slots(&c.tzdid).await;
        }
        match got {
            Ok(list) => {
                for s in list {
                    lessons.push(crate::ics::Lesson {
                        course: c.name.clone(),
                        code: c.code.clone(),
                        date: s.date,
                        period_from: s.period_from,
                        period_to: s.period_to,
                        week: s.week,
                        place: s.place,
                        teacher: s.teacher,
                        content: s.content,
                    });
                }
            }
            Err(_) => failed.push(c.name.clone()),
        }
        if i + 1 < n {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    }
    Ok(Timetable { lessons, failed })
}

// ---------- 解析 ----------

pub(super) fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(semi) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let ent = &tail[1..semi];
        let rep = match ent {
            "nbsp" => Some(' '),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "middot" => Some('·'),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "times" => Some('×'),
            _ => {
                let num = if let Some(h) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                    u32::from_str_radix(h, 16).ok()
                } else if let Some(d) = ent.strip_prefix('#') {
                    d.parse::<u32>().ok()
                } else {
                    None
                };
                num.and_then(char::from_u32)
            }
        };
        match rep {
            Some(c) => out.push(c),
            None => {
                out.push('&');
                out.push_str(ent);
                out.push(';');
            }
        }
        rest = &tail[semi + 1..];
    }
    out.push_str(rest);
    out
}

pub(super) fn cell_text(raw: &str) -> String {
    // 去掉内联标签，保留文字（`<a>查看</a>` 之类）
    let mut out = String::new();
    let mut in_tag = false;
    for c in raw.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let t = decode(&out);
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 把页面里的 `<tr>` 拆成一行行单元格文本（`<td>` 与 `<th>` 一视同仁）。
pub(super) fn table_rows(html: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<tr") {
        let tail = &rest[i..];
        let Some(end) = tail.find("</tr>") else { break };
        let row = &tail[..end];
        let cells = split_cells(row);
        if !cells.is_empty() {
            rows.push(cells);
        }
        rest = &tail[end + 5..];
    }
    rows
}

/// 与 `table_rows` 相同，但把表头行（含 `<th>`）标出来。
fn head_rows(html: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<tr") {
        let tail = &rest[i..];
        let Some(end) = tail.find("</tr>") else { break };
        let row = &tail[..end];
        if !row.contains("<th") {
            let cells = split_cells(row);
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
        rest = &tail[end + 5..];
    }
    rows
}

pub(super) fn split_cells(row: &str) -> Vec<String> {
    split_cells_html(row).into_iter().map(|s| cell_text(&s)).collect()
}

/// 原样取出每格的内部标记（不剥标签）：选课结果里的上课时间、地点靠 `<br>` 分段，
/// 先剥成纯文本再分段会把「14-15」和「2双周」粘成一串。
pub(super) fn split_cells_html(row: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut rest = row;
    loop {
        // 找下一个 <td 或 <th
        let td = rest.find("<td");
        let th = rest.find("<th");
        let start = match (td, th) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => break,
        };
        let tail = &rest[start..];
        let Some(open_end) = tail.find('>') else { break };
        let after = &tail[open_end + 1..];
        // 取先出现的那个闭合标签：写成一前一后两个 or_else 会把 <th>标签</th><td>值</td>
        // 的「标签值」并成一格（曾经把「姓名」和「张三」拼成「姓名张三」）。
        let close = match (after.find("</td>"), after.find("</th>")) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let (raw, next) = match close {
            Some(c) => (&after[..c], &after[c + 5..]),
            None => (after, ""),
        };
        cells.push(raw.to_string());
        if next.is_empty() {
            break;
        }
        rest = next;
    }
    cells
}

fn attr_after<'a>(row: &'a str, needle: &str) -> Option<&'a str> {
    let i = row.find(needle)?;
    let after = &row[i + needle.len()..];
    let end = after.find('\'')?;
    Some(&after[..end])
}

fn nonempty(cells: &[String], idx: usize) -> String {
    cells.get(idx).cloned().unwrap_or_default()
}

/// 成绩表：序号｜开课学期｜课程编号｜课程名称｜成绩｜成绩标识｜学分｜总学时｜绩点｜补重学期｜考核方式｜考试性质
pub fn parse_grades(html: &str) -> Vec<Grade> {
    table_rows(html)
        .into_iter()
        .filter(|c| c.len() >= 5 && c[0].chars().all(|ch| ch.is_ascii_digit()) && !c[0].is_empty())
        .filter(|c| c.get(1).map(|t| t.contains('-')).unwrap_or(false))
        .map(|c| Grade {
            term: nonempty(&c, 1),
            code: nonempty(&c, 2),
            name: nonempty(&c, 3),
            score: nonempty(&c, 4),
            flag: nonempty(&c, 5),
            credit: nonempty(&c, 6),
            hours: nonempty(&c, 7),
            gpa: nonempty(&c, 8),
            retake_term: nonempty(&c, 9),
            exam_way: nonempty(&c, 10),
            exam_type: nonempty(&c, 11),
        })
        .collect()
}

/// 页面被甩回统一身份认证（教务用脚本跳转，不是 302）。
pub(super) fn kicked(html: &str) -> bool {
    // 校外 WebVPN 把过期的会话换成了 CAS 登录页，页面里不一定还有 cas/login，
    // 只有标题写着「统一身份认证-用户登录」——这也要当成会话已经没了。
    html.contains("cas/logout")
        || html.contains("cas/login")
        || html.contains("统一身份认证-用户登录")
        || html.contains("<title>统一身份认证")
}

/// 下拉里默认选中的那一项（`<option selected value="2026-2027-1">`）。
pub fn parse_selected_term(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(i) = rest.find("<option") {
        let tail = &rest[i..];
        let gt = tail.find('>')?;
        let tag = &tail[..gt];
        let after = &tail[gt + 1..];
        let end = after.find("</option>")?;
        if tag.contains("selected") {
            // 真实页面是 value="…"，单引号也认一下，省得测试与页面写法不一致时误判。
            let v = tag.split("value=").nth(1)?;
            let v = v.trim_start().trim_start_matches(['"', '\'']);
            let end = v.find(['"', '\''])?;
            if !v[..end].trim().is_empty() {
                return Some(v[..end].trim().to_string());
            }
        }
        rest = &after[end..];
    }
    None
}

/// 考试表：序号｜校区｜考试校区｜考试场次｜课程编号｜课程名称｜授课教师｜考试时间｜考场｜座位号｜准考证号｜备注｜操作
pub fn parse_exams(html: &str) -> Vec<Exam> {
    table_rows(html)
        .into_iter()
        .filter(|c| c.len() >= 8 && c[0].chars().all(|ch| ch.is_ascii_digit()) && !c[0].is_empty())
        .map(|c| Exam {
            campus: nonempty(&c, 1),
            exam_campus: nonempty(&c, 2),
            session: nonempty(&c, 3),
            code: nonempty(&c, 4),
            name: nonempty(&c, 5),
            teacher: nonempty(&c, 6),
            time: nonempty(&c, 7),
            room: nonempty(&c, 8),
            seat: nonempty(&c, 9),
            ticket_no: nonempty(&c, 10),
            note: nonempty(&c, 11),
        })
        .collect()
}

/// 学籍卡片：表里是「标签, 值」成对排列（有的行是一对，有的是两三对），
/// 空值单元格照样占位，所以按位置配对，不能把空串过滤掉。
/// 字段名收口：去掉首尾空白与结尾的冒号（页面里常写「学院:」），保留中间字符。
fn field_key(s: &str) -> String {
    let t = s.trim();
    let t = t.trim_end_matches([':', '：']);
    let t = t.trim();
    t.trim_start_matches('*').trim().to_string()
}
pub fn parse_profile(html: &str) -> Vec<Kv> {
    let mut out: Vec<Kv> = Vec::new();
    let mut tables: Vec<Vec<Vec<String>>> = Vec::new();
    for (start, end) in root_tables(html) {
        // 先把嵌套子表抽成占位符（有的页面确实嵌套），再按行处理
        let root = pull_inner(&html[start..end], &mut tables);
        let rows = table_cells(&root);
        let mut i = 0;
        while i < rows.len() {
            let row = &rows[i];
            if row.is_empty() {
                i += 1;
                continue;
            }
            let label_key = field_key(&row[0].text);
            let label = &row[0];
            // 学籍页的分块（主要家庭成员 / 学习简历 / 学籍异动 / 处分）是同一张表里
            // 用 rowspan 撑起来的：标签格跨 N 行，第一行剩下的是列头，后面 N-1 行是数据。
            if label.rowspan > 1 && !label_key.is_empty() {
                let head: Vec<String> = row[1..]
                    .iter()
                    .map(|c| c.text.clone())
                    .filter(|t| !t.is_empty())
                    .collect();
                let mut body: Vec<Vec<String>> = Vec::new();
                for k in 1..label.rowspan {
                    let Some(inner) = rows.get(i + k) else { break };
                    let vals: Vec<String> = inner.iter().map(|c| c.text.clone()).collect();
                    if vals.iter().any(|v| !v.is_empty()) {
                        body.push(vals);
                    }
                }
                out.push(Kv { k: label_key.clone(), v: String::new(), head, rows: body });
                i += label.rowspan;
                continue;
            }
            // 普通行：标签 / 值成对排列，一行可能有 1-3 对；空值也占位，别让后面的标签错位。
            let mut c = 0;
            while c + 1 < row.len() {
                let key = field_key(&row[c].text);
                let value = row[c + 1].text.clone();
                let ok_key = !key.is_empty() && key.chars().count() <= 16;
                if ok_key && !out.iter().any(|kv| kv.k == key) {
                    match marker_index(&value) {
                        Some(idx) => {
                            let t = &tables[idx];
                            let head = t.first().cloned().unwrap_or_default();
                            let body: Vec<Vec<String>> = t
                                .iter()
                                .skip(1)
                                .filter(|r| r.iter().any(|x| !x.trim().is_empty()))
                                .cloned()
                                .collect();
                            if !head.is_empty() || !body.is_empty() {
                                out.push(Kv { k: key, v: String::new(), head, rows: body });
                            }
                        }
                        None => out.push(Kv { k: key, v: value, head: Vec::new(), rows: Vec::new() }),
                    }
                }
                c += 2;
            }
            i += 1;
        }
    }
    out
}

struct Cell {
    text: String,
    rowspan: usize,
}

/// 按 tr 切行、按 td/th 切格，并把 rowspan 读出来（默认 1）。
fn table_cells(html: &str) -> Vec<Vec<Cell>> {
    let mut rows = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<tr") {
        let tail = &rest[i..];
        let Some(end) = tail.find("</tr>") else { break };
        let mut cells = Vec::new();
        let mut r = &tail[..end];
        loop {
            let td = r.find("<td");
            let th = r.find("<th");
            let start = match (td, th) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => break,
            };
            let t = &r[start..];
            let Some(open_end) = t.find('>') else { break };
            let attrs = &t[..open_end];
            let after = &t[open_end + 1..];
            let close = match (after.find("</td>"), after.find("</th>")) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let (raw, next) = match close {
                Some(c) => (&after[..c], &after[c + 5..]),
                None => (after, ""),
            };
            cells.push(Cell {
                text: cell_text(raw),
                rowspan: attr_num(attrs, "rowspan"),
            });
            if next.is_empty() {
                break;
            }
            r = next;
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
        rest = &tail[end + 5..];
    }
    rows
}

fn attr_num(attrs: &str, name: &str) -> usize {
    for quote in ['"', '\''] {
        let pat = format!("{name}={quote}");
        if let Some(i) = attrs.find(&pat) {
            let tail = &attrs[i + pat.len()..];
            let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<usize>() {
                return n.max(1);
            }
        }
    }
    1
}
/// 顶层（depth 1）每张表在页面里的字节区间。
fn root_tables(html: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < html.len() {
        let rest = &html[i..];
        if rest.starts_with("<table") {
            if depth == 0 {
                start = i;
            }
            depth += 1;
            i += 6;
        } else if rest.starts_with("</table") {
            if depth == 0 {
                i += 7;
                continue;
            }
            depth -= 1;
            match html[i..].find('>') {
                Some(k) => i += k + 1,
                None => break,
            }
            if depth == 0 {
                out.push((start, i));
            }
        } else {
            // 按 UTF-8 字符推进：有的页面一个汉字 3 字节，逐字节切会 panic
            i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        }
    }
    out
}

/// 把 root 内部嵌套的子表抽出来，替换成 [[Tn]] 占位符（root 自身保留）。
fn pull_inner(root: &str, tables: &mut Vec<Vec<Vec<String>>>) -> String {
    let mut doc = root.to_string();
    while let Some((s, e)) = innermost_nested(&doc) {
        let rows = table_rows(&doc[s..e]);
        let idx = tables.len();
        tables.push(rows);
        doc.replace_range(s..e, &format!("[[T{idx}]]"));
    }
    doc
}

/// 最内层、且不是根表（不从第 0 字节开始的那张）的表区间。
fn innermost_nested(s: &str) -> Option<(usize, usize)> {
    let mut stack: Vec<(usize, bool)> = Vec::new();
    let mut i = 0usize;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with("<table") {
            if let Some(top) = stack.last_mut() {
                top.1 = true; // 父表里有子表
            }
            stack.push((i, false));
            i += 6;
        } else if rest.starts_with("</table") {
            let (start, has_child) = stack.pop()?;
            let k = s[i..].find('>')?;
            let end = i + k + 1;
            if !has_child && start != 0 {
                return Some((start, end));
            }
            i = end;
        } else {
            // 按 UTF-8 字符推进：有的页面一个汉字 3 字节，逐字节切会 panic
            i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        }
    }
    None
}

fn marker_index(cell: &str) -> Option<usize> {
    let t = cell.trim();
    let body = t.strip_prefix("[[T")?.strip_suffix("]]")?;
    body.parse::<usize>().ok()
}

/// 教学进度列表页的学期下拉（跳过「--请选择--」这类占位项）。
pub fn parse_terms(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<option") {
        let tail = &rest[i..];
        let Some(gt) = tail.find('>') else { break };
        let after = &tail[gt + 1..];
        let Some(end) = after.find("</option>") else { break };
        let text = cell_text(&after[..end]);
        if text.contains('-')
            && text.chars().all(|c| c.is_ascii_digit() || c == '-')
            && text.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
            && !out.contains(&text)
        {
            out.push(text);
        }
        rest = &after[end + 9..];
    }
    out
}

/// 教学进度列表：序号｜课程编号｜课程名称｜上课人数｜总学时｜开课单位｜上课教师｜上课班级｜上课班级｜操作
pub fn parse_courses(html: &str) -> Vec<Course> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<tr") {
        let tail = &rest[i..];
        let Some(end) = tail.find("</tr>") else { break };
        let row = &tail[..end];
        let cells: Vec<String> = split_cells(row);
        if cells.len() >= 7
            && !cells[0].is_empty()
            && cells[0].chars().all(|c| c.is_ascii_digit())
        {
            out.push(Course {
                code: nonempty(&cells, 1),
                name: nonempty(&cells, 2),
                people: nonempty(&cells, 3),
                hours: nonempty(&cells, 4),
                unit: nonempty(&cells, 5),
                teachers: nonempty(&cells, 6),
                classes: nonempty(&cells, 7),
                // 校外 WebVPN 会把引号转成 &#39;，不先解码就永远抠不到 id。
                tzdid: attr_after(&decode(row), "loadShjhmx('").unwrap_or_default().to_string(),
            });
        }
        rest = &tail[end + 5..];
    }
    out
}

/// 课程明细：周次｜开课类型｜上课时间节次｜讲课节章及内容摘要｜学时｜教学方式｜辅助教具｜授课教师｜授课场地｜日期
pub fn parse_slots(html: &str) -> Vec<Slot> {
    let mut out = Vec::new();
    for c in table_rows(html) {
        if c.len() < 10 || c[0].is_empty() || !c[0].chars().all(|ch| ch.is_ascii_digit()) {
            continue;
        }
        let code = nonempty(&c, 2);
        let (weekday, from, to) = decode_period(&code);
        out.push(Slot {
            week: nonempty(&c, 0),
            kind: nonempty(&c, 1),
            code,
            weekday,
            period_from: from,
            period_to: to,
            content: nonempty(&c, 3),
            hours: nonempty(&c, 4),
            way: nonempty(&c, 5),
            tool: nonempty(&c, 6),
            teacher: nonempty(&c, 7),
            place: nonempty(&c, 8),
            date: nonempty(&c, 9),
        });
    }
    out
}

/// `11011` → 周一第 10-11 节；不是 5 位标准编码时全给 0。
pub fn decode_period(code: &str) -> (u8, u8, u8) {
    if code.len() != 5 || !code.chars().all(|c| c.is_ascii_digit()) {
        return (0, 0, 0);
    }
    let d = |i: usize| code.as_bytes()[i] as u8 - b'0';
    (d(0), d(1) * 10 + d(2), d(3) * 10 + d(4))
}

pub fn weekday_name(d: u8) -> &'static str {
    match d {
        1 => "周一",
        2 => "周二",
        3 => "周三",
        4 => "周四",
        5 => "周五",
        6 => "周六",
        7 => "周日",
        _ => "",
    }
}

#[cfg(test)]
mod personal_tests {
    use super::*;

    fn g(term: &str, score: &str, credit: &str, gpa: &str) -> Grade {
        Grade {
            term: term.into(),
            score: score.into(),
            credit: credit.into(),
            gpa: gpa.into(),
            ..Default::default()
        }
    }

    #[test]
    fn summary_from_header() {
        let html = r#"查询条件：全部 所修门数:72 所修总学分:134 平均学分绩点:2.94 平均成绩:80.94"#;
        let s = parse_summary(html);
        assert_eq!(s.count, 72);
        assert_eq!(s.credits, 134.0);
        assert_eq!(s.gpa, 2.94);
        assert_eq!(s.avg_score, 80.94);
    }

    #[test]
    fn fail_detection() {
        assert!(is_fail(&g("2025-2026-1", "55", "2", "0")));
        assert!(is_fail(&g("2025-2026-1", "缺考", "2", "0")));
        assert!(!is_fail(&g("2025-2026-1", "60", "2", "1")));
        assert!(!is_fail(&g("2025-2026-1", "优秀", "2", "4")));
    }

    #[test]
    fn zero_gpa_on_passed_course_is_treated_as_missing() {
        // 及格但绩点列是 0 → 学校没算，不参与加权
        let gs = vec![
            g("2025-2026-1", "90", "3", "4.0"),
            g("2025-2026-1", "73.9", "3.5", "0"),
        ];
        let t = term_stats(&gs);
        assert!((t[0].gpa_weighted - 4.0).abs() < 1e-9, "got {}", t[0].gpa_weighted);
        assert_eq!(t[0].gpa_missing, 1);
        // 挂科那门绩点 0 也不进分母（学校侧同样把它当「没算」），
        // 它只体现在 failed 上，不被当成真 0 拉低加权。
        let gs2 = vec![g("2025-2026-1", "55", "2", "0")];
        let t2 = term_stats(&gs2);
        assert!((t2[0].gpa_weighted - 0.0).abs() < 1e-9);
        assert_eq!(t2[0].gpa_missing, 0);
        assert_eq!(t2[0].failed, 1);
        assert_eq!(t2[0].count, 0);
        assert!((t2[0].credits - 0.0).abs() < 1e-9);
    }

    #[test]
    fn term_stats_ignores_courses_without_gpa_in_denominator() {
        // 一门没绩点的课不该把加权绩点拉低
        let gs = vec![
            g("2025-2026-1", "90", "3", "4.0"),
            Grade { term: "2025-2026-1".into(), score: "通过".into(), credit: "7".into(), gpa: String::new(), ..Default::default() },
        ];
        let t = term_stats(&gs);
        assert!((t[0].gpa_weighted - 4.0).abs() < 1e-9, "got {}", t[0].gpa_weighted);
        assert_eq!(t[0].credits, 10.0);
        assert_eq!(t[0].count, 2);
        assert_eq!(t[0].gpa_missing, 1);
    }

    #[test]
    fn term_stats_math() {
        let gs = vec![
            g("2025-2026-1", "90", "3", "4.0"),
            g("2025-2026-1", "80", "1", "3.0"),
            g("2025-2026-2", "55", "2", "0"),
        ];
        let t = term_stats(&gs);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].count, 2);
        assert_eq!(t[0].credits, 4.0);
        // 加权：(4.0*3 + 3.0*1)/4 = 3.75
        assert!((t[0].gpa_weighted - 3.75).abs() < 1e-9);
        assert!((t[0].gpa_mean - 3.5).abs() < 1e-9);
        // 平均成绩是学分加权：(90*3 + 80*1)/4 = 87.5
        assert!((t[0].avg_score - 87.5).abs() < 1e-9);
        assert_eq!(t[1].failed, 1);
        // 挂科的门不算「已通过」：门数/学分都不含它
        assert_eq!(t[1].count, 0);
        assert!((t[1].credits - 0.0).abs() < 1e-9);
    }

    #[test]
    fn summary_uses_passed_rule() {
        let gs = vec![
            g("2025-2026-1", "90", "3", "4.0"),
            g("2025-2026-1", "合格", "0.5", "3.5"),
            g("2025-2026-2", "47", "3", "0"),
            Grade { term: "2025-2026-2".into(), score: "不合格".into(), credit: "1".into(), gpa: "0".into(), ..Default::default() },
        ];
        let s = summarize(&gs);
        assert_eq!(s.count, 2);
        assert!((s.credits - 3.5).abs() < 1e-9);
        assert!((s.gpa - (4.0 * 3.0 + 3.5 * 0.5) / 3.5).abs() < 1e-9, "got {}", s.gpa);
        // 平均成绩只算百分制及格课
        assert!((s.avg_score - 90.0).abs() < 1e-9);
    }

    #[test]
    fn pass_detection() {
        assert!(is_pass(&g("2025-2026-1", "60", "2", "1")));
        assert!(is_pass(&g("2025-2026-1", "合格", "2", "3.5")));
        assert!(is_pass(&g("2025-2026-1", "优秀", "2", "4")));
        assert!(!is_pass(&g("2025-2026-1", "59", "2", "0")));
        assert!(!is_pass(&g("2025-2026-1", "不合格", "2", "0")));
        assert!(!is_pass(&g("2025-2026-1", "不及格", "2", "0")));
        assert!(!is_pass(&g("2025-2026-1", "缺考", "2", "0")));
    }

    #[test]
    fn stamp_from_header() {
        let html = r#"所修门数:72 所修总学分:134 平均学分绩点:2.94 平均成绩:80.94（绩点统计时间：2026-11-11 11:00:43）"#;
        assert_eq!(parse_stamp(html), "2026-11-11 11:00:43");
        assert_eq!(parse_stamp("没有这一行"), "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 登录路径依赖这两个串：CAS 的 service 必须是 http + 尾斜杠（换 https 票就废），
    /// 页面请求走 https。改它们之前先想清楚拿到的是不是同一张票。
    #[test]
    fn cas_service_and_base_are_pinned() {
        assert_eq!(SERVICE, "http://jwgl.gzhmu.edu.cn/jsxsd/");
        assert_eq!(BASE, "https://jwgl.gzhmu.edu.cn/jsxsd");
    }

    #[test]
    fn period_code() {
        assert_eq!(decode_period("11011"), (1, 10, 11));
        assert_eq!(decode_period("20304"), (2, 3, 4));
        assert_eq!(decode_period("51011"), (5, 10, 11));
        assert_eq!(decode_period("7010"), (0, 0, 0));
        assert_eq!(weekday_name(1), "周一");
        assert_eq!(weekday_name(7), "周日");
        assert_eq!(weekday_name(0), "");
    }

    #[test]
    fn grades() {
        let html = r#"<table><tr><th>序号</th><th>开课学期</th></tr>
<tr><td>1</td><td>2024-2025-1</td><td>0201011</td><td>中国近现代史纲要</td><td>81</td><td></td><td>3</td><td>48</td><td>3.1</td><td></td><td>闭卷笔试</td><td>正常考试</td></tr></table>"#;
        let g = parse_grades(html);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "中国近现代史纲要");
        assert_eq!(g[0].score, "81");
        assert_eq!(g[0].gpa, "3.1");
        assert_eq!(g[0].exam_way, "闭卷笔试");
    }

    #[test]
    fn profile_pairs() {
        let html = r#"<table><tr><td>姓名</td><td>李雷</td><td>性别</td><td>男</td></tr>
<tr><td>&nbsp;学院:&nbsp;</td><td>&nbsp;生命科学学院</td></tr></table>"#;
        let kv = parse_profile(html);
        assert!(kv.iter().any(|x| x.k == "姓名" && x.v == "李雷"));
        assert!(kv.iter().any(|x| x.k == "性别" && x.v == "男"));
        assert!(kv.iter().any(|x| x.k == "学院"));
        // 空值单元格旁边的标签不能被错配到下一个标签
        let html2 = r#"<table><tr><td>曾用名</td><td></td><td>拼音</td><td>Li</td></tr></table>"#;
        let kv2 = parse_profile(html2);
        assert_eq!(kv2.len(), 2);
        assert_eq!(kv2[0].k, "曾用名");
        assert_eq!(kv2[0].v, "");
        assert_eq!(kv2[1].v, "Li");
    }

    #[test]
    fn terms() {
        let html = r#"<select><option value="">--请选择--</option><option value="2025-2026-2" selected>2025-2026-2</option><option value="2024-2025-1">2024-2025-1</option></select>"#;
        assert_eq!(parse_terms(html), vec!["2025-2026-2", "2024-2025-1"]);
    }

    #[test]
    fn courses_and_slots() {
        let list = r#"<table><tr><td>1</td><td>997374</td><td>习概</td><td>91</td><td>48</td><td>思政</td><td>陈继雯</td><td>24生物技术[01-03]班</td><td></td><td><a onclick="javascript:loadShjhmx('202520262001370','202520262001370')">查看</a></td></tr></table>"#;
        let cs = parse_courses(list);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].name, "习概");
        assert_eq!(cs[0].tzdid, "202520262001370");

        let mx = r#"<table><tr><td>1</td><td>讲课学时</td><td>11011</td><td>第1讲</td><td>2</td><td>面授讲课</td><td>不需要</td><td>陈继雯</td><td>番禺A3-212</td><td>2026-03-09</td></tr></table>"#;
        let sl = parse_slots(mx);
        assert_eq!(sl.len(), 1);
        assert_eq!((sl[0].weekday, sl[0].period_from, sl[0].period_to), (1, 10, 11));
        assert_eq!(sl[0].place, "番禺A3-212");
    }

    #[test]
    fn vpn_escaped_course_id() {
        // 校外 WebVPN 把 onclick 里的引号转成了 &#39;，解析要先解码。
        let list = r#"<table><tr><td>2</td><td>9970128</td><td>发酵工程</td><td>32</td><td>24</td><td>生物技术系(生科)</td><td>陈萍,程实</td><td>24生物技术[01-03]班</td><td></td><td><a onclick="javascript:var vpn_return;eval(vpn_rewrite_js((function () { loadShjhmx(&#39;202620271004805&#39;,&#39;202620271004805&#39;) }).toString().slice(14, -2), 2));return vpn_return;">查看</a></td></tr></table>"#;
        let cs = parse_courses(list);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].name, "发酵工程");
        assert_eq!(cs[0].tzdid, "202620271004805");
    }

    #[test]
    fn term_guess_shape() {
        let t = current_term();
        assert_eq!(t.matches('-').count(), 2, "{t}");
        let tail = t.rsplit('-').next().unwrap();
        assert!(tail == "1" || tail == "2");
    }

    #[test]
    fn entities() {
        assert_eq!(cell_text("A&amp;B&nbsp;C"), "A&B C");
        assert_eq!(cell_text("&#x73;un"), "sun");
    }
}


#[cfg(test)]
mod theory_tests {
    use super::*;

    /// 照着真页面裁的一小块：表头一行、一行节次、td 里一个隐藏的 kbcontent1
    /// 和一个可见的 kbcontent（两门课，其中一门带班级后缀与五节连排）。
    const PAGE: &str = r#"<table border="1" id="timetable">
<tr><th>&nbsp;</th><th>星期一</th><th>星期二</th></tr>
<tr><th>第一二节&nbsp;<br>(01,02小节)<br/>08:30-09:55</th>
<td>
<div id="a-1-1" class="kbcontent1"><font>抗体工程综合实验<br/>(24生技03)</font><font title='周次(节次)'>10(周)</font><font title='教室'>番禺A2-217</font></div>
<div id="a-1-2" class="kbcontent" ><font>抗体工程综合实验<br/>(24生技03)</font><br/><font title='教师'>周于婷副教授</font><br/><font title='周次(节次)'>10(周)[01-02-03-04-05节]</font><br/><font title='教室'>番禺A2-217</font><br/>---------------------
<font>发酵工程</font><br/><font title='教师'>陈萍副教授</font><br/><font title='周次(节次)'>2,5-6(周)[01-02节]</font><br/><font title='教室'>自行安排</font><br/></div>
</td>
<td></td>
</tr>
</table>"#;

    #[test]
    fn theory_page_parses_cells() {
        let cells = parse_theory(PAGE);
        assert_eq!(cells.len(), 2, "{cells:?}");
        let a = &cells[0];
        assert_eq!(a.course, "抗体工程综合实验");
        assert_eq!(a.class, "24生技03");
        assert_eq!(a.weeks, vec![10]);
        assert_eq!(a.weekday, 1);
        assert_eq!((a.period_from, a.period_to), (1, 5));
        assert_eq!(a.place, "番禺A2-217");
        assert_eq!(a.teacher, "周于婷副教授");
        let b = &cells[1];
        assert_eq!(b.course, "发酵工程");
        assert_eq!(b.weeks, vec![2, 5, 6]);
        assert_eq!((b.period_from, b.period_to), (1, 2));
        assert_eq!(b.place, "自行安排");
    }

    #[test]
    fn weeks_and_periods() {
        assert_eq!(parse_weeks("8-9(周)"), vec![8, 9]);
        assert_eq!(parse_weeks("2,5-6(周)[01-02节]"), vec![2, 5, 6]);
        assert_eq!(parse_weeks("7(单周)"), vec![7]);
        assert_eq!(parse_weeks("1,3,8(周)"), vec![1, 3, 8]);
        assert_eq!(parse_periods("10(周)[01-02-03-04-05节]"), (1, 5));
        assert_eq!(parse_periods("10(周)"), (0, 0));
        assert_eq!(periods_from_row_label("第一二节 (01,02小节) 08:30-09:55"), (1, 2));
    }

    #[test]
    fn exam_row_and_terms() {
        // 行结构与真实页面一致：13 列，时间形如 2026-12-11 15:30~16:30
        let html = concat!(
            r##"<table><tr><th>序号</th><th>校区</th></tr>"##,
            "<tr><td>1</td><td>番禺校区</td><td>番禺校区</td><td>W14035</td><td>3630020001</td><td>生物信息学</td><td>戴建威</td><td>2026-12-11 15:30~16:30</td><td>番禺A3-202</td><td>12</td><td></td><td></td><td></td></tr>",
            "</table>"
        );
        let rows = parse_exams(html);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].campus, "番禺校区");
        assert_eq!(rows[0].name, "生物信息学");
        assert_eq!(rows[0].time, "2026-12-11 15:30~16:30");
        assert_eq!(rows[0].room, "番禺A3-202");
        assert_eq!(rows[0].seat, "12");
    }

    #[test]
    fn selected_term_from_query_page() {
        let html = concat!(
            "<select id='xnxqid' name='xnxqid'>",
            "<option value='2027-2028-1'>2027-2028-1</option>",
            "<option selected value='2026-2027-1'>2026-2027-1</option>",
            "<option value='2025-2026-2'>2025-2026-2</option>",
        );
        assert_eq!(parse_selected_term(html).as_deref(), Some("2026-2027-1"));
        assert!(parse_selected_term("<select></select>").is_none());
        // 同一个下拉就是考试页的学期列表：顺序按页面来，默认选中项也在里面
        assert_eq!(
            parse_terms(html),
            vec!["2027-2028-1", "2026-2027-1", "2025-2026-2"]
        );
    }

    #[test]
    fn kicked_page_is_not_an_empty_sheet() {
        assert!(kicked("<script>top.location.href='https://sso.gzhmu.edu.cn/cas/logout?service=x'</script>"));
        assert!(kicked("<script>window.location.href='https://sso.gzhmu.edu.cn/cas/login?service=x'</script>"));
        assert!(!kicked("<table></table>"));
        // WebVPN 版登录页（函数体为空、只有标题能认）
        assert!(kicked("<title>统一身份认证-用户登录</title>"));
    }

    #[test]
    fn monday_from_any_dated_lesson() {
        // 2026-09-07 是周一：第 1 周，第 12 周周三是 11-25
        let l = crate::ics::Lesson {
            date: "2026-11-25".into(),
            week: "12".into(),
            ..Default::default()
        };
        let mon = week_monday(&[l]).unwrap();
        assert_eq!(mon.format("%Y-%m-%d").to_string(), "2026-09-07");
    }

    #[test]
    fn profile_nested_tables_stay_tables() {
        // 学校的学籍页把家庭成员 / 学习简历 / 学籍异动 / 处分都塞成嵌套子表，
        // 以前把子表表头当外层字段，做出「出生年月 = 关系」这种错位。
        let html = r#"<html><body>
        <table class="form">
          <tr><th>姓名</th><td>张三</td><th>学号</th><td>2024111111</td></tr>
          <tr><th>学院</th><td>基础医学院</td><th>专业</th><td>生物技术</td></tr>
          <tr><th>主要家庭成员</th><td colspan="3">
            <table><tr><th>姓名</th><th>关系</th><th>出生年月</th></tr>
              <tr><td>张父</td><td>父亲</td><td>1975-03</td></tr>
              <tr><td>张母</td><td>母亲</td><td>1977-08</td></tr></table>
          </td></tr>
          <tr><th>学习简历(小学起)</th><td colspan="3">
            <table><tr><th>起止年月</th><th>就读学校</th><th>职位</th></tr>
              <tr><td>2012-2018</td><td>某某小学</td><td>学生</td></tr></table>
          </td></tr>
          <tr><th>处分情况</th><td colspan="3"><table><tr><th>处分名称</th><th>处分日期</th></tr></table></td></tr>
        </table></body></html>"#;
        let kvs = parse_profile(html);
        let get = |k: &str| kvs.iter().find(|kv| kv.k == k).cloned();
        assert_eq!(get("姓名").unwrap().v, "张三");
        assert_eq!(get("专业").unwrap().v, "生物技术");
        // 子表字段不能被抬成外层字段
        assert!(get("关系").is_none(), "关系 不该是外层字段: {:?}", kvs);
        assert!(get("出生年月").is_none());
        assert!(get("就读学校").is_none());
        let fam = get("主要家庭成员").unwrap();
        assert_eq!(fam.head, vec!["姓名", "关系", "出生年月"]);
        assert_eq!(fam.rows.len(), 2);
        assert_eq!(fam.rows[0], vec!["张父", "父亲", "1975-03"]);
        let edu = get("学习简历(小学起)").unwrap();
        assert_eq!(edu.head, vec!["起止年月", "就读学校", "职位"]);
        assert_eq!(edu.rows[0][1], "某某小学");
        // 只有表头没数据的子表也要留着，不能整项丢掉
        let pun = get("处分情况").unwrap();
        assert_eq!(pun.head, vec!["处分名称", "处分日期"]);
        assert!(pun.rows.is_empty());
    }

    #[test]
    fn offline_cache_roundtrip() {
        // 断网/维护时这个回落是界面唯一的数据来源：写进去要能读回来，并标成 cached。
        // 改的是进程级环境变量，跟 cred 的用例共用一个锁（crate::ENV_LOCK）。
        let _g = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("gzh-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        unsafe { std::env::set_var("GZHMUBOX_CONFIG_DIR", &d) };
        let stamp = "12-03 01:40".to_string();
        let g = Grade { term: "2026-2027-1".into(), name: "课程甲".into(), ..Default::default() };
        write_cache("grades", "all", &Cached { data: vec![g], cached: false, cached_at: stamp.clone(), v: CACHE_VERSION });
        let c = grades_cache().expect("成绩缓存应能读回");
        assert!(c.cached);
        assert_eq!(c.cached_at, stamp);
        assert_eq!(c.data[0].name, "课程甲");
        // 两份考试缓存要取最新那份
        write_cache("exams", "2025-2026-1", &Cached { data: ExamSheet::default(), cached: false, cached_at: "11-01 09:00".into(), v: CACHE_VERSION });
        write_cache("exams", "2026-2027-1", &Cached { data: ExamSheet::default(), cached: false, cached_at: "12-02 09:00".into(), v: CACHE_VERSION });
        assert_eq!(exams_latest().unwrap().cached_at, "12-02 09:00");
        // 指定学期只认自己那份：没有就是没有，不能拿别的学期顶上，
        // 否则界面上换了学期内容却不变。
        assert_eq!(exams_cache("2025-2026-1").unwrap().cached_at, "11-01 09:00");
        assert!(exams_cache("2099-2100-1").is_none());
        assert!(fallback_exams_cache("2099-2100-1").is_none());
        assert_eq!(exams_cache("").unwrap().cached_at, "12-02 09:00");
        let _ = std::fs::remove_dir_all(&d);
        unsafe { std::env::remove_var("GZHMUBOX_CONFIG_DIR") };
    }

    #[test]
    fn profile_rowspan_sections() {
        // 真实学籍页用的是同一张表 + rowspan 撑起来的分块（不是嵌套表）：
        // 标签格跨 N 行，第一行其余格子是列头，后面 N-1 行是数据。
        let html = r#"<html><body><table class="form">
          <tr><th>姓名</th><td>张三</td><th>学号</th><td>2024111111</td></tr>
          <tr><th>学院</th><td>基础医学院</td><th>专业</th><td>生物技术</td></tr>
          <tr><td rowspan="4">主要家庭成员</td><td>姓名</td><td>出生年月</td><td>关系</td><td>政治面貌</td><td colspan="3">工作单位</td><td>职务</td></tr>
          <tr><td></td><td></td><td></td><td></td><td colspan="3"></td><td></td></tr>
          <tr><td></td><td></td><td></td><td></td><td colspan="3"></td><td></td></tr>
          <tr><td></td><td></td><td></td><td></td><td colspan="3"></td><td></td></tr>
          <tr><td rowspan="3">学习简历(小学起)</td><td colspan="2">起止年月</td><td>就读学校</td><td>职位</td><td>证明人</td></tr>
          <tr><td>2012-2018</td><td></td><td>某某小学</td><td>学生</td><td>李老师</td></tr>
          <tr><td></td><td></td><td></td><td></td><td></td></tr>
          <tr><td rowspan="3">学籍异动情况</td><td>异动日期</td><td>异动类别</td><td>异动原因</td></tr>
          <tr><td>2026-08-25</td><td>特色分班</td><td>特色分班</td></tr>
          <tr><td></td><td></td><td></td></tr>
          <tr><td rowspan="2">处分情况</td><td>处分名称</td><td>处分原因</td><td>处分文号</td></tr>
          <tr><td></td><td></td><td></td></tr>
        </table></body></html>"#;
        let kvs = parse_profile(html);
        let get = |k: &str| kvs.iter().find(|kv| kv.k == k).cloned();
        assert_eq!(get("姓名").unwrap().v, "张三");
        assert_eq!(get("专业").unwrap().v, "生物技术");
        // 列头不能被当成外层字段
        for k in ["关系", "出生年月", "起止年月", "异动日期", "处分名称"] {
            assert!(get(k).is_none(), "{k} 不该是外层字段: {:?}", kvs);
        }
        let fam = get("主要家庭成员").expect("家庭成员分块");
        assert_eq!(fam.head, vec!["姓名", "出生年月", "关系", "政治面貌", "工作单位", "职务"]);
        assert!(fam.rows.is_empty(), "空行不占数据: {:?}", fam.rows);
        let cv = get("学习简历(小学起)").expect("学习简历分块");
        assert_eq!(cv.head, vec!["起止年月", "就读学校", "职位", "证明人"]);
        assert_eq!(cv.rows, vec![vec!["2012-2018".to_string(), String::new(), "某某小学".into(), "学生".into(), "李老师".into()]]);
        let mv = get("学籍异动情况").expect("学籍异动分块");
        assert_eq!(mv.head, vec!["异动日期", "异动类别", "异动原因"]);
        assert_eq!(mv.rows, vec![vec!["2026-08-25".to_string(), "特色分班".into(), "特色分班".into()]]);
        assert!(get("处分情况").unwrap().rows.is_empty());
    }

    #[test]
    fn plan_platforms() {
        // 培养方案的平台要求写在单元格里：「平台名 <br>(应修 X / 已修 Y)」；
        // 页面标签大小写混写，这里用大写的 TD 复现真实页面。
        let html = r#"<TABLE><TR><TH>课程体系</TD><TH>学分</TD></TR>
<TR><TD rowspan="3">集中实践平台 <br>(应修 33 / 已修 10)</TD><TD>997254</TD></TR>
<TR><TD>通识平台&nbsp;<br>(应修 41.5 / 已修 39.5)</TD><TD>x</TD></TR>
<TR><TD>专业平台 (应修 114 / 已修 65)</TD></TR>
<TR><TD>合计 (应修 188.5 / 已修 114.5)</TD></TR></TABLE>"#;
        let p = parse_plan(html);
        assert_eq!(p.items.len(), 3, "合计行不单独算一条: {:?}", p.items);
        assert_eq!(p.items[0].name, "集中实践平台");
        assert_eq!(p.items[0].required, 33.0);
        assert_eq!(p.items[1].required, 41.5);
        assert_eq!(p.items[2].done, 65.0);
        assert!((p.required - 188.5).abs() < 1e-9);
        assert!((p.done - 114.5).abs() < 1e-9);
    }

}
