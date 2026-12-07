//! xlsx 课程表：从教务处《公共选修课选课表》里读出课程清单。
//!
//! 只读 `.xlsx`（zip + XML）。`.xls`（BIFF8，OLE 复合文档）这里不解析：那种格式没有可靠
//! 的纯文本路径，硬解容易读出一堆乱码，界面上提示另存为 xlsx。

use std::collections::HashMap;
use std::io::Read;

/// 一门课。`row` 是它在表里的行号（1 起），点「去抢课」时按它回查另一张表的对应行。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetCourse {
    pub row: usize,
    pub code: String,
    pub name: String,
    pub teacher: String,
    pub credit: String,
    pub hours: String,
    pub dept: String,
    pub major: String,
    pub classes: String,
    pub time: String,
    pub campus: String,
    /// 课程类别（通选课类别 1 / 2 这类列），给校规校验用。
    pub category: String,
    /// 其它列：表头 → 值。
    pub extra: Vec<(String, String)>,
}

/// 刚读进来的表：解析前先给用户看一眼。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetPreview {
    pub sheet: String,
    pub header_row: usize,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
}

pub fn detect(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"PK") {
        "xlsx"
    } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        "xls"
    } else {
        "unknown"
    }
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=");
    let mut rest = tag;
    while let Some(i) = rest.find(&key) {
        let ok = rest[..i].chars().next_back().map_or(true, |c| c.is_whitespace());
        if ok {
            let after = &rest[i + key.len()..];
            let q = after.chars().next().filter(|c| *c == '"' || *c == char39());
            return match q {
                Some(q) => after[1..].split(q).next().map(|s| s.to_string()),
                None => after.split(|c: char| c.is_whitespace() || c == '/' || c == '>').next().map(|s| s.to_string()),
            };
        }
        rest = &rest[i + key.len()..];
    }
    None
}

fn text_of(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("<t") {
        let tail = &rest[i..];
        let Some(gt) = tail.find('>') else { break };
        // <t/> 是空文本；<t xml:space="preserve"> 才要内容。
        if tail[..gt].ends_with('/') {
            rest = &tail[gt + 1..];
            continue;
        }
        let body = &tail[gt + 1..];
        let end = body.find("</t>").unwrap_or(body.len());
        out.push_str(&unescape(&body[..end]));
        rest = &body[end..];
    }
    out
}

fn char39() -> char {
    char::from(39u8)
}

fn unescape(s: &str) -> String {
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
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some(char39()),
            "nbsp" => Some(' '),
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

/// 共享字符串表：<si> 里可能有好几段 <r><t>，拼起来才对。
fn shared_strings(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<si") {
        let tail = &rest[i..];
        let Some(end) = tail.find("</si>") else { break };
        out.push(text_of(&tail[..end]));
        rest = &tail[end + 5..];
    }
    out
}

/// `A1` / `AB12` → 列号（0 起）与行号（1 起）。
pub fn split_ref(r: &str) -> (usize, usize) {
    let mut col = 0usize;
    let mut row = String::new();
    for c in r.chars() {
        if c.is_ascii_alphabetic() {
            col = col * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
        } else if c.is_ascii_digit() {
            row.push(c);
        } else {
            break;
        }
    }
    (col.saturating_sub(1), row.parse().unwrap_or(0))
}

pub type Grid = Vec<(usize, Vec<String>)>;

fn parse_sheet(xml: &str, shared: &[String]) -> Grid {
    let mut grid: Grid = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<row") {
        let tail = &rest[i..];
        let Some(gt) = tail.find('>') else { break };
        let tag = &tail[..gt];
        let rowno = attr(tag, "r").and_then(|s| s.parse::<usize>().ok()).unwrap_or(grid.len() + 1);
        let body_end = tail.find("</row>").unwrap_or(tail.len());
        let body = &tail[gt + 1..body_end.max(gt + 1)];
        let mut cells: Vec<(usize, String)> = Vec::new();
        let mut crefs = body;
        let mut next_col = 0usize;
        while let Some(ci) = crefs.find("<c") {
            let ctail = &crefs[ci..];
            let Some(cgt) = ctail.find('>') else { break };
            let ctag = &ctail[..cgt];
            let (col, _) = attr(ctag, "r").map(|r| split_ref(&r)).unwrap_or((next_col, 0));
            let t = attr(ctag, "t").unwrap_or_default();
            let selfclose = ctag.ends_with('/');
            let v = if selfclose {
                String::new()
            } else {
                let cbody = &ctail[cgt + 1..];
                let cend = cbody.find("</c>").unwrap_or(cbody.len());
                let inner = &cbody[..cend];
                match t.as_str() {
                    "s" => {
                        let raw = text_of(&inner.replace("<v>", "<t>").replace("</v>", "</t>"));
                        raw.trim().parse::<usize>().ok().and_then(|k| shared.get(k).cloned()).unwrap_or_default()
                    }
                    "inlineStr" => text_of(inner),
                    _ => text_of(&inner.replace("<v>", "<t>").replace("</v>", "</t>")),
                }
            };
            cells.push((col, tidy(&v)));
            next_col = col + 1;
            crefs = &ctail[cgt + 1..];
        }
        let width = cells.iter().map(|(c, _)| c + 1).max().unwrap_or(0);
        let mut row = vec![String::new(); width];
        for (c, v) in cells {
            if c < row.len() {
                row[c] = v;
            }
        }
        grid.push((rowno, row));
        rest = &tail[body_end.max(gt + 1)..];
    }
    grid
}

/// 单元格里的换行、连续空白、多余空格统一成单空格；首尾去空。
pub fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// 打开 xlsx：返回（工作表名, 网格），按工作簿顺序。
pub fn read_workbook(bytes: &[u8]) -> Result<Vec<(String, Grid)>, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("不是有效的 xlsx（{e}）"))?;
    let mut files: HashMap<String, String> = HashMap::new();
    for i in 0..zip.len() {
        let Ok(mut f) = zip.by_index(i) else { continue };
        let name = f.name().trim_start_matches('/').to_string();
        if !(name.ends_with(".xml") || name.ends_with(".rels")) {
            continue;
        }
        let mut s = String::new();
        if f.read_to_string(&mut s).is_err() {
            continue;
        }
        files.insert(name, s);
    }
    let shared = files.get("xl/sharedStrings.xml").map(|x| shared_strings(x)).unwrap_or_default();
    let mut order: Vec<(String, String)> = Vec::new();
    if let Some(wb) = files.get("xl/workbook.xml") {
        let mut rest = wb.as_str();
        let mut idx = 0;
        while let Some(i) = rest.find("<sheet ") {
            let tail = &rest[i..];
            let Some(gt) = tail.find('>') else { break };
            let tag = &tail[..gt];
            let name = attr(tag, "name").unwrap_or_else(|| format!("工作表{}", idx + 1));
            let rid = attr(tag, "r:id").or_else(|| attr(tag, ":id")).unwrap_or_default();
            order.push((name, rid));
            idx += 1;
            rest = &tail[gt + 1..];
        }
    }
    // 工作表顺序以 workbook.xml 的关系表为准；拿不到就按 xl/worksheets/ 里的文件名排。
    let rels = files.get("xl/_rels/workbook.xml.rels").map(|s| s.as_str()).unwrap_or("");
    let mut targets: Vec<String> = Vec::new();
    for (_, rid) in &order {
        let key = format!("Id=\"{rid}\"");
        let t = rels.find(&key).and_then(|i| {
            let tail = &rels[i..];
            let end = tail.find('>').unwrap_or(tail.len());
            attr(&tail[..end], "Target").map(|t| t.trim_start_matches('/').to_string())
        });
        targets.push(match t {
            Some(t) if t.starts_with("xl/") => t,
            Some(t) => format!("xl/{t}"),
            None => String::new(),
        });
    }
    if targets.iter().all(|t| t.is_empty()) {
        let mut sheets: Vec<String> = files.keys().filter(|k| k.starts_with("xl/worksheets/")).cloned().collect();
        sheets.sort();
        targets = sheets;
    }
    let mut out = Vec::new();
    for (i, t) in targets.iter().enumerate() {
        let Some(xml) = files.get(t) else { continue };
        let name = order.get(i).map(|(n, _)| n.clone()).unwrap_or_else(|| format!("工作表{}", i + 1));
        out.push((name, parse_sheet(xml, &shared)));
    }
    if out.is_empty() {
        return Err("xlsx 里没有读到工作表".into());
    }
    Ok(out)
}

fn nonempty(cells: &[String]) -> usize {
    cells.iter().filter(|c| !c.trim().is_empty()).count()
}

/// 表头所在行：前 30 行里「带课程关键词」最多的一行（至少两个不同关键词）。
pub fn header_row(grid: &Grid) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (i, (_, row)) in grid.iter().enumerate().take(30) {
        let hits = row.iter().filter(|c| field_of(c).is_some()).count();
        let kinds = row.iter().filter_map(|c| field_of(c)).filter(|f| f.ne(&"code")).count();
        if nonempty(row) < 3 || kinds < 2 {
            continue;
        }
        if best.map_or(true, |(_, h)| hits > h) {
            best = Some((i, hits));
        }
    }
    best.map(|(i, _)| i)
}
/// 表头里的列名认成哪个字段。按包含匹配，列名后面带单位也认。
pub fn field_of(head: &str) -> Option<&'static str> {
    let h = head.trim();
    let hit = |parts: &[&str]| parts.iter().any(|p| h.contains(p));
    if hit(&["编号", "代码"]) {
        return Some("code");
    }
    if hit(&["课程名称", "科目", "课程"]) && !hit(&["类别", "性质", "学时", "学分"]) {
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
    if hit(&["校区"]) {
        return Some("campus");
    }
    if hit(&["时间", "节次", "周次", "上课"]) && !hit(&["学时"]) {
        return Some("time");
    }
    if hit(&["开课院", "开课学院", "开课部门", "开课单位", "学院", "院系"]) {
        return Some("dept");
    }
    if hit(&["类别"]) {
        return Some("category");
    }
    if hit(&["专业"]) {
        return Some("major");
    }
    if hit(&["班级", "面向", "教学班", "上课班", "限选", "年级", "对象"]) {
        return Some("classes");
    }
    if hit(&["序号"]) {
        return Some("seq");
    }
    None
}

/// 先给界面上屏看的预览：自动挑出最像课程表的一张与它的表头行。
pub fn preview(books: &[(String, Grid)]) -> SheetPreview {
    for (name, grid) in books {
        let Some(h) = header_row(grid) else { continue };
        let headers: Vec<String> = grid[h].1.iter().map(|c| tidy(c)).collect();
        let rows: Vec<Vec<String>> = grid
            .iter()
            .skip(h + 1)
            .filter(|(_, r)| nonempty(r) >= 2)
            .map(|(_, r)| r.clone())
            .take(400)
            .collect();
        return SheetPreview {
            sheet: name.clone(),
            header_row: grid[h].0,
            headers,
            total_rows: rows.len(),
            rows,
        };
    }
    SheetPreview {
        sheet: books.first().map(|(n, _)| n.clone()).unwrap_or_default(),
        ..Default::default()
    }
}

/// 按表头解析课程。`header_row` 传 0 表示自动找。
pub fn parse_courses(grid: &Grid, head_row: usize) -> Result<Vec<SheetCourse>, String> {
    let idx = if head_row == 0 {
        header_row(grid).ok_or("表里找不到表头（要有课程名称这类列）".to_string())?
    } else {
        grid.iter().position(|(r, _)| *r == head_row).ok_or(format!("表里没有第 {head_row} 行"))?
    };
    let headers = &grid[idx].1;
    let mut out = Vec::new();
    for (rowno, row) in grid.iter().skip(idx + 1) {
        if nonempty(row) < 2 {
            continue;
        }
        let mut c = SheetCourse { row: *rowno, ..Default::default() };
        let mut has_name = false;
        for (i, h) in headers.iter().enumerate() {
            let Some(v) = row.get(i).map(|s| s.trim().to_string()) else { continue };
            if v.is_empty() {
                continue;
            }
            match field_of(h) {
                Some("code") => c.code = v,
                Some("name") => {
                    c.name = v;
                    has_name = true;
                }
                Some("teacher") => c.teacher = v,
                Some("credit") => c.credit = v,
                Some("hours") => c.hours = v,
                Some("campus") => c.campus = v,
                Some("time") => c.time = join(&c.time, &v),
                Some("dept") => c.dept = v,
                Some("category") => c.category = join(&c.category, &v),
                Some("major") => c.major = v,
                Some("classes") => c.classes = v,
                Some("seq") | Some(_) => {}
                _ => {
                    let k = tidy(h);
                    if !k.is_empty() && !c.extra.iter().any(|(n, _)| *n == k) {
                        c.extra.push((k, v));
                    }
                }
            }
        }
        // 合计行、说明行没有课程名，不算课程。
        if !has_name || c.name.contains("合计") || c.name.contains("备注") {
            continue;
        }
        out.push(c);
    }
    if out.is_empty() {
        return Err("这张表里没解析出课程".to_string());
    }
    Ok(out)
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
#[cfg(test)]
mod tests {
    use super::*;

    fn grid(rows: &[(usize, &[&str])]) -> Grid {
        rows.iter().map(|(n, r)| (*n, r.iter().map(|s| s.to_string()).collect())).collect()
    }

    #[test]
    fn split_ref_reads_column_and_row() {
        assert_eq!(split_ref("A1"), (0, 1));
        assert_eq!(split_ref("Z9"), (25, 9));
        assert_eq!(split_ref("AB12"), (27, 12));
    }

    #[test]
    fn shared_strings_join_runs() {
        let xml = r#"<sst><si><t>课程</t></si><si><r><t>医</t></r><r><t>学</t></r><r><t>&amp;伦理</t></r></si><si><t/></si></sst>"#;
        assert_eq!(shared_strings(xml), vec!["课程".to_string(), "医学&伦理".to_string(), String::new()]);
    }

    #[test]
    fn header_row_skips_title_lines() {
        let g = grid(&[
            (1, &["2027年春季学期公共选修课选课表"]),
            (2, &["序号", "课程编号", "课程名称", "学分", "学时", "开课院系"]),
            (3, &["1", "M1001", "医学伦理学", "1", "16", "人文学院"]),
        ]);
        assert_eq!(header_row(&g), Some(1));
    }

    #[test]
    fn parse_courses_maps_columns() {
        let g = grid(&[
            (1, &["序号", "课程编号", "课程名称", "学分", "学时", "授课教师", "开课院系", "校区", "上课时间", "备注"]),
            (2, &["1", "M1001", "医学伦理学", "1", "16", "张三", "人文学院", "番禺", "周三 3-4 节", " "]),
            (3, &["", "", "合计", "1", "16", "", "", "", "", ""]),
            (4, &["2", "M1002", "医学文献检索", "1.5", "24", "李四", "图书馆", "越秀", "周四 5-6 节", "限 24 级"]),
        ]);
        let cs = parse_courses(&g, 1).unwrap();
        assert_eq!(cs.len(), 2);
        assert_eq!(cs[0].row, 2);
        assert_eq!(cs[0].code, "M1001");
        assert_eq!(cs[0].name, "医学伦理学");
        assert_eq!(cs[0].teacher, "张三");
        assert_eq!(cs[0].dept, "人文学院");
        assert_eq!(cs[0].campus, "番禺");
        assert_eq!(cs[0].time, "周三 3-4 节");
        assert_eq!(cs[0].extra, vec![("备注".to_string(), String::new())].into_iter().filter(|_| false).collect::<Vec<_>>());
        assert_eq!(cs[1].name, "医学文献检索");
        assert!(cs[1].extra.iter().any(|(k, v)| k == "备注" && v == "限 24 级"));
    }

    #[test]
    fn parse_courses_without_header_fails_cleanly() {
        let g = grid(&[(1, &["说明", "本表仅供参考"])]);
        assert!(parse_courses(&g, 0).is_err());
    }

    #[test]
    fn detect_marks_legacy_biff() {
        assert_eq!(detect(b"PK\x03\x04"), "xlsx");
        assert_eq!(detect(&[0xD0, 0xCF, 0x11, 0xE0]), "xls");
        assert_eq!(detect(b"hello"), "unknown");
    }

    #[test]
    fn field_keeps_category_apart_from_name() {
        assert_eq!(field_of("通选课类别1"), Some("category"));
        assert_eq!(field_of("课程名称"), Some("name"));
        assert_eq!(field_of("课程类别"), Some("category"));
    }

    #[test]
    fn real_xlsx_roundtrip() {
        // 现场拼一个最小 xlsx：共享字符串 + 一张工作表，确认 zip/关系表/单元格三条路都通。
        use std::io::Write;
        let mut buf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opt = zip::write::SimpleFileOptions::default();
            let mut put = |name: &str, body: &str, z: &mut zip::ZipWriter<std::io::Cursor<&mut Vec<u8>>>| {
                z.start_file::<_, ()>(name, opt).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            };
            put("xl/workbook.xml", r#"<workbook xmlns:r="r"><sheets><sheet name="选课表" sheetId="1" r:id="rId1"/></sheets></workbook>"#, &mut z);
            put("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#, &mut z);
            put("xl/sharedStrings.xml", r#"<sst><si><t>序号</t></si><si><t>课程编号</t></si><si><t>课程名称</t></si><si><t>学分</t></si><si><t>开课院系</t></si><si><t>医学伦理学</t></si><si><t>人文学院</t></si><si><t>全校</t></si></sst>"#, &mut z);
            put("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData>
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c><c r="D1" t="s"><v>3</v></c><c r="E1" t="s"><v>4</v></c></row>
<row r="2"><c r="A2"><v>1</v></c><c r="B2" t="inlineStr"><is><t>M1001</t></is></c><c r="C2" t="s"><v>5</v></c><c r="D2"><v>1</v></c><c r="E2" t="s"><v>6</v></c></row>
<row r="3"><c r="A3"><v>2</v></c><c r="B3" t="inlineStr"><is><t>M1002</t></is></c><c r="C3" t="inlineStr"><is><t>医学文献检索</t></is></c><c r="D3"><v>1.5</v></c><c r="E3" t="s"><v>7</v></c></row>
</sheetData></worksheet>"#, &mut z);
            z.finish().unwrap();
        }
        let books = read_workbook(&buf).unwrap();
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].0, "选课表");
        let pv = preview(&books);
        assert_eq!(pv.headers[2], "课程名称");
        let cs = parse_courses(&books[0].1, 0).unwrap();
        assert_eq!(cs.len(), 2);
        assert_eq!(cs[0].name, "医学伦理学");
        assert_eq!(cs[0].code, "M1001");
        assert_eq!(cs[1].credit, "1.5");
        assert_eq!(cs[1].name, "医学文献检索");
    }
}
