//! 抢课：导入的课程表 + 学校的选课开放时段 → 到点自动提交。
//!
//! 做法刻意的窄：到点后每隔 `interval` 秒**重新读一次选课客户端**（只读），用课程编号
//! 认出目标课，再对它的 id 发**一次**选课请求；成功就停。换 id、课程没放出来、名额满都能
//! 自然覆盖，而不是靠猜 id 猛发。

use serde::{Deserialize, Serialize};

use crate::xk;

const FILE: &str = "xk-plan.json";
const MIN_INTERVAL: u64 = 3;
const MAX_INTERVAL: u64 = 600;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlanCourse {
    pub row: usize,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub teacher: String,
    #[serde(default)]
    pub credit: String,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub campus: String,
    #[serde(default)]
    pub dept: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Plan {
    pub term: String,
    pub source: String,
    pub imported_at: String,
    /// 导入那张表去掉表头后的全部课程，勾选状态按 (课程编号, 课程名称) 记。
    pub courses: Vec<PlanCourse>,
    #[serde(default)]
    pub targets: Vec<String>,
    /// 学校的选课时段（北京时间），约定写成 `2027-01-05 13:00-21:00`。
    #[serde(default)]
    pub windows: Vec<String>,
    /// 写进通知里的每日关闭时段，抢课循环遇到就停，等它结束再继续。
    #[serde(default)]
    pub blackouts: Vec<String>,
    /// 计划什么时候开始动手。空 = 用一个赶得上的开放时段。
    #[serde(default)]
    pub start: String,
    /// 轮询：开放时段里隔一会儿重读一次列表。默认关，只查一次。
    #[serde(default)]
    pub poll: bool,
    /// 两次轮询之间的秒数。
    #[serde(default)]
    pub interval: u64,
    /// 命中目标课就自动提交。关掉时只提示「可以选了」。
    #[serde(default)]
    pub auto_submit: bool,
    /// 上一轮选课页的 batchId 是否可以用（false = 重新打开客户端让服务端自己挑）。
    #[serde(default)]
    pub batch: String,
    /// 应用重启后自动接着跑：打开这一项就不用守着重启后再点一次「开始抢课」。
    #[serde(default)]
    pub auto_start: bool,
    pub running: bool,
    pub done: bool,
    pub last_msg: String,
    pub last_at: String,
    /// 依次尝试成功的记录：时间 + 课程。
    #[serde(default)]
    pub log: Vec<String>,
}

fn path() -> std::path::PathBuf {
    crate::paths::file(FILE)
}

pub fn load() -> Plan {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str::<Plan>(&t).ok())
        .map(sanitize)
        .unwrap_or_default()
}

pub fn save(p: &Plan) -> Result<(), String> {
    let text = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    let fp = path();
    let tmp = fp.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("写入计划失败：{e}"))?;
    std::fs::rename(&tmp, &fp).map_err(|e| format!("保存计划失败：{e}"))
}

/// 存计划时把上一轮的「已完成」清掉：改了目标或时段，上一次的结果就不再代表这一轮。
pub fn resume_edit(plan: Plan) -> Plan {
    edited(plan, &load())
}

fn edited(mut plan: Plan, old: &Plan) -> Plan {
    if plan.done
        && (plan.targets != old.targets
            || plan.windows != old.windows
            || plan.blackouts != old.blackouts)
    {
        plan.done = false;
    }
    plan
}

/// 手改过的计划也不能把循环拖成每秒一次：区间与轮次在这里兜一道。
fn sanitize(mut p: Plan) -> Plan {
    if p.interval < MIN_INTERVAL {
        p.interval = MIN_INTERVAL;
    }
    if p.interval > MAX_INTERVAL {
        p.interval = MAX_INTERVAL;
    }
    p.start = p.start.trim().to_string();
    p.windows.retain(|w| parse_window(w).is_some());
    p.blackouts.retain(|w| parse_blackout(w).is_some());
    p.targets.sort();
    p.targets.dedup();
    p
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub from: chrono::NaiveDateTime,
    pub to: chrono::NaiveDateTime,
}

/// 不给选的时段：一种是写明日期的区间，一种是每天都关的时间段（学校的夜间备份）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blackout {
    Dated(Span),
    Daily { from: (u32, u32), to: (u32, u32) },
}

impl Blackout {
    pub fn covers(&self, at: chrono::NaiveDateTime) -> bool {
        use chrono::Timelike;
        match self {
            Blackout::Dated(s) => at >= s.from && at < s.to,
            Blackout::Daily { from, to } => {
                let t = (at.hour(), at.minute());
                if from <= to {
                    t >= *from && t < *to
                } else {
                    t >= *from || t < *to
                }
            }
        }
    }

    /// 还要关多久（秒）：只在这一刻正被关着时给值。
    pub fn left_seconds(&self, at: chrono::NaiveDateTime) -> Option<i64> {
        use chrono::Timelike;
        match self {
            Blackout::Dated(s) => {
                if at >= s.from && at < s.to {
                    Some((s.to - at).num_seconds())
                } else {
                    None
                }
            }
            Blackout::Daily { to, .. } => {
                if !self.covers(at) {
                    return None;
                }
                let mut day = at.date();
                if (*to) <= (at.hour(), at.minute()) {
                    day = day.succ_opt()?;
                }
                let end = day.and_hms_opt(to.0, to.1, 0)?;
                Some((end - at).num_seconds().max(1))
            }
        }
    }
}

/// `2027-01-05 13:00-21:00`、`1月5日 13:00-21:00`、`2027-01-05 13:00 ~ 2027-01-05 21:00`。
/// 只写月日时用今年补年；结束不晚于开始就是写坏了，返回 None。
pub fn parse_window(s: &str) -> Option<Span> {
    let t = normalize(s);
    // 两端各写日期：2026-12-07 13:00 ~ 2026-12-08 21:00。
    if let Some((l, r)) = t.split_once('~') {
        let from = parse_point(l.trim())?;
        let to = parse_point_or_time(r.trim(), from.date())?;
        return span_of(from, to);
    }
    let (day, rest) = split_day(&t, default_year())?;
    let (h1, m1, h2, m2) = split_times(&rest)?;
    span_of(day.and_hms_opt(h1, m1, 0)?, day.and_hms_opt(h2, m2, 0)?)
}

fn span_of(from: chrono::NaiveDateTime, to: chrono::NaiveDateTime) -> Option<Span> {
    if to <= from {
        return None;
    }
    Some(Span { from, to })
}

/// 一个时间点：带日期的 2026-12-07 13:00、1月5日 13:00、12-07 13:00。
fn parse_point(s: &str) -> Option<chrono::NaiveDateTime> {
    let (day, rest) = split_day(s, default_year())?;
    let (h, m) = first_hm(&rest)?;
    day.and_hms_opt(h, m, 0)
}

/// 右端可以省掉日期：只写 12:00 就落在左端那一天。
fn parse_point_or_time(s: &str, base: chrono::NaiveDate) -> Option<chrono::NaiveDateTime> {
    if let Some(p) = parse_point(s) {
        return Some(p);
    }
    let (h, m) = first_hm(s)?;
    base.and_hms_opt(h, m, 0)
}

/// 分隔符统一：全角波浪与破折号、「至」「到」都当区间连接，全角冒号当冒号。
fn normalize(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c {
            '～' => '~',
            '－' | '—' | '至' | '到' => '-',
            '：' => ':',
            c => c,
        })
        .collect()
}

fn default_year() -> i32 {
    use chrono::Datelike;
    chrono::Local::now().year()
}

fn digits(s: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(cur.parse().unwrap_or(0));
            cur.clear();
        }
    }
    if !cur.is_empty() {
        out.push(cur.parse().unwrap_or(0));
    }
    out
}

const DAY: &str = "日";

/// 拆出日期与后面剩下的时刻部分：认 `2027-01-05`、`2027/1/5`、`1月5日`、`01-05`。
fn split_day(t: &str, def_year: i32) -> Option<(chrono::NaiveDate, String)> {
    let t = t.trim();
    let date = chrono::NaiveDate::from_ymd_opt;
    let md = |m: u64, d: u64, rest: &str| -> Option<(chrono::NaiveDate, String)> {
        Some((date(def_year, m as u32, d as u32)?, rest.to_string()))
    };
    if let Some(i) = t.find(DAY) {
        let nums = digits(&t[..i]);
        let rest = &t[i + DAY.len()..];
        return match nums.as_slice() {
            [y, m, d] => Some((date(*y as i32, *m as u32, *d as u32)?, rest.to_string())),
            [m, d] => md(*m, *d, rest),
            _ => None,
        };
    }
    let sep_end = t.find(|c: char| c == ' ' || c == 'T').unwrap_or(t.len());
    let token = &t[..sep_end];
    let parts: Vec<&str> = token.split(|c: char| c == '-' || c == '/' || c == '.').collect();
    let rest = t[sep_end..].trim_start_matches(' ');
    match parts.as_slice() {
        [y, m, d] if y.len() == 4 => Some((date(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)?, rest.to_string())),
        [m, d] => md(m.parse().ok()?, d.parse().ok()?, rest),
        _ => None,
    }
}

/// 时刻部分：`13:00-21:00`、`13:00 ~ 2027-01-05 21:00`、`13:00 至 21:00`。
fn split_times(rest: &str) -> Option<(u32, u32, u32, u32)> {
    match times_in(rest).as_slice() {
        [(h1, m1), (h2, m2), ..] => Some((*h1, *m1, *h2, *m2)),
        _ => None,
    }
}

/// 一段文字里所有 hh:mm。日期里的数字不带冒号，不会被当成时刻。
fn times_in(s: &str) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut buf = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() || c == ':' {
            buf.push(c);
        } else {
            if buf.contains(':') {
                if let Some(t) = parse_hm(&buf) {
                    out.push(t);
                }
            }
            buf.clear();
        }
    }
    if buf.contains(':') {
        if let Some(t) = parse_hm(&buf) {
            out.push(t);
        }
    }
    out
}

fn first_hm(s: &str) -> Option<(u32, u32)> {
    times_in(s).first().copied()
}

fn parse_hm(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.split_once(':')?;
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.chars().take(2).collect::<String>().parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some((h, m))
}
// 开放时段与抢课节拍

/// 候选开放时段：用户填的 + 导入课程表时从通知里抓到的时间，按开始排序去重。
pub fn spans(p: &Plan) -> Vec<Span> {
    let mut v: Vec<Span> = p.windows.iter().filter_map(|w| parse_window(w)).collect();
    v.sort_by_key(|s| s.from);
    v.dedup_by(|a, b| a.from == b.from);
    v
}

fn blackouts(p: &Plan) -> Vec<Blackout> {
    p.blackouts.iter().filter_map(|w| parse_blackout(w)).collect()
}
/// 现在能不能提交：在某个开放时段内，又不在任何关闭时段内。
pub fn open_now(p: &Plan, at: chrono::NaiveDateTime) -> Option<Span> {
    if blackouts(p).iter().any(|b| b.covers(at)) {
        return None;
    }
    spans(p).into_iter().find(|s| at >= s.from && at < s.to)
}

/// 计划怎么走：现在（或指定时刻）该做什么，给界面显示倒计时用。
pub fn plan_now(p: &Plan, at: chrono::NaiveDateTime) -> (Span, chrono::Duration) {
    // 1) 计划开始时刻：它之后第一个赶得上的开放时段
    let start = parse_window(&p.start).map(|s| s.from);
    let list = spans(p);
    let pick = match start {
        Some(t) => list.iter().find(|s| s.to > t).copied(),
        None => open_now(p, at).or_else(|| list.iter().find(|s| s.to > at).copied()),
    };
    let Some(span) = pick else {
        return (Span { from: at, to: at }, chrono::Duration::zero());
    };
    let target = start.unwrap_or(span.from).max(span.from);
    let go = if at < target { target } else { at };
    (span, go - at)
}

/// 到点没有可轮询的，返回原因。
pub fn reachable() -> Result<(), String> {
    if !crate::edu::session_ready() {
        return Err("还没登录教务".into());
    }
    if !crate::sso::campus_direct() && !crate::sso::vpn_ready() {
        return Err("校内直连和学校 WebVPN 都不可用：抢课要实时连教务".into());
    }
    Ok(())
}
// 抢课循环

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Attempt {
    pub at: String,
    pub batch: String,
    pub ok: bool,
    pub msg: String,
}

/// 开着的一轮抢课：同一时刻只许一个。
pub static RUNNING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// 界面上的「停止」：循环每秒看一次，按下去就能立刻收工。
static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn stop() {
    STOP.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn stamp() -> String {
    chrono::Local::now().format("%m-%d %H:%M:%S").to_string()
}

pub fn is_running() -> bool {
    RUNNING.lock().map(|g| g.is_some()).unwrap_or(false)
}

/// 触发一次：真的读一次选课列表，对还没选上的目标课各提交一次。
pub async fn attempt_once() -> Result<Vec<Attempt>, String> {
    tick(load().auto_submit).await
}

/// 只读一轮：刷一次列表，认目标课。`submit` 为假时不提交，只报告命中。
pub async fn tick(submit_wanted: bool) -> Result<Vec<Attempt>, String> {
    let mut p = load();
    let wanted: Vec<PlanCourse> = p
        .courses
        .iter()
        .filter(|c| p.targets.iter().any(|t| key(t) == key_course(c)))
        .cloned()
        .collect();
    if wanted.is_empty() {
        return Err("还没有勾选目标课程".into());
    }
    reachable()?;
    // 抢课要在全量列表里认课，size = 0 表示不分页。
    let list = xk::list(&p.batch, xk::SheetQuery { size: 0, ..Default::default() }, true).await?;
    let sheet = list.data;
    if !sheet.ready {
        return Err(if sheet.note.is_empty() {
            "这一轮选课还没开放，或者已经结束了".to_string()
        } else {
            sheet.note
        });
    }
    if !sheet.batch.is_empty() {
        p.batch = sheet.batch.clone();
    }
    let mut out = Vec::new();
    for c in &wanted {
        let at = stamp();
        if sheet.chosen.iter().any(|id| {
            sheet.items.iter().any(|it| &it.id == id && matches(&it.code, &it.name, c))
        }) {
            out.push(Attempt { at, batch: sheet.batch.clone(), ok: true, msg: format!("{} 已经选上", c.name) });
            continue;
        }
        // 同名课程可能开了好几个班：优先授课教师对得上的那个。
        let hit = sheet
            .items
            .iter()
            .find(|it| matches(&it.code, &it.name, c) && (c.teacher.is_empty() || it.teacher.contains(c.teacher.trim()) || c.teacher.contains(it.teacher.trim())))
            .or_else(|| sheet.items.iter().find(|it| matches(&it.code, &it.name, c)));
        let Some(it) = hit else {
            out.push(Attempt { at, batch: sheet.batch.clone(), ok: false, msg: format!("{} 这一轮没放出来", c.name) });
            continue;
        };
        if it.id.is_empty() {
            out.push(Attempt { at, batch: sheet.batch.clone(), ok: false, msg: format!("{} 页面没给课程 id", c.name) });
            continue;
        }
        if !submit_wanted {
            out.push(Attempt { at, batch: sheet.batch.clone(), ok: false, msg: format!("{} 已放出，可以选了（自动提交没开）", c.name) });
            continue;
        }
        let msg = xk::submit(&sheet.batch, &[it.id.clone()], true).await.unwrap_or_else(|e| format!("提交失败：{e}"));
        let ok = msg.contains("成功") || msg.contains("已经选上");
        out.push(Attempt { at, batch: sheet.batch.clone(), ok, msg: format!("{}：{msg}", c.name) });
    }
    // 结果落盘放在最后：中途报错不会把半截状态写回去。
    let mut latest = load();
    latest.batch = p.batch.clone();
    for a in &out {
        latest.last_msg = a.msg.clone();
        latest.last_at = a.at.clone();
        if a.ok {
            latest.log.push(format!("{} {}", a.at, a.msg));
        }
    }
    let _ = save(&latest);
    Ok(out)
}
fn key(s: &str) -> String {
    s.trim().to_uppercase()
}

fn key_course(c: &PlanCourse) -> String {
    if c.code.trim().is_empty() {
        key(&c.name)
    } else {
        key(&c.code)
    }
}

/// 认课：课程编号能对上就认；编号不同时只看名称（学校偶尔会换编号）。
fn matches(item_code: &str, item_name: &str, c: &PlanCourse) -> bool {
    if !c.code.trim().is_empty() && !item_code.trim().is_empty() {
        return key(item_code) == key(&c.code);
    }
    !c.name.trim().is_empty() && key(item_name) == key(&c.name)
}

fn all_done(p: &Plan) -> bool {
    p.targets.is_empty()
}

/// 导入的结果：哪张表、几门课、课程清单。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ImportPreview {
    pub sheet: String,
    pub source: String,
    pub total: usize,
    pub courses: Vec<PlanCourse>,
}

fn into_plan(c: &crate::xkusheet::SheetCourse) -> PlanCourse {
    PlanCourse {
        row: c.row,
        code: c.code.clone(),
        name: c.name.clone(),
        teacher: c.teacher.clone(),
        credit: c.credit.clone(),
        time: c.time.clone(),
        campus: c.campus.clone(),
        dept: c.dept.clone(),
    }
}

/// 读导入的课程表。多张表时取课程最多的那张（学校常把说明页放第一张）。
pub fn import_preview(bytes: &[u8], name: &str) -> Result<ImportPreview, String> {
    match crate::xkusheet::detect(bytes) {
        "xlsx" => {}
        "xls" => return Err("这是老式 .xls：用 Excel 或 WPS 另存为 .xlsx 再导入".into()),
        _ => return Err("这不像是 Excel 文件".into()),
    }
    let books = crate::xkusheet::read_workbook(bytes)?;
    let mut best: Option<(String, Vec<PlanCourse>)> = None;
    let mut last_err = String::from("表里找不到课程行");
    for (sheet, grid) in &books {
        match crate::xkusheet::parse_courses(grid, 0) {
            Ok(list) => {
                if list.is_empty() {
                    continue;
                }
                let better = best.as_ref().map_or(true, |(_, b)| list.len() > b.len());
                if better {
                    best = Some((sheet.clone(), list.iter().map(into_plan).collect()));
                }
            }
            Err(e) => last_err = e,
        }
    }
    let Some((sheet, courses)) = best else {
        return Err(last_err);
    };
    Ok(ImportPreview { sheet, source: name.to_string(), total: courses.len(), courses })
}

/// 通知正文里能认出的时段：开放窗口与每日关闭时段分开给。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct NoticeTimes {
    pub windows: Vec<String>,
    pub blackouts: Vec<String>,
}

pub fn notice_times(text: &str) -> NoticeTimes {
    let mut out = NoticeTimes::default();
    for (w, closed) in notice_spans(text) {
        if closed {
            out.blackouts.push(w);
        } else {
            out.windows.push(w);
        }
    }
    out
}

/// 界面上「立即查一次」：只读一轮，不提交。
pub async fn peek() -> Result<Vec<Attempt>, String> {
    tick(false).await
}

/// 循环本体，界面上由一条 tokio 任务跑（见 app.rs 的 cmd_xk_plan_start）。
///
/// 节拍：没到开放时段时睡到开始；开放了就按 interval 轮询；每日关闭时段与窗口外一律停手。
/// 每条事件都通过 `notify` 交给界面，重开应用后从文件里恢复进度。
pub async fn run(notify: impl Fn(String) + Clone) {
    use std::sync::atomic::Ordering;
    STOP.store(false, Ordering::Relaxed);
    let mut fails = 0u32;
    let mut beat = std::time::Instant::now();
    loop {
        if STOP.load(Ordering::Relaxed) {
            notify("已停止".into());
            break;
        }
        let mut p = load();
        if !p.running {
            break;
        }
        let now = chrono::Local::now().naive_local();
        if all_done(&p) {
            p.running = false;
            p.done = true;
            p.last_msg = "目标课程都已选上，抢课结束".into();
            p.last_at = stamp();
            let _ = save(&p);
            notify(format!("{}：全部完成", p.last_msg));
            break;
        }
        let (span, wait) = plan_now(&p, now);
        if wait > chrono::Duration::seconds(0) {
            let secs = wait.num_seconds().max(1) as u64;
            notify(format!("{} 秒后开始（{} ~ {}）", secs, span.from.format("%m-%d %H:%M"), span.to.format("%m-%d %H:%M")));
            sleep_until(secs.min(60)).await;
            continue;
        }
        match open_now(&p, now) {
            None => {
                // 不在任何时段里：等下一个窗口或关闭时段结束。
                let next = spans(&p).into_iter().find(|s| s.from > now).map(|s| (s.from - now).num_seconds());
                let resume = blackouts(&p).iter().filter_map(|b| b.left_seconds(now)).min();
                let wait = match (next, resume) {
                    (Some(a), Some(b)) => a.min(b),
                    (Some(a), None) => a,
                    (None, Some(b)) => b,
                    (None, None) => 300,
                };
                let secs = wait.clamp(1, 3600) as u64;
                notify(format!("当前不在选课开放时段内，{} 秒后再看", secs));
                sleep_until(secs).await;
                continue;
            }
            Some(_) => {}
        }
        if beat.elapsed() >= std::time::Duration::from_secs(900) {
            beat = std::time::Instant::now();
            // 用 TGC 隔一会儿续一次：CAS 票只要没过期，续期不需要验证码。
            match crate::sso::establish_service(crate::edu::SERVICE).await {
                Ok(()) => {}
                Err(e) => notify(format!("会话续期没成功：{e}（不影响已登录的这轮，继续）")),
            }
        }
        if let Err(e) = reachable() {
            notify(format!("{e}（继续重试）"));
            if !p.poll {
                let mut q = load();
                q.running = false;
                q.last_at = stamp();
                q.last_msg = e.clone();
                let _ = save(&q);
                break;
            }
            sleep_until(p.interval.max(MIN_INTERVAL)).await;
            continue;
        }
        let submit = load().auto_submit;
        match tick(submit).await {
            Ok(list) => {
                fails = 0;
                for a in &list {
                    notify(format!("{} {}", a.at, a.msg));
                }
                if list.iter().all(|a| a.ok) {
                    let mut p = load();
                    p.running = false;
                    p.done = true;
                    p.last_msg = format!("全部选上（{}）", list.iter().map(|a| a.msg.clone()).collect::<Vec<_>>().join("；"));
                    p.last_at = stamp();
                    let _ = save(&p);
                    notify(p.last_msg.clone());
                    break;
                }
            }
            Err(e) => {
                fails += 1;
                notify(format!("本轮没成：{e}"));
                // 登录态没了就别硬刷：多打只会触发学校的频繁登录检测，只能本人重登（要验证码）。
                if e.contains("会话已失效") || e.contains("还没登录") || e.contains("重新登录") {
                    let mut q = load();
                    q.running = false;
                    q.last_at = stamp();
                    q.last_msg = format!("教务会话过期，需要你本人重新登录一次（验证码只有你能填）：{e}");
                    let _ = save(&q);
                    notify(q.last_msg.clone());
                    break;
                }
                // 连续失败就放慢性下，避免学校侧限流时越打越密。
                if fails >= 3 {
                    let mut p = load();
                    p.interval = (p.interval.max(MIN_INTERVAL) * 2).min(600);
                    let _ = save(&p);
                    notify(format!("连续 {} 轮没成，节拍放到 {} 秒", fails, p.interval));
                }
            }
        }
        let next = load();
        if !next.poll {
            // 只查一轮：本轮结束就收工，用户看到日志再决定要不要开轮询。
            let mut p = load();
            p.running = false;
            p.last_at = stamp();
            p.last_msg = "本轮已结束（轮询没开）".into();
            let _ = save(&p);
            notify(p.last_msg.clone());
            break;
        }
        sleep_until(next.interval.max(MIN_INTERVAL)).await;
    }
    if let Ok(mut g) = RUNNING.lock() {
        *g = None;
    }
}

async fn sleep_until(secs: u64) {
    use std::sync::atomic::Ordering;
    // 分 1 秒一跳，按停止标志能马上退出。
    for _ in 0..secs {
        if STOP.load(Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}
/// 从教务处通知正文里抓「月日 + 时刻区间」，并标出其中是关停的（关闭 / 维护 / 备份）。
pub fn parse_notice(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<String> = Vec::new();
    scan(&chars, 0, &mut out);
    out
}

fn scan(chars: &[char], from: usize, out: &mut Vec<String>) {
    let mut i = from;
    while i < chars.len() {
        // 「每天 21:00-次日 9:00」这种无日期的区间：当天可用。
        if i == from {
            if let Some((a, b, _, _)) = read_range(chars, i) {
                let y = default_year();
                let today = chrono::Local::now().date_naive();
                let w = day_window(y, chrono::Datelike::month(&today), chrono::Datelike::day(&today), a, b);
                if !out.contains(&w) {
                    out.push(w);
                }
            }
        }
        // 1) 月日：1月5日 / 12月07日
        let (month, day, after_day) = match read_month_day(chars, i) {
            Some(v) => v,
            None => {
                i += 1;
                continue;
            }
        };
        // 2) 紧跟的时刻区间（read_range 自己跳空格）。
        match read_range(chars, after_day) {
            Some((a, b, end, inner)) => {
                let y = year_of(chars, i);
                // 12月7日13:00 -12月8日21:00：结束日写在后面时以它为准
                let (em, ed) = inner.or_else(|| end_day(chars, end)).unwrap_or((month, day));
                let w = raw_window(y, month, day, em, ed, a, b);
                if !out.contains(&w) {
                    out.push(w);
                }
                i = end;
                continue;
            }
            None => {}
        }
        i = after_day.max(i + 1);
    }
}

fn day_window(y: i32, m: u32, d: u32, a: (u32, u32), b: (u32, u32)) -> String {
    raw_window(y, m, d, m, d, a, b)
}

/// 统一写成两端都带日期的形式，解析回来不会有歧义。
fn raw_window(y: i32, m: u32, d: u32, em: u32, ed: u32, a: (u32, u32), b: (u32, u32)) -> String {
    let start = chrono::NaiveDate::from_ymd_opt(y, m, d)
        .unwrap_or_else(|| chrono::Local::now().date_naive());
    let mut end = chrono::NaiveDate::from_ymd_opt(y, em, ed).unwrap_or(start);
    if end < start {
        end = chrono::NaiveDate::from_ymd_opt(y + 1, em, ed).unwrap_or(start);
    }
    if end == start && (b.0, b.1) <= (a.0, a.1) {
        end = start.succ_opt().unwrap_or(start);
    }
    format!(
        "{} {:02}:{:02} ~ {} {:02}:{:02}",
        start.format("%Y-%m-%d"),
        a.0,
        a.1,
        end.format("%Y-%m-%d"),
        b.0,
        b.1
    )
}

/// 区间后面的「-12月8日」或「~12/8」：返回结束日（月, 日）。
fn end_day(chars: &[char], from: usize) -> Option<(u32, u32)> {
    let mut i = skip_spaces(chars, from);
    let c = *chars.get(i)?;
    if c == '-' || c == '~' || c == '至' || c == '到' || c == '－' || c == '—' {
        i += 1;
    } else {
        return None;
    }
    i = skip_spaces(chars, i);
    let (m, d, _) = read_month_day(chars, i)?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((m, d))
}

/// 「2026年12月4日」这种写法里的年；没有就用今年。
fn year_of(chars: &[char], at: usize) -> i32 {
    if chars.get(at.wrapping_sub(1)) == Some(&'年') {
        let mut back = at - 1;
        let mut y = String::new();
        while back > 0 {
            let c = chars[back - 1];
            if c.is_ascii_digit() && y.len() < 4 {
                y.insert(0, c);
                back -= 1;
            } else {
                break;
            }
        }
        if y.len() == 4 {
            if let Ok(v) = y.parse::<i32>() {
                return v;
            }
        }
    }
    default_year()
}

fn read_num(chars: &[char], from: usize) -> Option<(u32, usize)> {
    let mut n = 0u32;
    let mut i = from;
    let mut got = false;
    while i < chars.len() && chars[i].is_ascii_digit() && i - from < 2 {
        n = n * 10 + (chars[i] as u32 - '0' as u32);
        i += 1;
        got = true;
    }
    if got {
        Some((n, i))
    } else {
        None
    }
}

fn skip_spaces(chars: &[char], from: usize) -> usize {
    let mut i = from;
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

fn read_month_day(chars: &[char], i: usize) -> Option<(u32, u32, usize)> {
    let (m, j) = read_num(chars, i)?;
    let mut k = skip_spaces(chars, j);
    if chars.get(k) != Some(&'月') {
        return None;
    }
    k = skip_spaces(chars, k + 1);
    let (d, l) = read_num(chars, k)?;
    let n = skip_spaces(chars, l);
    if chars.get(n) != Some(&'日') {
        return None;
    }
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((m, d, n + 1))
}
/// `from` 前最近的非空格字符是不是冒号（「每天21:00」这种）。
fn after_colon(chars: &[char], from: usize) -> bool {
    let mut i = from;
    while i > 0 {
        i -= 1;
        match chars[i] {
            c if c.is_whitespace() => continue,
            c => return c == ':' || c == '：',
        }
    }
    false
}

fn read_hm(chars: &[char], from: usize) -> Option<(u32, u32, usize)> {
    let mut i = skip_spaces(chars, from);
    let (h, j) = read_num(chars, i)?;
    if chars.get(j) != Some(&':') {
        return None;
    }
    let (m, k) = read_num(chars, j + 1)?;
    if h > 23 || m > 59 {
        return None;
    }
    i = k;
    Some((h, m, i))
}

/// 日期之后找 `hh:mm` 分隔符 `hh:mm`。分隔符认 `-` `~` `至` `到` `－`。
fn read_range(chars: &[char], from: usize) -> Option<((u32, u32), (u32, u32), usize, Option<(u32, u32)>)> {
    // 「21:00：次日9:00」这种前面是冒号的是标题里的「几点到几点」，不当区间。
    if after_colon(chars, from) {
        return None;
    }
    let start = skip_spaces(chars, from);
    let (h1, m1, j) = read_hm(chars, start)?;
    let mut k = skip_spaces(chars, j);
    // 「13:00（起）」这类后面不是区间的写法跳过。
    let sep = *chars.get(k)?;
    if !matches!(sep, '-' | '~') && sep != '至' && sep != '到' && sep != '－' && sep != '—' {
        return None;
    }
    k = skip_spaces(chars, k + 1);
    // 第二段可能带「次日」或整个日期（-12月8日21:00）。
    let mut inner_day = None;
    if chars.get(k) == Some(&'次') && chars.get(k + 1) == Some(&'日') {
        k += 2;
    } else if let Some((m, d, after)) = read_month_day(chars, k) {
        inner_day = Some((m, d));
        k = after;
    }
    let (h2, m2, end) = read_hm(chars, k)?;
    Some(((h1, m1), (h2, m2), end, inner_day))
}

/// 这一行是不是「不给选」的时段：关闭 / 维护 / 备份 / 暂停。按行看，别把整篇通知里
/// 任何一句提到「关闭」都当关闭。
pub fn looks_closed(line: &str) -> bool {
    const HINTS: [&str; 4] = ["关闭", "维护", "备份", "暂停"];
    HINTS.iter().any(|k| line.contains(k))
}

/// 关闭时段的两种写法：带日期的一段，或「每天 21:00-09:00」这种每天重复的。
pub fn parse_blackout(s: &str) -> Option<Blackout> {
    let t = normalize(s);
    if let Some(rest) = t.strip_prefix("每天") {
        let times = times_in(rest);
        if let [(h1, m1), (h2, m2), ..] = times.as_slice() {
            return Some(Blackout::Daily { from: (*h1, *m1), to: (*h2, *m2) });
        }
        return None;
    }
    parse_window(&t).map(Blackout::Dated)
}

/// 存回去的写法：每天的写成 `每天 21:00-09:00`，带日期的照抄区间。
pub fn blackout_text(b: &Blackout) -> String {
    match b {
        Blackout::Dated(s) => {
            format!(
                "{} {:02}:{:02} ~ {} {:02}:{:02}",
                s.from.format("%Y-%m-%d"),
                chrono::Timelike::hour(&s.from),
                chrono::Timelike::minute(&s.from),
                s.to.format("%Y-%m-%d"),
                chrono::Timelike::hour(&s.to),
                chrono::Timelike::minute(&s.to),
            )
        }
        Blackout::Daily { from, to } => {
            format!("每天 {:02}:{:02}-{:02}:{:02}", from.0, from.1, to.0, to.1)
        }
    }
}

/// 整篇通知里逐行扫出的时段：返回 (窗口, 是否关闭时段)。
pub fn notice_spans(text: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let push = |w: String, closed: bool, out: &mut Vec<(String, bool)>| {
        if !out.iter().any(|(x, _)| *x == w) {
            out.push((w, closed));
        }
    };
    for line in text.lines() {
        let closed = looks_closed(line);
        if closed {
            if let Some(b) = parse_blackout(line) {
                push(blackout_text(&b), true, &mut out);
                continue;
            }
        }
        for w in parse_notice(line) {
            push(w, closed, &mut out);
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    fn plan(windows: &[&str]) -> Plan {
        Plan {
            windows: windows.iter().map(|s| s.to_string()).collect(),
            interval: 5,
            ..Default::default()
        }
    }

    use chrono::Timelike;
    trait Hm {
        fn hour_test(&self) -> (u32, u32);
    }
    impl Hm for chrono::NaiveDateTime {
        fn hour_test(&self) -> (u32, u32) {
            (self.hour(), self.minute())
        }
    }

    fn at(y: i32, m: u32, d: u32, h: u32, mi: u32) -> chrono::NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, mi, 0).unwrap()
    }

    #[test]
    fn editing_targets_clears_previous_done() {
        let old = Plan { done: true, targets: vec!["A".into()], ..Default::default() };
        let same = Plan { done: true, targets: vec!["A".into()], ..Default::default() };
        assert!(edited(same, &old).done);
        let changed = Plan { done: true, targets: vec!["B".into()], ..Default::default() };
        assert!(!edited(changed, &old).done);
        let stopped = Plan { done: false, targets: vec!["B".into()], ..Default::default() };
        assert!(!edited(stopped, &old).done);
    }

    #[test]
    fn window_forms() {
        let s = parse_window("2027-01-05 13:00-21:00").unwrap();
        assert_eq!(s.from, at(2027, 1, 5, 13, 0));
        assert_eq!(s.to, at(2027, 1, 5, 21, 0));
        let s = parse_window("1月6日 9:00～12:00").unwrap();
        assert_eq!(s.from.hour_test(), (9, 0));
        let s = parse_window("2027-01-05 13:00 ~ 2027-01-05 21:00").unwrap();
        assert_eq!(s.to.hour_test(), (21, 0));
        assert!(parse_window("随便写的").is_none());
        assert!(parse_window("2027-01-05 21:00-13:00").is_none());
    }

    #[test]
    fn notice_extracts_windows_and_daily_blackout() {
        let notice = "1.预览时间：2026年12月4日9:00-12月6日21:00。\n第一阶段（集中选课）：12月7日13:00 -12月8日21:00开放集中选课，期间仅可选课。\n每天21:00－次日9:00系统数据备份，不开放选课。";
        let ws = parse_notice(notice);
        assert!(ws.iter().any(|w| w.starts_with("2026-12-04")), "{ws:?}");
        assert!(ws.iter().any(|w| w.starts_with("2026-12-07 13:00")), "{ws:?}");
        // 抽出来的窗口要能读回去，否则存进计划就丢了。
        for w in &ws {
            assert!(parse_window(w).is_some(), "{w}");
        }
        let seen = notice_spans(notice);
        let text = seen.iter().find(|(_, c)| *c).map(|(w, _)| w.clone()).expect("每天备份那行");
        assert_eq!(text, "每天 21:00-09:00");
        assert!(matches!(parse_blackout(&text), Some(Blackout::Daily { .. })));
    }


    #[test]
    fn daily_blackout_closes_every_night() {
        let mut p = plan(&["2026-12-04 09:00 ~ 2026-12-08 21:00"]);
        p.blackouts = vec!["每天 21:00-09:00".into()];
        assert!(open_now(&p, at(2026, 12, 5, 15, 0)).is_some());
        assert!(open_now(&p, at(2026, 12, 5, 22, 0)).is_none());
        assert!(open_now(&p, at(2026, 12, 5, 7, 30)).is_none());
        assert!(open_now(&p, at(2026, 12, 5, 9, 0)).is_some());
    }

    #[test]
    fn open_now_respects_blackout() {
        let mut p = plan(&["2026-12-07 21:00-23:30"]);
        p.blackouts = vec!["2026-12-07 21:00-23:59".into()];
        assert!(open_now(&p, at(2026, 12, 7, 22, 0)).is_none());
        let p = plan(&["2026-12-07 13:00-21:00"]);
        assert!(open_now(&p, at(2026, 12, 7, 15, 0)).is_some());
        assert!(open_now(&p, at(2026, 12, 7, 12, 0)).is_none());
    }

    #[test]
    fn plan_now_counts_down_to_start() {
        let p = plan(&["2026-12-07 13:00-21:00"]);
        let (span, wait) = plan_now(&p, at(2026, 12, 7, 12, 0));
        assert_eq!(span.from, at(2026, 12, 7, 13, 0));
        assert_eq!(wait.num_seconds(), 3600);
        let (_, wait) = plan_now(&p, at(2026, 12, 7, 14, 0));
        assert_eq!(wait.num_seconds(), 0);
    }

    #[test]
    fn start_time_skips_to_next_open_window() {
        let mut p = plan(&["2026-12-07 13:00-21:00", "2026-12-10 13:00-21:00"]);
        p.start = "12-10 13:00-21:00".into();
        let (span, _) = plan_now(&p, at(2026, 12, 8, 10, 0));
        assert_eq!(span.from, at(2026, 12, 10, 13, 0));
    }

#[test]
    fn notice_times_splits_windows_and_blackouts() {
        let t = notice_times("预览：2026年12月4日9:00-12月6日21:00。\n每天21:00－次日9:00系统数据备份，不开放选课。");
        assert!(t.windows.iter().any(|w| w.starts_with("2026-12-04")), "{:?}", t.windows);
        assert_eq!(t.blackouts, vec!["每天 21:00-09:00".to_string()]);
    }

    #[test]
    fn import_rejects_legacy_xls() {
        let e = import_preview(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1", "课表.xls").unwrap_err();
        assert!(e.contains("xlsx"), "{e}");
        assert!(import_preview(b"hello", "a.txt").is_err());
    }

    #[test]
    fn sanitize_floor_interval() {
        let p = sanitize(Plan { interval: 0, windows: vec!["乱写".into()], ..Default::default() });
        assert_eq!(p.interval, MIN_INTERVAL);
        assert!(p.windows.is_empty());
    }
}