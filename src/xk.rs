//! 选课（公共选修）：轮次 → 课程列表 → 选 / 退。
//!
//! 入口是 /jsxsd/xsxk/xklc_list（本轮有哪些选课）；进一轮要 GET
//! xsxk_index?jx0502zbid= 把批次绑到会话上，之后课程列表走
//! /jsxsd/xsxkkc/xsxkGgxxkxk（DataTables 服务端分页，回 JSON），
//! 选课 POST xsxkkc/ggxxkxkOper?kcid=&cfbs=，退课 POST xsxkjg/xstkOper。
//! 服务端只在用户真的点了「选课」时才收到 POST：这里不并发、不重试，一次点击一次提交；
//! 课程列表是只读的，单纯刷新它不会产生选课动作。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::edu::{cell_text, offline, Cached, CACHE_VERSION};

const ROUNDS: &str = "/xsxk/xklc_list";
const INDEX: &str = "/xsxk/xsxk_index";
const LIST: &str = "/xsxkkc/xsxkGgxxkxk";
const OPER: &str = "/xsxkkc/ggxxkxkOper";
const DROP: &str = "/xsxkjg/xstkOper";
/// 这一轮已经选上的课（表格里每行带一个退课按钮）。
const PICKED: &str = "/xsxkjg/comeXkjglb";
/// 选课页本身（提交时要拿它当 Referer，学校后端会校验）。
const COME_IN: &str = "/xsxkkc/comeInGgxxkxk";
/// 一次向学校要多少门。公选课一轮通常一两百门，这个数一次就能拿完。
const PAGE: usize = 200;
/// 分页硬上限：列表异常时不至于一直翻下去。
const MAX: usize = 2000;

/// 一轮选课（xklc_list 表里的一行）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Round {
    /// jx0502zbid：批次号，32 位十六进制。
    pub id: String,
    pub term: String,
    pub name: String,
    /// 学校写的选课时间（含每日开放时段）。
    pub time: String,
}

/// 一门可选课程。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PickRow {
    /// jx0404id 教学班 id，选 / 退都用它。
    pub id: String,
    pub code: String,
    pub name: String,
    pub teacher: String,
    pub credit: String,
    pub campus: String,
    /// 开课名称（ktmc）。
    pub dept: String,
    /// 子类别（tsTskflMc）：人文社科 / 自然科学…。
    pub classes: String,
    pub time: String,
    pub place: String,
    /// 这版页面没有学时列，留着字段让界面少一个分支。
    #[serde(default)]
    pub hours: String,
    #[serde(default)]
    pub major: String,
    /// 界面附加行：剩余名额 / 已选人数 / 冲突说明。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rest: Vec<String>,
    /// jx02id 课程 id，选课时作为 kcid 带上。
    #[serde(default)]
    pub kcid: String,
    /// 冲突标识，选课时原样带回。
    #[serde(default)]
    pub cfbs: String,
    #[serde(default)]
    pub taken: String,
    #[serde(default)]
    pub left: String,
    #[serde(default)]
    pub conflict: String,
    /// xkzt == "9"：这门已经选上了。
    #[serde(default)]
    pub chosen: bool,
}

/// 一轮选课读下来的整份数据。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SelectCourse {
    pub batch: String,
    pub batch_name: String,
    pub term: String,
    pub window: String,
    /// 当前这一页的可选课程。
    #[serde(default)]
    pub items: Vec<PickRow>,
    /// 已经选上的课（来自选课结果表，不受分页影响，单独一块显示）。
    #[serde(default)]
    pub picked: Vec<PickRow>,
    /// 已经选上的课程 id：按钮该显示「退课」的那些。
    #[serde(default)]
    pub chosen: Vec<String>,
    /// 学校按当前条件报的总条数（分页分母）。
    #[serde(default)]
    pub total: usize,
    /// 当前页码，从 1 开始。
    #[serde(default)]
    pub page: usize,
    /// 每页条数；0 表示这次要的是全量（抢课用）。
    #[serde(default)]
    pub size: usize,
    /// 列表读到了内容。
    #[serde(default)]
    pub ready: bool,
    /// 没读到课程时的一句话（没开放 / 会话掉了 / 页面改版）。
    #[serde(default)]
    pub note: String,
    /// 现在这一刻能不能提交（日期区间 + 每天的开放时段都要满足）。
    #[serde(default)]
    pub can_submit: bool,
    /// 不能提交时的一句话；能提交就是空串。
    #[serde(default)]
    pub submit_hint: String,
}

/// 选课列表的查询条件，与服务端参数一一对应。
#[derive(Deserialize, Serialize, Default, Clone, Debug)]
pub struct SheetQuery {
    /// kcxx：课程名或课程编号
    #[serde(default)]
    pub kw: String,
    /// skls：上课教师
    #[serde(default)]
    pub teacher: String,
    /// skxq：星期，1 = 周一 … 7 = 周日，空表示不限
    #[serde(default)]
    pub week: String,
    /// szjylb：通选类别
    #[serde(default)]
    pub kind: String,
    /// sfym：过滤掉已经选满的课
    #[serde(default)]
    pub no_full: bool,
    /// sfct：过滤掉与已有课表冲突的
    #[serde(default)]
    pub no_conflict: bool,
    /// sfxx：过滤掉限选的
    #[serde(default)]
    pub no_limit: bool,
    /// 页码，从 1 开始
    #[serde(default)]
    pub page: usize,
    /// 每页条数；0 表示要全量（抢课认课用）
    #[serde(default)]
    pub size: usize,
}

impl SheetQuery {
    fn page_no(&self) -> usize {
        self.page.max(1)
    }

    fn per_page(&self) -> usize {
        if self.size == 0 {
            MAX
        } else {
            self.size.clamp(5, MAX)
        }
    }

    fn start(&self) -> usize {
        (self.page_no() - 1) * self.per_page()
    }

    /// 默认查询（第一页、无过滤）才值得写本地快照。
    fn is_default(&self) -> bool {
        self.kw.trim().is_empty()
            && self.teacher.trim().is_empty()
            && self.week.trim().is_empty()
            && self.kind.trim().is_empty()
            && !self.no_full
            && !self.no_conflict
            && !self.no_limit
            && self.page_no() == 1
            && self.size != 0
    }
}

/// 选课列表的返回包装（带「是不是本地快照」）。
pub type SelectSheet = Cached<SelectCourse>;

fn now_stamp() -> String {
    chrono::Local::now().format("%m-%d %H:%M").to_string()
}

/// 读一页课程。force 绕过本地快照；断网 / 没登录时回落上一次的快照。
pub async fn list(batch: &str, q: SheetQuery, force: bool) -> Result<Cached<SelectCourse>, String> {
    let key = cache_key(batch);
    let cacheable = q.is_default();
    if cacheable && !force {
        if let Some(c) = cached(&key) {
            return Ok(c);
        }
    }
    if offline() {
        return match cached(&key) {
            Some(c) => Ok(c),
            None => Err("还没登录教务，也没有这一轮选课的本地列表".into()),
        };
    }
    let live = tokio::time::timeout(std::time::Duration::from_secs(25), live(batch, &q)).await;
    match live {
        Ok(Ok(sheet)) => {
            if cacheable && sheet.ready {
                write_cache(&cache_key(&sheet.batch), &sheet);
            }
            Ok(Cached { data: sheet, cached: false, cached_at: now_stamp(), v: CACHE_VERSION })
        }
        Ok(Err(e)) => match cached(&key) {
            Some(c) => Ok(c),
            None => Err(e),
        },
        Err(_) => Err("选课列表读取超时（校外先确认学校 WebVPN 还登着）".to_string()),
    }
}

/// 已经选上的课。以这张表为准：列表里的 xkzt 不一定标全，退课也得靠这里的 id。
///
/// 校外 WebVPN 下的这一页要求 Referer 就是本轮的选课首页：不带 Referer 会回
/// 一个 1KB 的壳页（0 行），看上去像「一门课都没选」。
pub async fn picked(batch: &str) -> Result<Vec<PickRow>, String> {
    let url = format!("{}{PICKED}", crate::edu::BASE);
    let b = batch.trim();
    let (st, body) = if b.is_empty() {
        crate::sso::fetch_page(&url).await?
    } else {
        let referer = format!("{}{INDEX}?jx0502zbid={}", crate::edu::BASE, crate::sso::urlencode(b));
        crate::sso::get_with_headers(&url, vec![("Referer", referer)]).await?
    };
    if st != 200 {
        return Err(format!("已选课程页返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    Ok(picked_of(&body))
}

fn picked_of(html: &str) -> Vec<PickRow> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<tr") {
        let tail = &rest[i..];
        let Some(end) = tail.find("</tr>") else {
            break;
        };
        let block = &tail[..end];
        rest = &tail[end + 5..];
        let Some(id) = batch_of_any(block, "xstkOper(") else {
            continue;
        };
        let cells = crate::edu::split_cells_html(block);
        if cells.len() < 9 {
            continue;
        }
        let cell = |n: usize| cells.get(n).map(|s| plain(s)).unwrap_or_default();
        out.push(PickRow {
            id,
            code: cell(0),
            name: cell(1),
            credit: cell(3),
            teacher: cell(5),
            time: cell(6),
            place: cell(7),
            campus: cell(8),
            chosen: true,
            ..Default::default()
        });
    }
    out
}

/// 学校这一轮有哪些选课。
pub async fn rounds() -> Result<Vec<Round>, String> {
    let url = format!("{}{ROUNDS}", crate::edu::BASE);
    let (st, body) = crate::sso::fetch_page(&url).await?;
    if st != 200 {
        return Err(format!("选课轮次页返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    Ok(rounds_of(&body))
}

async fn live(batch: &str, q: &SheetQuery) -> Result<SelectCourse, String> {
    let rs = rounds().await?;
    if rs.is_empty() {
        return Ok(SelectCourse {
            note: "学校现在没有开放的选课轮次".into(),
            ..Default::default()
        });
    }
    let want = batch.trim();
    let Some(r) = choose(&rs, want) else {
        return Err(format!("没找到「{want}」这一轮选课，可能已经结束"));
    };
    let r = r.clone();
    // 进这一轮：服务端把批次写进会话，后面的列表与提交才认。
    let url = format!("{}{INDEX}?jx0502zbid={}", crate::edu::BASE, crate::sso::urlencode(&r.id));
    let (st, body) = crate::sso::fetch_page(&url).await?;
    if st != 200 {
        return Err(format!("进入选课返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    let mut sheet = SelectCourse {
        batch: r.id.clone(),
        batch_name: if r.name.is_empty() { r.term.clone() } else { r.name.clone() },
        term: r.term.clone(),
        window: r.time.clone(),
        page: q.page_no(),
        size: q.per_page(),
        ..Default::default()
    };
    let url = format!("{}{LIST}?{}", crate::edu::BASE, filter_query(q));
    let step = q.per_page();
    let mut start = q.start();
    let mut got = 0usize;
    loop {
        let (st, text) = crate::sso::post_form_with_jar(&url, dt_body(start, step)).await?;
        if st != 200 {
            return Err(format!("课程列表返回 HTTP {st}"));
        }
        if kicked(&text) {
            return Err("教务会话已失效，请重新登录".into());
        }
        let Some(v) = json_of(&text) else {
            sheet.note = "学校没给课程数据，这一轮可能还没开始或已经结束".into();
            break;
        };
        let rows = v.get("aaData").and_then(|a| a.as_array()).cloned().unwrap_or_default();
        for o in &rows {
            sheet.items.push(row_of(o));
        }
        sheet.total = count(&v, "iTotalRecords");
        got = rows.len();
        // 只取一页时到此为止；要全量才继续翻，最多到 MAX。
        if q.size != 0 || got < step || sheet.items.len() >= MAX {
            break;
        }
        if sheet.total > 0 && sheet.items.len() >= sheet.total {
            break;
        }
        start += step;
    }
    if sheet.note.is_empty() && sheet.items.is_empty() {
        sheet.note = if q.size == 0 {
            "这一轮没有可选课程".into()
        } else {
            "这一页没有课程，回上一页看看".into()
        };
    }
    // 已选以「选课结果」表为准：列表里的 xkzt 不一定标全，退课也只认那边的 id。
    // 本轮的第一次进入只把落地页给出来，这时读已选会回空表；再进一次页面就好了。
    let mut mine = picked(&r.id).await.unwrap_or_default();
    if mine.is_empty() {
        let again = format!("{}{INDEX}?jx0502zbid={}", crate::edu::BASE, crate::sso::urlencode(&r.id));
        let _ = crate::sso::fetch_page(&again).await;
        if let Ok(v) = picked(&r.id).await {
            mine = v;
        }
    }
    sheet.picked = mine;
    let mut chosen: Vec<String> = sheet.picked.iter().map(|r| r.id.clone()).collect();
    for it in &sheet.items {
        if it.chosen && !chosen.contains(&it.id) {
            chosen.push(it.id.clone());
        }
    }
    for it in sheet.items.iter_mut() {
        if chosen.contains(&it.id) {
            it.chosen = true;
        }
    }
    sheet.chosen = chosen;
    sheet.ready = !sheet.items.is_empty();
    let (can, hint) = open_state(&sheet.window, chrono::Local::now().naive_local());
    sheet.can_submit = can;
    sheet.submit_hint = hint;
    Ok(sheet)
}

/// 提交选 / 退。ids 是课程列表里的教学班 id。
pub async fn submit(batch: &str, ids: &[String], pick: bool) -> Result<String, String> {
    let ids = clean_ids(ids);
    if ids.is_empty() {
        return Err("没有要提交的课程".into());
    }
    if offline() {
        return Err("没连上教务：校内直连和学校 WebVPN 都不可用，选课提交需要实时连教务".into());
    }
    // 提交前重读一次列表：一是确认这一轮还开着，二是拿到选课要的 kcid / cfbs。
    let sheet = live(batch, &SheetQuery { size: 0, ..Default::default() }).await?;
    if !sheet.ready && sheet.items.is_empty() {
        return Err(if sheet.note.is_empty() {
            "这一轮选课已经关闭或列表读不出来，先刷新列表再提交".to_string()
        } else {
            sheet.note
        });
    }
    // 学校对开放时段外的提交只回 success:false、不给原因，先自己拦一道。
    if pick && !sheet.can_submit {
        return Err(if sheet.submit_hint.is_empty() {
            "现在不在学校的选课开放时段内".to_string()
        } else {
            sheet.submit_hint.clone()
        });
    }
    let mut out = Vec::new();
    for id in &ids {
        let row = sheet.items.iter().find(|r| &r.id == id);
        let body = if pick {
            let Some(row) = row else {
                return Err("这一轮的列表里没有这门课，先刷新列表再选".into());
            };
            let url = format!(
                "{}{OPER}?kcid={}&cfbs={}",
                crate::edu::BASE,
                crate::sso::urlencode(&row.kcid),
                crate::sso::urlencode(&row.cfbs)
            );
            let form = vec![
                ("jx0404id", row.id.clone()),
                ("xkzy", String::new()),
                ("trjf", String::new()),
            ];
            // 学校后端会校验 Referer：不带或带错页面，一律回 success:false 且 message 空。
            let (st, body) = crate::sso::post_form_with_headers(&url, form, submit_headers(COME_IN)).await?;
            if st != 200 {
                return Err(format!("提交返回 HTTP {st}"));
            }
            body
        } else {
            let url = format!("{}{DROP}", crate::edu::BASE);
            let form = vec![("jx0404id", id.clone())];
            let (st, body) = crate::sso::post_form_with_headers(&url, form, submit_headers(PICKED)).await?;
            if st != 200 {
                return Err(format!("提交返回 HTTP {st}"));
            }
            body
        };
        if kicked(&body) {
            return Err("教务会话已失效，请重新登录".into());
        }
        out.push(verdict(&body, pick));
    }
    Ok(out.join("；"))
}

/// 退课：学校把「退选」挂在选课结果页上，和选课轮次开没开无关，
/// 所以这里不读选课列表、不看开放时段，直接按已选记录的 id 退。
pub async fn drop(ids: &[String]) -> Result<String, String> {
    let ids = clean_ids(ids);
    if ids.is_empty() {
        return Err("没有要退的课程".into());
    }
    if offline() {
        return Err("没连上教务：校内直连和学校 WebVPN 都不可用，退课需要实时连教务".into());
    }
    let url = format!("{}{DROP}", crate::edu::BASE);
    let mut out = Vec::new();
    for id in &ids {
        let form = vec![("jx0404id", id.clone())];
        let (st, body) = crate::sso::post_form_with_headers(&url, form, submit_headers(PICKED)).await?;
        if st != 200 {
            return Err(format!("退课返回 HTTP {st}"));
        }
        if kicked(&body) {
            return Err("教务会话已失效，请重新登录".into());
        }
        out.push(verdict(&body, false));
    }
    Ok(out.join("；"))
}

fn cache_key(batch: &str) -> String {
    let b = batch.trim();
    if b.is_empty() {
        "default".to_string()
    } else {
        b.to_string()
    }
}

fn cached(key: &str) -> Option<Cached<SelectCourse>> {
    let c: Cached<SelectCourse> = crate::edu::read_cached("xk", key)?;
    if !c.data.ready {
        return None;
    }
    Some(Cached { data: c.data, cached: true, cached_at: c.cached_at, v: CACHE_VERSION })
}

fn write_cache(key: &str, sheet: &SelectCourse) {
    crate::edu::write_cache(
        "xk",
        key,
        &Cached { data: sheet.clone(), cached: false, cached_at: now_stamp(), v: CACHE_VERSION },
    );
}

fn kicked(html: &str) -> bool {
    crate::edu::kicked(html)
}

/// 选课 / 退课的提交头：学校后端只认从对应页面发出来的请求。
fn submit_headers(page: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Referer", format!("{}{page}", crate::edu::BASE)),
        ("Origin", "https://jwgl.gzhmu.edu.cn".to_string()),
        ("X-Requested-With", "XMLHttpRequest".to_string()),
    ]
}

/// 课程的筛选条件（学校的服务端过滤，字段名与页面一致）。
fn filter_query(q: &SheetQuery) -> String {
    // 页面把课程名与教师 encodeURI 了两遍，少编一层服务端认不出。
    let enc = |s: &str| crate::sso::urlencode(&crate::sso::urlencode(s.trim()));
    let b = |x: bool| if x { "true" } else { "false" };
    format!(
        "kcxx={}&skls={}&skxq={}&endJc=&skjc=&sfym={}&sfct={}&szjylb={}&sfxx={}&skfs=",
        enc(&q.kw),
        enc(&q.teacher),
        q.week.trim(),
        b(q.no_full),
        b(q.no_conflict),
        enc(&q.kind),
        b(q.no_limit)
    )
}

/// DataTables 服务端分页的请求体（jQuery 会把 name/value 数组序列成表单）。
fn dt_body(start: usize, len: usize) -> Vec<(&'static str, String)> {
    vec![
        ("sEcho", "1".to_string()),
        ("iColumns", "0".to_string()),
        ("sColumns", String::new()),
        ("iDisplayStart", start.to_string()),
        ("iDisplayLength", len.to_string()),
        ("sSearch", String::new()),
        ("bRegex", "false".to_string()),
        ("iSortingCols", "0".to_string()),
    ]
}

fn clean_ids(ids: &[String]) -> Vec<String> {
    ids.iter()
        .map(|s| s.trim().to_string())
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .collect()
}

// ---------- 解析 ----------

fn choose<'a>(rs: &'a [Round], batch: &str) -> Option<&'a Round> {
    let want = batch.trim();
    if want.is_empty() {
        return rs.first();
    }
    rs.iter().find(|r| r.id.eq_ignore_ascii_case(want) || r.name.contains(want))
}

/// 这一轮什么时候能操作：`2026-12-07 13:00~2026-12-08 21:00　每天:(09:00-21:00)`。
/// 学校对时段外的提交只回 `success:false` 且不给原因，所以本地先判一次。
pub struct Window {
    pub from: Option<chrono::NaiveDateTime>,
    pub to: Option<chrono::NaiveDateTime>,
    /// 每天的开放时段（09:00-21:00）；没有这一项就是全程开放。
    pub daily: Option<(chrono::NaiveTime, chrono::NaiveTime)>,
}

pub fn window_of(text: &str) -> Window {
    let mut w = Window { from: None, to: None, daily: None };
    if let Ok(re) = regex::Regex::new(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}") {
        let stamps: Vec<chrono::NaiveDateTime> = re
            .find_iter(text)
            .filter_map(|m| chrono::NaiveDateTime::parse_from_str(m.as_str(), "%Y-%m-%d %H:%M").ok())
            .collect();
        w.from = stamps.first().copied();
        w.to = stamps.get(1).copied();
    }
    // 「每天:(09:00-21:00)」里括号可能是全角也可能是半角。
    if let Some(i) = text.find("每天") {
        let rest = &text[i..];
        let digits: Vec<&str> = rest
            .split(|c: char| !(c.is_ascii_digit() || c == ':'))
            .filter(|s| s.len() == 5 && s.as_bytes()[2] == b':')
            .collect();
        if digits.len() >= 2 {
            let a = chrono::NaiveTime::parse_from_str(digits[0], "%H:%M").ok();
            let b = chrono::NaiveTime::parse_from_str(digits[1], "%H:%M").ok();
            if let (Some(a), Some(b)) = (a, b) {
                w.daily = Some((a, b));
            }
        }
    }
    w
}

/// 现在能不能提交；不能就给一句说人话的原因。
fn open_state(text: &str, now: chrono::NaiveDateTime) -> (bool, String) {
    let w = window_of(text);
    if let Some(from) = w.from {
        if now < from {
            return (false, format!("这一轮还没开始，{} 开放", from.format("%m-%d %H:%M")));
        }
    }
    if let Some(to) = w.to {
        if now > to {
            return (false, format!("这一轮已经结束（{} 截止）", to.format("%m-%d %H:%M")));
        }
    }
    if let Some((a, b)) = w.daily {
        let t = now.time();
        if t < a || t >= b {
            return (
                false,
                format!("今天 {}–{} 的选课时间已过，明天 {} 再来", a.format("%H:%M"), b.format("%H:%M"), a.format("%H:%M")),
            );
        }
    }
    (true, String::new())
}

fn rounds_of(html: &str) -> Vec<Round> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<tr") {
        let tail = &rest[i..];
        let Some(end) = tail.find("</tr>") else {
            break;
        };
        let block = &tail[..end];
        rest = &tail[end + 5..];
        // 批次号在 onclick 属性里，剥掉标签就没了，只能按整行原文找。
        let Some(id) = batch_of(block) else {
            continue;
        };
        let cells = crate::edu::split_cells(block);
        let cell = |i: usize| cells.get(i).cloned().unwrap_or_default();
        out.push(Round { id, term: cell(0), name: cell(1), time: cell(2) });
    }
    out
}

/// 从 toxk(批次号) 里抠出 32 位批次号（页面里是 &#39; 转义过的引号）。
/// 函数定义 toxk(jx0502zbid) 里没有 32 位连续十六进制，自然落空。
fn batch_of(cell: &str) -> Option<String> {
    batch_of_any(cell, "toxk(")
}

/// 从某个函数调用的括号里抠出一段 32 位十六进制 id。
fn batch_of_any(cell: &str, call: &str) -> Option<String> {
    let mut rest = cell;
    while let Some(i) = rest.find(call) {
        let tail = &rest[i + call.len()..];
        let end = tail.find(')').unwrap_or(tail.len());
        if let Some(v) = first_quoted(&tail[..end]) {
            return Some(v);
        }
        // 函数定义 toxk(jx0502zbid) 里没有引号，跳过继续找下一次调用。
        rest = &tail[end..];
    }
    None
}

/// 括号里第一个引号串（页面把引号写成 &#39;，先还原实体）。
fn first_quoted(s: &str) -> Option<String> {
    let t = crate::edu::decode(s);
    let start = t.find(['\'', '"'])?;
    let q = t.as_bytes()[start] as char;
    let rest = &t[start + 1..];
    let end = rest.find(q)?;
    let v = rest[..end].trim().to_string();
    (!v.is_empty()).then_some(v)
}

fn json_of(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Some(v) = parse_json(t) {
        return Some(v);
    }
    let a = t.find('{')?;
    let b = t.rfind('}')?;
    if b <= a {
        return None;
    }
    parse_json(&t[a..=b])
}

/// 校外走 WebVPN 时，网关会往 JSON 字符串值里插一段 vpn_rewrite 的 script，
/// 里面带裸双引号，直接把 JSON 打断；那一段对界面没有意义，先整段删掉。
fn drop_scripts(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let Some(i) = rest.find("<script") else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        match tail.find("</script>") {
            Some(e) => rest = &tail[e + 9..],
            None => return out,
        }
    }
}

/// 去掉文本里的标签并压成一行：网关塞进来的 br 与转义片段不该出现在列表上。
fn plain(s: &str) -> String {
    // 换行标签先变成分隔符，否则多段上课时间会粘成一串。
    let mut t = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let lower = rest.to_lowercase();
        match lower.find("<br") {
            Some(i) => {
                t.push_str(&rest[..i]);
                t.push('；');
                let tail = &rest[i..];
                match tail.find('>') {
                    Some(e) => rest = &tail[e + 1..],
                    None => break,
                }
            }
            None => {
                t.push_str(rest);
                break;
            }
        }
    }
    let mut out = String::with_capacity(t.len());
    let mut in_tag = false;
    for c in t.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let mut t = out.replace("&nbsp;", " ").split_whitespace().collect::<Vec<_>>().join(" ");
    // 学校把同一段重复写好几遍（地点尤其明显），分段去重后再拼回去。
    let mut seen: Vec<&str> = Vec::new();
    for part in t.split('；').map(|x| x.trim()).filter(|x| !x.is_empty()) {
        if !seen.contains(&part) {
            seen.push(part);
        }
    }
    seen.join("；")
}

/// 选课列表里上课时间等字段带裸换行 / 制表符，严格 JSON 解析会直接拒收；
/// 学校页面自己用 eval 绕过，这里改成把字符串内部的裸控制字符转义。
fn parse_json(t: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    let t = drop_scripts(t);
    if let Ok(v) = serde_json::from_str::<Value>(&t) {
        return Some(v);
    }
    let t = t.as_str();
    let mut fixed = String::with_capacity(t.len() + 32);
    let mut in_str = false;
    let mut escaped = false;
    for c in t.chars() {
        if !in_str {
            if c == '"' {
                in_str = true;
            }
            fixed.push(c);
            continue;
        }
        if escaped {
            fixed.push(c);
            escaped = false;
            continue;
        }
        match c {
            '\\' => {
                fixed.push(c);
                escaped = true;
            }
            '"' => {
                fixed.push(c);
                in_str = false;
            }
            '\n' => fixed.push_str("\\n"),
            '\r' => fixed.push_str("\\r"),
            '\t' => fixed.push_str("\\t"),
            c if (c as u32) < 0x20 => fixed.push(' '),
            c => fixed.push(c),
        }
    }
    serde_json::from_str::<Value>(&fixed).ok()
}

fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) => x.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn count(v: &Value, k: &str) -> usize {
    match v.get(k) {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as usize,
        Some(Value::String(x)) => x.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn row_of(v: &Value) -> PickRow {
    let mut r = PickRow {
        id: s(v, "jx0404id"),
        code: s(v, "kch"),
        name: s(v, "kcmc"),
        teacher: s(v, "skls"),
        credit: s(v, "xf"),
        campus: s(v, "xqmc"),
        dept: s(v, "ktmc"),
        classes: s(v, "tsTskflMc"),
        time: s(v, "sksj"),
        place: s(v, "skdd"),
        kcid: s(v, "jx02id"),
        cfbs: s(v, "cfbs"),
        taken: plain(&s(v, "xkrs")),
        left: plain(&s(v, "syrs")),
        conflict: plain(&s(v, "ctsm")),
        chosen: s(v, "xkzt") == "9",
        ..Default::default()
    };
    // 网关会往文本里塞标签，界面只该看到文字。
    for f in [
        &mut r.code,
        &mut r.name,
        &mut r.teacher,
        &mut r.credit,
        &mut r.campus,
        &mut r.dept,
        &mut r.classes,
        &mut r.time,
        &mut r.place,
    ] {
        *f = plain(f);
    }
    r.extra = [("剩余名额", r.left.clone()), ("已选", r.taken.clone()), ("冲突", r.conflict.clone())]
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    r
}

/// 把学校回的话翻成人能看的结论。
pub fn verdict(body: &str, pick: bool) -> String {
    let v = json_of(body);
    let msg = v.as_ref().map(|v| s(v, "message")).unwrap_or_default();
    let ok = v
        .as_ref()
        .and_then(|v| v.get("success"))
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    if ok {
        return if pick { "选课成功".to_string() } else { "退课成功".to_string() };
    }
    if v.is_some() && !ok && msg.is_empty() {
        return if pick {
            "学校没通过，也没给原因（多半是这门课已经不在可选范围）".to_string()
        } else {
            "学校没通过退选，也没给原因（可能这一轮不允许退课）".to_string()
        };
    }
    if msg.contains("人数已满") || msg.contains("已满") {
        return "课程已满，没抢到名额".to_string();
    }
    if msg.contains("冲突") {
        return format!("课表冲突：{msg}");
    }
    // 学校对「这门已经选过」只回这句，不是失败，是界面上的已选状态没跟上。
    if pick && msg.contains("已选择") {
        return format!("这门已经选上了（学校回：{msg}）");
    }
    if !msg.is_empty() {
        return msg;
    }
    let t = cell_text(body);
    if t.is_empty() {
        return "学校没有回话，刷新列表看有没有选上".to_string();
    }
    t.chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LC: &str = r#"<table><tr><th>学年学期</th><th>选课名称</th><th>选课时间</th><th>操作</th></tr>
<tr><td>2026-2027-2</td><td>2027年春季学期公共选修课选课</td><td>2026-12-07 13:00~2026-12-08 21:00　每天:(09:00-21:00)</td>
<td><a onclick="toxk(&#39;35C61431E6434B55B16B1F28FF5F85B6&#39;)">进入选课</a></td></tr></table>"#;

    #[test]
    fn rounds_parse_batch_and_window() {
        let rs = rounds_of(LC);
        assert_eq!(rs.len(), 1);
        assert_eq!(rs[0].id, "35C61431E6434B55B16B1F28FF5F85B6");
        assert_eq!(rs[0].term, "2026-2027-2");
        assert_eq!(rs[0].name, "2027年春季学期公共选修课选课");
        assert!(rs[0].time.contains("每天:(09:00-21:00)"));
    }

    #[test]
    fn batch_of_ignores_function_definition() {
        assert_eq!(batch_of("function toxk(jx0502zbid){return 1}"), None);
        assert_eq!(
            batch_of("toxk(&#39;35C61431E6434B55B16B1F28FF5F85B6&#39;)").as_deref(),
            Some("35C61431E6434B55B16B1F28FF5F85B6")
        );
    }

    #[test]
    fn choose_prefers_named_round() {
        let rs = rounds_of(LC);
        assert_eq!(choose(&rs, "").unwrap().term, "2026-2027-2");
        assert!(choose(&rs, "35C61431E6434B55B16B1F28FF5F85B6").is_some());
        assert!(choose(&rs, "公共选修课").is_some());
        assert!(choose(&rs, "F0F0F0F0F0F0F0F0F0F0F0F0F0F0F0F0").is_none());
    }

    const AA: &str = r#"{"sEcho":1,"iTotalRecords":2,"aaData":[
{"kch":"012301","kcmc":"老子道德经","kxh":"01","xf":"1.5","skls":"张三","sksj":"星期一第9-10节","skdd":"A2-201","xqmc":"番禺校区","xkrs":"40","syrs":"10","ctsm":"","tsTskflMc":"人文社会科学类","ktmc":"马克思主义学院","xkzt":"9","jx0404id":"1234567","jx02id":"7654321","cfbs":"0"},
{"kch":"012302","kcmc":"影视鉴赏","xf":"2","skls":"李四","sksj":"星期二第5-6节","skdd":"B1-101","xqmc":"越秀校区","xkrs":"50","syrs":"0","ctsm":"与必修课冲突","tsTskflMc":"语言文学与艺术","ktmc":"艺术教研室","xkzt":"0","jx0404id":"1234568","jx02id":"7654322","cfbs":"1"}]}"#;

    #[test]
    fn rows_come_from_json() {
        let v = json_of(AA).unwrap();
        assert_eq!(count(&v, "iTotalRecords"), 2);
        let rows = v.get("aaData").and_then(|a| a.as_array()).unwrap();
        let a = row_of(&rows[0]);
        assert_eq!(a.id, "1234567");
        assert_eq!(a.kcid, "7654321");
        assert_eq!(a.name, "老子道德经");
        assert_eq!(a.credit, "1.5");
        assert_eq!(a.place, "A2-201");
        assert_eq!(a.classes, "人文社会科学类");
        assert!(a.chosen, "xkzt=9 应该是已选");
        assert!(a.extra.iter().any(|(k, v)| k == "剩余名额" && v == "10"));
        let b = row_of(&rows[1]);
        assert!(!b.chosen);
        assert!(b.extra.iter().any(|(k, _)| k == "冲突"));
    }

    #[test]
    fn verdict_reads_success_and_common_replies() {
        assert_eq!(verdict(r#"{"success":true,"message":"选课成功"}"#, true), "选课成功");
        assert_eq!(verdict(r#"{"success":true,"message":"退课成功"}"#, false), "退课成功");
        assert_eq!(verdict(r#"{"success":false,"message":"该课程人数已满"}"#, true), "课程已满，没抢到名额");
        assert!(verdict(r#"{"success":false,"message":"与已有课程时间冲突"}"#, true).contains("课表冲突"));
        assert_eq!(verdict(r#"{"success":false,"message":"不在选课时间范围内"}"#, true), "不在选课时间范围内");
        assert!(verdict(r#"{"success":false,"message":"选课失败：当前教学班已选择！"}"#, true).contains("已经选上了"));
    }

    #[test]
    fn json_of_tolerates_wrapped_body() {
        assert!(json_of("  \n<html>{\"aaData\":[]}<br></html>").is_some());
        assert!(json_of("<html>提示：系统功能暂未开放</html>").is_none());
    }

    #[test]
    fn dt_body_carries_paging() {
        let f = dt_body(400, PAGE);
        let get = |k: &str| f.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        assert_eq!(get("iDisplayStart").as_deref(), Some("400"));
        assert_eq!(get("iDisplayLength").as_deref(), Some("200"));
        assert_eq!(get("sEcho").as_deref(), Some("1"));
    }

    const PICKED_HTML: &str = r#"<table><thead><tr><th>课程编号</th><th>课程名称</th><th>授课方式</th><th>学分</th><th>课程属性</th><th>上课教师</th><th>上课时间</th><th>上课地点</th><th>上课校区</th><th>选修类型</th><th>选课状态</th><th>操作</th></tr></thead>
<tbody><tr><td>012301</td><td>老子道德经</td><td>面授</td><td>1.5</td><td>通识</td><td>张三</td><td>星期一第9-10节</td><td>A2-201</td><td>番禺校区</td><td>公选</td><td>已选</td>
<td><a onclick="xstkOper(&#39;A63CA2CF770F45E1BB06FBE9E896834B&#39;)">退选</a></td></tr></tbody></table>"#;

    #[test]
    fn picked_table_gives_ids_and_columns() {
        let rows = picked_of(PICKED_HTML);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "A63CA2CF770F45E1BB06FBE9E896834B");
        assert_eq!(rows[0].code, "012301");
        assert_eq!(rows[0].name, "老子道德经");
        assert_eq!(rows[0].credit, "1.5");
        assert_eq!(rows[0].teacher, "张三");
        assert_eq!(rows[0].place, "A2-201");
        assert!(rows[0].chosen);
    }

    #[test]
    fn vpn_injected_script_is_dropped_before_json() {
        // 校外走 WebVPN 时网关会往字符串值里插 script，里面的裸双引号会打断 JSON。
        let raw = "{\"aaData\":[{\"kcmc\":\"<script>var k = \"x\";</script><br>影视鉴赏\"}]}";
        let v = json_of(raw).expect("去掉注入的 script 后应该能解析");
        let rows = v.get("aaData").and_then(|a| a.as_array()).unwrap();
        assert_eq!(row_of(&rows[0]).name, "影视鉴赏");
    }

    #[test]
    fn plain_strips_tags_and_collapses_space() {
        // 换行标签要留下分隔，否则多段上课时间粘成一串。
        assert_eq!(plain("<br>1,3,5,7,9周  \n 星期二 14-16"), "1,3,5,7,9周 星期二 14-16");
        assert_eq!(plain("8周 星期三 14-16<br>9周 星期三 14-16"), "8周 星期三 14-16；9周 星期三 14-16");
        // 学校会把同一段重复写好几遍，只留一遍。
        assert_eq!(plain("番禺8栋-228；番禺8栋-228；番禺8栋-228"), "番禺8栋-228");
        assert_eq!(plain("&nbsp;番禺A2-502"), "番禺A2-502");
    }

    #[test]
    fn picked_time_keeps_segments_apart() {
        // 选课结果页的上课时间/地点用 <br> 分段：先剥成纯文本再拼，会把
        // 「14-15」和「2双周」粘成「14-152双周」；重复段（地点尤其明显）只留一遍。
        let html = r#"<table><tr><td>012301</td><td>看见内在力量</td><td>面授</td><td>1.0</td><td>通识</td><td>张三</td><td>1单周 星期二 14-15<br>2双周 星期二 14-15<br>3-6周 星期二 14-16</td><td>番禺A3-201<br>番禺A3-201</td><td>番禺校区</td><td>公选</td><td>已选</td><td><a onclick="xstkOper(&#39;ABC&#39;)">退选</a></td></tr></table>"#;
        let rows = picked_of(html);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].time, "1单周 星期二 14-15；2双周 星期二 14-15；3-6周 星期二 14-16");
        assert_eq!(rows[0].place, "番禺A3-201");
    }

    #[test]
    fn sheet_query_pages_and_defaults() {
        let q = SheetQuery { page: 3, size: 20, ..Default::default() };
        assert_eq!(q.start(), 40);
        assert!(!q.is_default(), "翻页查询不该写进本地快照");
        let d = SheetQuery::default();
        assert_eq!(d.start(), 0);
        assert_eq!(d.per_page(), MAX, "size 为 0 表示要全量");
        assert!(SheetQuery { page: 1, size: 20, ..Default::default() }.is_default());
        assert!(!SheetQuery { no_full: true, size: 20, ..Default::default() }.is_default());
    }

    #[test]
    fn filter_query_maps_flags_and_double_encodes() {
        let q = SheetQuery { kw: "医学".into(), week: "2".into(), no_full: true, size: 20, ..Default::default() };
        let s = filter_query(&q);
        assert!(s.contains("skxq=2"));
        assert!(s.contains("sfym=true"));
        assert!(s.contains("sfct=false"));
        // 课程名要编两遍：页面是 encodeURI(encodeURI(...))，少一层服务端过滤不出来。
        assert!(s.contains("kcxx=%25E5%258C%25BB%25E5%25AD%25A6"), "{s}");
    }

    #[test]
    fn window_parses_daily_hours() {
        let t = "2026-12-07 13:00~2026-12-08 21:00　每天:(09:00-21:00)";
        let w = window_of(t);
        assert_eq!(w.from.unwrap().format("%m-%d %H:%M").to_string(), "12-07 13:00");
        assert_eq!(w.to.unwrap().format("%m-%d %H:%M").to_string(), "12-08 21:00");
        let (a, b) = w.daily.unwrap();
        assert_eq!(a.format("%H:%M").to_string(), "09:00");
        assert_eq!(b.format("%H:%M").to_string(), "21:00");
    }

    #[test]
    fn open_state_names_the_reason() {
        let t = "2026-12-07 13:00~2026-12-08 21:00　每天:(09:00-21:00)";
        let at = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        let (ok, _) = open_state(t, at("2026-12-07 14:00"));
        assert!(ok, "下午两点应该能选");
        let (ok, hint) = open_state(t, at("2026-12-07 23:35"));
        assert!(!ok);
        assert!(hint.contains("09:00") && hint.contains("21:00"), "{hint}");
        let (ok, hint) = open_state(t, at("2026-12-06 14:00"));
        assert!(!ok);
        assert!(hint.contains("还没开始"), "{hint}");
        let (ok, hint) = open_state(t, at("2026-12-09 10:00"));
        assert!(!ok);
        assert!(hint.contains("已经结束"), "{hint}");
        // 没有「每天」这一项就是全程开放。
        let (ok, _) = open_state("2026-12-07 13:00~2026-12-08 21:00", at("2026-12-07 23:35"));
        assert!(ok);
    }

    #[test]
    fn clean_ids_drops_junk() {
        let out = clean_ids(&[" 1234567 ".into(), "".into(), "../x".into(), "a b".into()]);
        assert_eq!(out, vec!["1234567".to_string()]);
    }
}
