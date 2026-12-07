//! 选课（公共选修 / 专业选修）：轮次 → 课程列表 → 选 / 退。
//!
//! 强智 jsxsd 的选课客户端是 `/jsxsd/xkkp/xxk_client.jsp?batchId=&xb=&jgxyId=&zyId=`，
//! 选中一门课调 `/jsxsd/xkkp/selectKpCourseId.do`，退选调 `notSelectKpCourseId.do`。
//! 服务端只在用户真的点了「选课」时才收到 POST：这里不并发、不重试，一次点击一次提交；
//! 课程列表是只读的，单纯刷新它不会产生选课动作。

use serde::{Deserialize, Serialize};

use crate::edu::{cell_text, offline, Cached, CACHE_VERSION};

const CLIENT: &str = "/xkkp/xxk_client.jsp";
const PICK: &str = "/xkkp/selectKpCourseId.do";
const DROP: &str = "/xkkp/notSelectKpCourseId.do";

/// 选课客户端表单里的筛选条件（与服务端字段同名）。
#[derive(Deserialize, Default, Clone, Debug)]
pub struct Query {
    #[serde(default)]
    pub kcmc: String,
    #[serde(default)]
    pub kkbm: String,
    #[serde(default)]
    pub kkzy: String,
    #[serde(default)]
    pub kkxq: String,
}

impl Query {
    fn params(&self) -> Vec<(&'static str, String)> {
        vec![
            ("kcmc", self.kcmc.trim().to_string()),
            ("kkbm", self.kkbm.trim().to_string()),
            ("kkzy", self.kkzy.trim().to_string()),
            ("kkxq", self.kkxq.trim().to_string()),
        ]
    }

    fn is_empty(&self) -> bool {
        self.params().iter().all(|(_, v)| v.is_empty())
    }
}
/// 选课列表的返回包装（带「是不是本地快照」）。
pub type SelectSheet = Cached<SelectCourse>;

/// 一门可选课程。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PickRow {
    pub id: String,
    pub code: String,
    pub name: String,
    pub teacher: String,
    pub credit: String,
    pub hours: String,
    pub campus: String,
    pub dept: String,
    pub major: String,
    pub classes: String,
    pub time: String,
    pub place: String,
    /// 没认出来的列：表头 → 值。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<(String, String)>,
    /// 表头之外的剩余单元格（原样展示，不悄悄丢掉）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rest: Vec<String>,
}

/// 一次进选课页拿到的整页数据。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SelectCourse {
    pub batch: String,
    pub batch_name: String,
    /// 客户端表单里的隐藏字段（批次、学期、选课类别、性别…），提交时原样带上。
    #[serde(default)]
    pub params: Vec<(String, String)>,
    #[serde(default)]
    pub items: Vec<PickRow>,
    /// 已经选上的课程 id（页面用它给行标「已选」）。
    #[serde(default)]
    pub chosen: Vec<String>,
    /// 学生信息（学期 / 年级 / 专业 / 院系 / 性别），来自表单隐藏字段。
    #[serde(default)]
    pub stu: Vec<(String, String)>,
    /// 页面认得出是选课客户端（能解析课程表或带提交按钮）。
    #[serde(default)]
    pub ready: bool,
    /// 页面正文（去掉标签与前 600 字），服务端改版时对着它补解析。
    #[serde(default)]
    pub text: String,
}

fn now_stamp() -> String {
    chrono::Local::now().format("%m-%d %H:%M").to_string()
}

/// 读当前批次的课程列表。force 绕过本地快照；断网 / 没登录时回落到上一次的快照。
pub async fn list(batch: &str, q: Query, force: bool) -> Result<Cached<SelectCourse>, String> {
    let key = cache_key(batch);
    if !force {
        if let Some(c) = cached(&key, &q) {
            return Ok(c);
        }
    }
    if offline() {
        return match cached(&key, &q) {
            Some(c) => Ok(c),
            None => Err("还没登录教务，也没有这一轮选课的本地列表".into()),
        };
    }
    let live = tokio::time::timeout(std::time::Duration::from_secs(15), live(batch, &q))
        .await
        .unwrap_or_else(|_| Err("选课列表读取超时（校外先确认学校 WebVPN 还登着）".to_string()));
    match live {
        Ok(sheet) => {
            if q.is_empty() && sheet.ready {
                write_cache(&key, &sheet);
            }
            Ok(Cached { data: sheet, cached: false, cached_at: now_stamp(), v: CACHE_VERSION })
        }
        Err(e) => match cached(&key, &q) {
            Some(c) => Ok(c),
            None => Err(e),
        },
    }
}

async fn live(batch: &str, q: &Query) -> Result<SelectCourse, String> {
    let html = open(batch).await?;
    let mut sheet = parse_page(&html, batch);
    if q.is_empty() || !sheet.ready {
        return Ok(sheet);
    }
    // 服务端筛选走同一个客户端：带当前批次的隐藏字段，再带查询条件。
    let (st, body) = crate::sso::post_form_with_jar(&format!("{}{CLIENT}", crate::edu::BASE), owned(form(&sheet, q, None))).await?;
    if st != 200 {
        return Err(format!("课程查询返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    let filtered = parse_page(&body, batch);
    sheet.items = filtered.items;
    if !filtered.chosen.is_empty() {
        sheet.chosen = filtered.chosen;
    }
    Ok(sheet)
}

async fn open(batch: &str) -> Result<String, String> {
    let url = format!("{}{CLIENT}?batchId={}&xb=&jgxyId=&zyId=", crate::edu::BASE, batch.trim());
    let (st, mut body) = crate::sso::fetch_page(&url).await?;
    // 没指定批次时页面可能先给一张「进入选课」表单：POST 空表单让服务端挑默认批次。
    if batch.trim().is_empty() && st == 200 && !looks_like_client(&body) {
        let (st2, body2) = crate::sso::post_form_with_jar(&format!("{}{CLIENT}", crate::edu::BASE), Vec::new()).await?;
        if st2 != 200 {
            return Err(format!("选课页返回 HTTP {st2}"));
        }
        body = body2;
    } else if st != 200 {
        return Err(format!("选课页返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    Ok(body)
}

/// 提交选 / 退。ids 来自当前列表解析出的课程 id。
pub async fn submit(batch: &str, ids: &[String], pick: bool) -> Result<String, String> {
    let ids: Vec<String> = ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .collect();
    if ids.is_empty() {
        return Err("没有要提交的课程".into());
    }
    if offline() {
        return Err("没连上教务：校内直连和学校 WebVPN 都不可用，选课提交需要实时连教务".into());
    }
    // 提交前重开一次客户端：服务端只在会话里认得当前批次的隐藏字段时才处理选课。
    let html = open(batch).await?;
    let sheet = parse_page(&html, batch);
    if !sheet.ready || sheet.batch.is_empty() {
        return Err("这一轮选课已经关闭或页面读不出来，先刷新列表再提交".into());
    }
    let (st, body) = crate::sso::post_form_with_jar(
        &format!("{}{}", crate::edu::BASE, if pick { PICK } else { DROP }),
        owned(form(&sheet, &Query::default(), Some(&ids))),
    )
    .await?;
    if st != 200 {
        return Err(format!("提交返回 HTTP {st}"));
    }
    if kicked(&body) {
        return Err("教务会话已失效，请重新登录".into());
    }
    Ok(verdict(&body, pick))
}
fn cache_key(batch: &str) -> String {
    let b = batch.trim();
    if b.is_empty() {
        "default".to_string()
    } else {
        b.to_string()
    }
}

fn cached(key: &str, q: &Query) -> Option<Cached<SelectCourse>> {
    let c: Cached<SelectCourse> = crate::edu::read_cached("xk", key)?;
    // 筛过的结果不能当「这一轮的全部课程」再用。
    if !q.is_empty() || !c.data.ready {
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

/// 组装提交用的表单：页面隐藏字段打底，缺的键补上。
fn form(sheet: &SelectCourse, q: &Query, ids: Option<&[String]>) -> Vec<(String, String)> {
    let mut f: Vec<(String, String)> = sheet.params.clone();
    let add = |f: &mut Vec<(String, String)>, k: &str, v: String| {
        if !f.iter().any(|(n, _)| n == k) {
            f.push((k.to_string(), v));
        }
    };
    add(&mut f, "batchId", sheet.batch.clone());
    match ids {
        None => {
            for (k, v) in q.params() {
                add(&mut f, k, v);
            }
        }
        Some(ids) => {
            let list = ids.join(",");
            add(&mut f, "changeSelId", list.clone());
            add(&mut f, "ids", list.clone());
            add(&mut f, "delSelId", list);
        }
    }
    f.into_iter()
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

/// reqwest 的表单接口吃 &[(K, V)]；键的名字来自页面解析，借成一次请求用的字符串。
fn owned(f: Vec<(String, String)>) -> Vec<(&'static str, String)> {
    f.into_iter().map(|(k, v)| (leak(k), v)).collect()
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn kicked(html: &str) -> bool {
    crate::edu::kicked(html)
}
// ---------- 解析 ----------

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=");
    let mut rest = tag;
    while let Some(i) = rest.find(&key) {
        // 属性名前面必须是空白，"data-id=" 里不能抠出 "id="。
        let ok = rest[..i].chars().next_back().map_or(true, |c| c.is_whitespace());
        if ok {
            let after = &rest[i + key.len()..];
            let q = after.chars().next().filter(|c| *c == '"' || *c == '\'');
            return match q {
                Some(q) => after[1..].split(q).next().map(|s| s.trim().to_string()),
                None => after
                    .split(|c: char| c.is_whitespace() || c == '>')
                    .next()
                    .map(|s| s.trim().to_string()),
            };
        }
        rest = &rest[i + key.len()..];
    }
    None
}

/// 页面里某类开始标签的属性串列表（`<input …>` → `「type="hidden" name="x"」`）。
fn tags(html: &str, name: &str) -> Vec<String> {
    let open = format!("<{name}");
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find(&open) {
        let tail = &rest[i + open.len()..];
        let Some(gt) = tail.find('>') else { break };
        out.push(tail[..gt].to_string());
        rest = &tail[gt + 1..];
    }
    out
}

fn inputs(html: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for tag in tags(html, "input") {
        let Some(name) = attr(&tag, "name") else { continue };
        if name.is_empty() {
            continue;
        }
        let kind = attr(&tag, "type").unwrap_or_default().to_lowercase();
        if kind == "checkbox" || kind == "radio" || kind == "button" || kind == "submit" {
            continue;
        }
        let v = attr(&tag, "value").unwrap_or_default();
        if let Some(slot) = out.iter_mut().find(|(k, _)| *k == name) {
            slot.1 = v;
        } else {
            out.push((name, v));
        }
    }
    out
}

fn looks_like_client(html: &str) -> bool {
    html.contains("xxk_client") || html.contains("xkSubmit") || html.contains("selectKpCourseId")
}

fn batch_name(html: &str) -> String {
    let Some(i) = html.find("<title>") else { return String::new() };
    let tail = &html[i + 7..];
    let end = tail.find("</title>").unwrap_or(tail.len().min(120));
    cell_text(&tail[..end])
}

/// 表头里的列名对应哪个字段。按包含匹配，页面在列名后加单位也认。
pub fn field_of(head: &str) -> Option<&'static str> {
    let h = head.trim();
    let hit = |parts: &[&str]| parts.iter().any(|p| h.contains(p));
    if hit(&["编号", "代码"]) {
        return Some("code");
    }
    if hit(&["课程名称", "科目"]) || h == "课程" {
        return Some("name");
    }
    if hit(&["教师", "老师", "授课人"]) {
        return Some("teacher");
    }
    if hit(&["学分"]) {
        return Some("credit");
    }
    if hit(&["学时"]) {
        return Some("hours");
    }
    if hit(&["校区", "上课地", "地点", "场地", "教室"]) {
        return Some("campus");
    }
    if hit(&["时间", "节次", "时段"]) {
        return Some("time");
    }
    if hit(&["开课院", "开课学院", "开课部门", "开课单位", "学院", "院系"]) {
        return Some("dept");
    }
    if hit(&["专业"]) {
        return Some("major");
    }
    if hit(&["班级", "面向", "教学班", "上课班"]) {
        return Some("classes");
    }
    None
}
fn row_filled(row: &[String]) -> usize {
    row.iter().filter(|c| !c.trim().is_empty()).count()
}

/// 把整页拆成 table 片段（不嵌套表格时就是一段）。
fn tables(html: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<table") {
        let tail = &rest[i..];
        let Some(end) = tail.find("</table>") else { break };
        out.push(&tail[..end]);
        rest = &tail[end + 8..];
    }
    out
}

/// 表格的表头行：优先 <thead> 里的那一行，没有就找第一行「大部分单元格是列名」的。
fn header_cells(tbl: &str) -> Vec<String> {
    if let Some(i) = tbl.find("<thead") {
        let tail = &tbl[i..];
        let seg = tail.split("</thead>").next().unwrap_or(tail);
        let rows = crate::edu::table_rows(seg);
        if let Some(r) = rows.into_iter().find(|r| row_filled(r) >= 3) {
            return r;
        }
    }
    for row in crate::edu::table_rows(tbl) {
        let hits = row.iter().filter(|c| field_of(c).is_some()).count();
        if row_filled(&row) >= 3 && hits >= 2 {
            return row;
        }
    }
    Vec::new()
}

/// 课程 id：强智在每行的勾选框 `value` 或行 `id="c_101"` 上带。
/// 勾选框与行按出现顺序一一对应，所以先从原文取一遍顺序，再按行序号配上。
fn row_ids(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // 1) 可见勾选框：<input type=checkbox name="ids" value="101"
    let mut rest = body;
    while let Some(i) = rest.find("<input") {
        let tail = &rest[i + 7..];
        let Some(gt) = tail.find('>') else { break };
        let tag = &tail[..gt];
        let kind = attr(tag, "type").unwrap_or_default().to_lowercase();
        let name = attr(tag, "name").unwrap_or_default();
        let value = attr(tag, "value").unwrap_or_default();
        if kind == "checkbox" && name == "ids" && !value.is_empty() && value.chars().all(|c| c.is_ascii_digit()) {
            out.push(value);
        }
        rest = &tail[gt + 1..];
    }
    if !out.is_empty() {
        return out;
    }
    // 2) 行级 id：<tr id="c_101">；<tr id="101">
    let mut rest = body;
    while let Some(i) = rest.find("<tr") {
        let tail = &rest[i + 3..];
        let Some(gt) = tail.find('>') else { break };
        let tag = &tail[..gt];
        let id = attr(tag, "id").unwrap_or_default();
        let digits: String = id.chars().filter(|c| c.is_ascii_digit()).collect();
        out.push(digits);
        rest = &tail[gt + 1..];
    }
    out
}
/// 已经选上的课程 id：勾选态、行样式类、「已选」标记三种写法都认。
fn chosen_ids(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    for tag in tags(body, "input") {
        let kind = attr(&tag, "type").unwrap_or_default().to_lowercase();
        let value = attr(&tag, "value").unwrap_or_default();
        if kind != "checkbox" || !value.chars().all(|c| c.is_ascii_digit() || c == ',') || value.is_empty() {
            continue;
        }
        let checked = tag.split_whitespace().any(|w| w == "checked" || w == "checked=\"checked\"" || w == "checked='checked'");
        if checked {
            add(value);
        }
    }
    for tag in tags(body, "tr") {
        let cls = attr(&tag, "class").unwrap_or_default();
        if cls.contains("checked") || cls.contains("selected") || cls.contains("chosen") || cls.contains("active") {
            let digits: String = attr(&tag, "id").unwrap_or_default().chars().filter(|c| c.is_ascii_digit()).collect();
            add(digits);
        }
    }
    for head in ["remindKc(", "已选(", "已选（"] {
        let mut rest = body;
        while let Some(i) = rest.find(head) {
            let tail = &rest[i + head.len()..];
            let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            add(digits);
            rest = tail;
        }
    }
    out
}

/// 课程表格：表头 + 数据行。认不出课程列时返回空，由调用方按页面正文兜底。
pub fn course_table(html: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let ids = row_ids(html);
    for tbl in tables(html) {
        let head = header_cells(tbl);
        if head.is_empty() {
            continue;
        }
        let mut rows: Vec<Vec<String>> = Vec::new();
        for row in crate::edu::table_rows(tbl) {
            if row == head || row_filled(&row) < 2 {
                continue;
            }
            let joined = row.join(" ");
            if joined.contains("未查询到数据") || joined.contains("暂无数据") || joined.contains("请选择") {
                continue;
            }
            if row.iter().filter(|c| field_of(c).is_some()).count() >= 2 && row_filled(&row) >= 3 {
                continue;
            }
            rows.push(row);
        }
        if !rows.is_empty() {
            let _ = &ids;
            return (head, rows);
        }
    }
    (Vec::new(), Vec::new())
}

fn row_of(head: &[String], cells: &[String], id: &str) -> PickRow {
    let mut r = PickRow { id: id.to_string(), ..Default::default() };
    for (i, h) in head.iter().enumerate() {
        let Some(f) = field_of(h) else { continue };
        let Some(v) = cells.get(i).map(|c| c.trim().to_string()) else { continue };
        match f {
            "code" => r.code = v,
            "name" => r.name = v,
            "teacher" => r.teacher = v,
            "credit" => r.credit = v,
            "hours" => r.hours = v,
            "campus" => {
                if v.contains("周") || v.contains("节") {
                    r.time = join(&r.time, &v);
                } else {
                    r.campus = v;
                }
            }
            "time" => r.time = join(&r.time, &v),
            "dept" => r.dept = v,
            "major" => r.major = v,
            "classes" => r.classes = v,
            _ => {}
        }
    }
    for (i, h) in head.iter().enumerate() {
        if field_of(h).is_some() {
            continue;
        }
        let Some(v) = cells.get(i) else { continue };
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        r.extra.push((h.trim().to_string(), v.to_string()));
    }
    if cells.len() > head.len() {
        for c in cells.iter().skip(head.len()) {
            let v = c.trim();
            if !v.is_empty() {
                r.rest.push(v.to_string());
            }
        }
    }
    if r.name.is_empty() {
        r.name = cells
            .iter()
            .find(|c| !c.trim().is_empty() && !c.trim().chars().all(|ch| ch.is_ascii_digit()))
            .map(|c| c.trim().to_string())
            .unwrap_or_default();
    }
    r
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else if b.is_empty() {
        a.to_string()
    } else {
        format!("{a} {b}")
    }
}
fn student_info(html: &str) -> Vec<(String, String)> {
    let named = [
        ("xnxq01id", "学期"),
        ("jx0502zbid", "选课轮次"),
        ("xkkxid", "选课类别"),
        ("ssnj", "年级"),
        ("zyid", "专业"),
        ("jgxyid", "院系"),
        ("xb", "性别"),
    ];
    let all = inputs(html);
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, label) in named {
        if let Some((_, v)) = all.iter().find(|(k, _)| k == key) {
            if !v.is_empty() {
                out.push((label.to_string(), v.clone()));
            }
        }
    }
    out
}

/// 解析选课客户端整页。
pub fn parse_page(html: &str, batch: &str) -> SelectCourse {
    let params = inputs(html);
    let batch = if batch.trim().is_empty() {
        params
            .iter()
            .find(|(k, _)| k == "batchId")
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    } else {
        batch.trim().to_string()
    };
    let (head, rows) = course_table(html);
    let ids = row_ids(html);
    let mut items = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        // 勾选框数量与数据行数量对不上时（比如某些行没有勾选框）不能硬套序号。
        let id = if ids.len() == rows.len() { ids[i].clone() } else { String::new() };
        items.push(row_of(&head, row, &id));
    }
    SelectCourse {
        batch,
        batch_name: batch_name(html),
        params,
        items,
        chosen: chosen_ids(html),
        stu: student_info(html),
        ready: looks_like_client(html),
        text: leftover_text(html),
    }
}

fn leftover_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut in_script = false;
    let mut rest = html;
    while !rest.is_empty() {
        let lower = rest.get(..8).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        if rest.starts_with('<') && lower.starts_with("<script") {
            in_script = true;
        }
        if rest.starts_with('<') && rest.get(..9).map_or(false, |s| s.eq_ignore_ascii_case("</script")) {
            in_script = false;
        }
        let Some(c) = rest.chars().next() else { break };
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag && !in_script => out.push(c),
            _ => {}
        }
        rest = &rest[c.len_utf8()..];
    }
    cell_text(&out).chars().take(600).collect()
}

/// 把服务端回话变成一句能看懂的结果（强智回纯文本或一段 alert）。
pub fn verdict(body: &str, pick: bool) -> String {
    let text = cell_text(&strip_script(body));
    let low = text.to_lowercase();
    let ok_word = if pick { "选课成功" } else { "退课成功" };
    if text.contains("成功") || (low.contains("success") && !low.contains("false")) {
        return ok_word.to_string();
    }
    if text.is_empty() {
        return "服务端没有回话，回到列表确认结果".to_string();
    }
    let brief: String = text.chars().take(120).collect();
    if text.contains("已经选") || text.contains("已选过") {
        return format!("这门课已经选过（{brief}）");
    }
    if text.contains("名额") || text.contains("人数") || text.contains("已满") || text.contains("容量") || text.contains("限选") {
        return format!("课程已满或超出人数限制（{brief}）");
    }
    if text.contains("冲突") {
        return format!("没有通过：课表冲突（{brief}）");
    }
    if text.contains("未开放") || text.contains("不能") || text.contains("无法") || text.contains("禁止") || text.contains("不允许") || text.contains("限制") {
        return format!("学校不允许这次操作（{brief}）");
    }
    brief
}

/// 服务端用脚本（alert / location）回话时，文字在引号里；纯 HTML 回话时，文字在标签外。
fn strip_script(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let lower = rest.to_lowercase();
        let Some(i) = lower.find("<script") else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let ltail = tail.to_lowercase();
        let Some(e) = ltail.find("</script>") else {
            out.push_str(&script_strings(tail));
            return out;
        };
        out.push_str(&script_strings(&tail[..e]));
        rest = &tail[e + 9..];
    }
}

fn script_strings(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(['\'', '"']) {
        let q = rest.as_bytes()[i] as char;
        let after = &rest[i + 1..];
        match after.find(q) {
            Some(e) => {
                out.push(' ');
                out.push_str(&after[..e]);
                out.push(' ');
                rest = &after[e + 1..];
            }
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><head><title>2026-2027-1 学期公共选修课（第一轮）选课</title></head><body>
<form name="form1" method="post" action="/jsxsd/xkkp/xxk_client.jsp">
<input type="hidden" name="batchId" value="20261207143000123456"/>
<input type="hidden" name="xnxq01id" value="2026-2027-1"/>
<input type="hidden" name="jx0502zbid" value="7AB2"/>
<input type="hidden" name="xb" value="女"/>
<input type="button" value="选课" onclick='xkSubmit(1)'/>
<table class="Nsb_r_list Nsb_table">
<thead><tr><th><input type="checkbox" onclick='checkAll(this)'/></th><th>序号</th><th>课程编号</th><th>课程名称</th><th>学分</th><th>学时</th><th>授课教师</th><th>开课院系</th><th>上课时间</th><th>校区</th><th>面向对象</th><th>操作</th></tr></thead>
<tbody>
<tr id="c_101"><td><input type="checkbox" name="ids" value="101"/></td><td>1</td><td>M1001</td><td>医学伦理学</td><td>1.0</td><td>16</td><td>张三</td><td>人文学院</td><td>周三第1-2节</td><td>番禺</td><td>全校</td><td><a href=# onclick='select(101)'>选课</a></td></tr>
<tr id="c_102" class="checked"><td><input type="checkbox" name="ids" value="102" checked/></td><td>2</td><td>M1002</td><td>医学文献检索</td><td>1.5</td><td>24</td><td>李四</td><td>图书馆</td><td>周四第3-4节</td><td>越秀</td><td>23生物技术</td><td><a href=# onclick='notSelect(102)'>退课</a></td></tr>
</tbody></table>
</form></body></html>"#;

    #[test]
    fn page_parses_courses_and_batch() {
        let s = parse_page(PAGE, "");
        assert!(s.ready);
        assert_eq!(s.batch, "20261207143000123456");
        assert!(s.batch_name.contains("公共选修课"), "{}", s.batch_name);
        assert_eq!(s.items.len(), 2);
        let a = &s.items[0];
        assert_eq!(a.id, "101");
        assert_eq!(a.code, "M1001");
        assert_eq!(a.name, "医学伦理学");
        assert_eq!(a.teacher, "张三");
        assert_eq!(a.credit, "1.0");
        assert_eq!(a.hours, "16");
        assert_eq!(a.time, "周三第1-2节");
        assert_eq!(a.dept, "人文学院");
        assert_eq!(a.campus, "番禺");
        assert_eq!(a.classes, "全校");
        assert_eq!(s.items[1].name, "医学文献检索");
        assert_eq!(s.chosen, vec!["102".to_string()]);
        assert!(s.params.iter().any(|(k, v)| k == "batchId" && v == "20261207143000123456"));
        assert!(s.stu.iter().any(|(k, v)| k == "学期" && v == "2026-2027-1"));
    }

    #[test]
    fn form_carries_hidden_fields_once() {
        let s = parse_page(PAGE, "");
        let f = form(&s, &Query::default(), None);
        assert_eq!(f.iter().filter(|(k, _)| *k == "batchId").count(), 1);
        assert_eq!(
            f.iter().find(|(k, _)| *k == "batchId").map(|(k, v)| (k.as_str(), v.as_str())),
            Some(("batchId", "20261207143000123456")),
        );
        assert!(f.iter().any(|(k, _)| *k == "jx0502zbid"));
        let f2 = form(&s, &Query { kcmc: "检索".into(), ..Default::default() }, None);
        assert!(f2.iter().any(|(k, v)| *k == "kcmc" && v == "检索"));
        let f3 = form(&s, &Query::default(), Some(&["102".to_string()]));
        assert!(f3.iter().any(|(k, v)| *k == "ids" && v == "102"));
        assert!(f3.iter().any(|(k, v)| *k == "changeSelId" && v == "102"));
    }

    #[test]
    fn form_adds_batch_when_page_lacks_it() {
        let s = parse_page("<html><body>xxk_client</body></html>", "987");
        let f = form(&s, &Query::default(), None);
        assert!(f.iter().any(|(k, v)| *k == "batchId" && v == "987"));
    }

    #[test]
    fn verdict_maps_common_replies() {
        assert_eq!(verdict("<script>alert('选课成功！')</script>", true), "选课成功");
        assert_eq!(verdict("退选成功！", false), "退课成功");
        assert!(verdict("该课程人数已满", true).contains("人数"));
        assert!(verdict("上课时间冲突", true).contains("冲突"));
        assert!(verdict("[{\"code\":0,\"msg\":\"x\"}]", true).contains("code"));
    }

    #[test]
    fn attr_matches_whole_name() {
        assert_eq!(attr(" data-id=\"9\" id='7'", "id").as_deref(), Some("7"));
        assert_eq!(attr(" type=checkbox value=12 checked", "value").as_deref(), Some("12"));
        assert_eq!(attr("", "id"), None);
    }

    #[test]
    fn unready_page_is_not_a_list() {
        let s = parse_page("<html><body>选课未开放</body></html>", "123");
        assert!(!s.ready);
        assert!(s.items.is_empty());
        assert!(!s.text.is_empty());
    }

    #[test]
    fn legacy_result_table_is_not_courses() {
        let html = r#"<table><tr><th>序号</th><th>选课名称</th><th>选课类别</th></tr><tr><td>1</td><td>专业选修课</td><td>预选</td></tr></table>"#;
        let s = parse_page(html, "1");
        assert!(s.items.is_empty());
    }
}