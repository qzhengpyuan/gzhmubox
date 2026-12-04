//! 首页用的「静态校园信息」：图书馆开放时间、办公电话、交通指引、校历图。
//!
//! 这几样都来自学校公开页面（www / lib / hqc），校外直连就能取到，不需要教务会话；
//! 一律「先看本地缓存是否过期 → 取网 → 成功写缓存 → 失败回落缓存」，
//! 免得遇上学校维护窗口时首页整块空白（2026-12-03 上午就整站 483 过）。

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// 缓存格式版本：解析逻辑换了就加一，旧文件直接作废。
const CACHE_V: u32 = 1;

fn stamp() -> String {
    chrono::Local::now().format("%m-%d %H:%M").to_string()
}

fn cache_path(kind: &str) -> std::path::PathBuf {
    crate::paths::file(&format!("cache-campus-{kind}.json"))
}

fn read_cache<T: DeserializeOwned>(kind: &str) -> Option<crate::edu::Cached<T>> {
    let raw = std::fs::read_to_string(cache_path(kind)).ok()?;
    let c: crate::edu::Cached<T> = serde_json::from_str(&raw).ok()?;
    if c.v != CACHE_V {
        return None;
    }
    Some(c)
}

fn write_cache<T: Serialize>(kind: &str, data: &T) -> String {
    let s = stamp();
    let c = crate::edu::Cached { data, cached: false, cached_at: s.clone(), v: CACHE_V };
    if let Ok(txt) = serde_json::to_string(&c) {
        let _ = std::fs::write(cache_path(kind), txt);
    }
    s
}

/// 缓存文件多久没动过（秒）。用文件时间而不是 cached_at 字符串，后者没有年份。
fn age_secs(kind: &str) -> Option<u64> {
    let m = std::fs::metadata(cache_path(kind)).ok()?;
    let t = m.modified().ok()?;
    t.elapsed().ok().map(|d| d.as_secs())
}

fn fresh(kind: &str, ttl: u64) -> bool {
    age_secs(kind).map(|a| a < ttl).unwrap_or(false)
}

async fn get(url: &str) -> Result<(u16, String), String> {
    let c = crate::http::async_builder()
        .user_agent("Mozilla/5.0 (gzhmubox)")
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| format!("HTTP 客户端初始化失败：{e}"))?;
    let r = c.get(url).send().await.map_err(|e| format!("请求失败：{e}"))?;
    let st = r.status().as_u16();
    let t = r.text().await.map_err(|e| format!("读取响应失败：{e}"))?;
    Ok((st, t))
}

async fn get_bytes(url: &str) -> Result<(u16, Vec<u8>), String> {
    let c = crate::http::async_builder()
        .user_agent("Mozilla/5.0 (gzhmubox)")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP 客户端初始化失败：{e}"))?;
    let r = c.get(url).send().await.map_err(|e| format!("请求失败：{e}"))?;
    let st = r.status().as_u16();
    let b = r.bytes().await.map_err(|e| format!("读取响应失败：{e}"))?;
    Ok((st, b.to_vec()))
}

// ---------------------------------------------------------------- 图书馆开放时间

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct LibRow {
    pub floor: String,
    pub area: String,
    pub weekday: String,
    pub weekend: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct LibCampus {
    pub campus: String,
    pub rows: Vec<LibRow>,
}

/// 把一段 HTML 里的表格按 rowspan/colspan 摊平成等宽网格。
/// 只用于图书馆那几张结构固定的表，不追求通用。
fn grid(rows: &[Vec<(String, usize, usize)>]) -> Vec<Vec<String>> {
    // colspan 要摊成多列（周末列的合并格只有这样才落得到第 4 列），
    // rowspan 要记进后面的行；之前用「按行顺序填空」的写法会漏列，实测只剩 1 行。
    let mut mat: Vec<Vec<Option<String>>> = Vec::new();
    for (r, cells) in rows.iter().enumerate() {
        if mat.len() <= r {
            mat.push(Vec::new());
        }
        let mut c = 0usize;
        for (text, rs, cs) in cells.iter() {
            let rs = (*rs).max(1);
            let cs = (*cs).max(1);
            while mat[r].get(c).map(|x| x.is_some()).unwrap_or(false) {
                c += 1;
            }
            for dr in 0..rs {
                let rr = r + dr;
                while mat.len() <= rr {
                    mat.push(Vec::new());
                }
                while mat[rr].len() < c + cs {
                    mat[rr].push(None);
                }
                for dc in 0..cs {
                    mat[rr][c + dc] = Some(text.clone());
                }
            }
            c += cs;
        }
    }
    mat.into_iter()
        .map(|line| {
            let mut v: Vec<String> = line.into_iter().map(|x| x.unwrap_or_default()).collect();
            while v.last().map(|s| s.is_empty()).unwrap_or(false) {
                v.pop();
            }
            v
        })
        .filter(|v| !v.is_empty())
        .collect()
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace('\u{3000}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn attr_num(attrs: &str, name: &str) -> usize {
    let low = attrs.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = low[from..].find(name) {
        let at = from + p;
        let after = &low[at + name.len()..];
        let rest = after.trim_start();
        if let Some(stripped) = rest.strip_prefix('=') {
            let v = stripped.trim_start_matches(['"', '\'']).trim_start();
            let digits: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
            return digits.parse().unwrap_or(1).max(1);
        }
        from = at + name.len();
    }
    1
}

fn tr_cells(chunk: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let low = chunk.to_ascii_lowercase();
    let mut from = 0usize;
    while let Some(p) = low[from..].find("<td") {
        let start = from + p;
        let Some(gt_rel) = low[start..].find('>') else { break };
        let open_end = start + gt_rel;
        let attrs = &chunk[start + 3..open_end];
        let rowspan = attr_num(attrs, "rowspan");
        let colspan = attr_num(attrs, "colspan");
        let end_rel = low[open_end..].find("</td>");
        match end_rel {
            Some(e) => {
                let text = strip_tags(&chunk[open_end + 1..open_end + e]);
                out.push((text, rowspan, colspan));
                from = open_end + e + 5;
            }
            None => break,
        }
    }
    out
}

pub fn parse_lib(html: &str) -> Vec<LibCampus> {
    let names = ["番禺总馆", "越秀分馆"];
    let mut out = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let Some(at) = html.find(name) else { continue };
        let end = match names.get(i + 1).and_then(|n| html.find(n)) {
            Some(e) => e,
            None => html.len(),
        };
        // 校区名在标题行里，真数据在紧随其后的那张内嵌表里：
        // 从标题往后找第一个 <table，否则会先把包裹它的外层的 <tr> 算成一行。
        let head = &html[at..end];
        let section = match head.find("<table") {
            Some(t) => &head[t..],
            None => head,
        };
        // 逐 <tr> 抓格子
        let low = section.to_ascii_lowercase();
        let mut rows: Vec<Vec<(String, usize, usize)>> = Vec::new();
        let mut from = 0usize;
        while let Some(p) = low[from..].find("<tr") {
            let start = from + p;
            let Some(gt) = low[start..].find('>') else { break };
            let body = start + gt + 1;
            let Some(close) = low[body..].find("</tr>") else { break };
            let cells = tr_cells(&section[body..body + close]);
            if !cells.is_empty() {
                rows.push(cells);
            }
            from = body + close + 5;
        }
        let g = grid(&rows);
        let mut items = Vec::new();
        for line in g {
            if line.len() < 4 {
                continue;
            }
            let head = &line[0];
            if ["楼层", "功能区", "开放时间", "周一至周五", "周六、日"].contains(&head.as_str())
                || line.iter().any(|s| s == "功能区")
            {
                continue;
            }
            items.push(LibRow {
                floor: line[0].clone(),
                area: line[1].clone(),
                weekday: line[2].clone(),
                weekend: line[3].clone(),
            });
        }
        if !items.is_empty() {
            out.push(LibCampus { campus: (*name).to_string(), rows: items });
        }
    }
    out
}

pub async fn lib_hours(force: bool) -> Result<crate::edu::Cached<Vec<LibCampus>>, String> {
    if !force && fresh("lib", 24 * 3600) {
        if let Some(c) = read_cache("lib") {
            return Ok(c);
        }
    }
    let url = "https://lib.gzhmu.edu.cn/kfsj.html";
    let live = tokio::time::timeout(std::time::Duration::from_secs(15), get(url)).await;
    let parsed = match live {
        Ok(Ok((200, body))) => {
            let v = parse_lib(&body);
            if v.is_empty() { Err("图书馆开放时间页面里没解析出表格".to_string()) } else { Ok(v) }
        }
        Ok(Ok((st, _))) => Err(format!("图书馆页面返回 HTTP {st}")),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("图书馆页面请求超时".to_string()),
    };
    match parsed {
        Ok(v) => {
            let at = write_cache("lib", &v);
            Ok(crate::edu::Cached { data: v, cached: false, cached_at: at, v: CACHE_V })
        }
        Err(e) => match read_cache("lib") {
            Some(c) => Ok(c),
            None => Err(e),
        },
    }
}

// ---------------------------------------------------------------- 办公电话

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Phone {
    pub dept: String,
    pub number: String,
}

fn looks_like_phone(s: &str) -> bool {
    let digits = s.chars().filter(|c| c.is_ascii_digit()).count();
    digits >= 7 && s.chars().all(|c| c.is_ascii_digit() || c == '-' || c == ' ')
}

pub fn parse_phones(html: &str) -> Vec<Phone> {
    let low = html.to_ascii_lowercase();
    let mut cells: Vec<String> = Vec::new();
    let mut from = 0usize;
    while let Some(p) = low[from..].find("<td") {
        let start = from + p;
        let Some(gt) = low[start..].find('>') else { break };
        let body = start + gt + 1;
        let Some(close) = low[body..].find("</td>") else { break };
        let t = strip_tags(&html[body..body + close]);
        if !t.is_empty() {
            cells.push(t);
        }
        from = body + close + 5;
    }
    let mut out: Vec<Phone> = Vec::new();
    let mut last_name = String::new();
    for cell in cells {
        if looks_like_phone(&cell) {
            let number = cell.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            if last_name.is_empty() {
                continue;
            }
            if out.iter().any(|p| p.dept == last_name && p.number == number) {
                continue;
            }
            out.push(Phone { dept: last_name.clone(), number });
        } else if cell != "部门" && cell != "电话" {
            last_name = cell;
        }
    }
    out
}

pub async fn phones(force: bool) -> Result<crate::edu::Cached<Vec<Phone>>, String> {
    if !force && fresh("phones", 7 * 24 * 3600) {
        if let Some(c) = read_cache("phones") {
            return Ok(c);
        }
    }
    let url = "https://www.gzhmu.edu.cn/xyfw/syxx/bgdh.htm";
    let live = tokio::time::timeout(std::time::Duration::from_secs(15), get(url)).await;
    let parsed = match live {
        Ok(Ok((200, body))) => {
            let v = parse_phones(&body);
            if v.len() < 10 { Err("办公电话页面里没解析出足够条目".to_string()) } else { Ok(v) }
        }
        Ok(Ok((st, _))) => Err(format!("办公电话页面返回 HTTP {st}")),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("办公电话页面请求超时".to_string()),
    };
    match parsed {
        Ok(v) => {
            let at = write_cache("phones", &v);
            Ok(crate::edu::Cached { data: v, cached: false, cached_at: at, v: CACHE_V })
        }
        Err(e) => match read_cache("phones") {
            Some(c) => Ok(c),
            None => Err(e),
        },
    }
}

// ---------------------------------------------------------------- 交通指引

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Transit {
    pub campus: String,
    pub body: String,
}

pub fn parse_transit(html: &str) -> Vec<Transit> {
    let text = strip_tags(html);
    let mut out = Vec::new();
    let marks = [("一、广州医科大学越秀校区", "越秀校区"), ("二、广州医科大学番禺校区", "番禺校区")];
    for (i, (mark, name)) in marks.iter().enumerate() {
        let Some(at) = text.find(mark) else { continue };
        let start = at + mark.len();
        let end = match marks.get(i + 1) {
            Some((next, _)) => text[start..].find(next).map(|p| start + p).unwrap_or(text.len()),
            None => text[start..].find("番禺校区：广州市番禺区").map(|p| start + p).unwrap_or(text.len()),
        };
        let body = text[start..end].trim().to_string();
        if body.len() > 20 {
            out.push(Transit { campus: (*name).to_string(), body });
        }
    }
    out
}

pub async fn transit(force: bool) -> Result<crate::edu::Cached<Vec<Transit>>, String> {
    if !force && fresh("transit", 7 * 24 * 3600) {
        if let Some(c) = read_cache("transit") {
            return Ok(c);
        }
    }
    let url = "https://www.gzhmu.edu.cn/xyfw/syxx/jtzy.htm";
    let live = tokio::time::timeout(std::time::Duration::from_secs(15), get(url)).await;
    let parsed = match live {
        Ok(Ok((200, body))) => {
            let v = parse_transit(&body);
            if v.is_empty() { Err("交通指引页面里没解析出两校区段落".to_string()) } else { Ok(v) }
        }
        Ok(Ok((st, _))) => Err(format!("交通指引页面返回 HTTP {st}")),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("交通指引页面请求超时".to_string()),
    };
    match parsed {
        Ok(v) => {
            let at = write_cache("transit", &v);
            Ok(crate::edu::Cached { data: v, cached: false, cached_at: at, v: CACHE_V })
        }
        Err(e) => match read_cache("transit") {
            Some(c) => Ok(c),
            None => Err(e),
        },
    }
}

// ---------------------------------------------------------------- 校历图

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Calendar {
    pub term: String,
    /// 图片的文件名（缓存用）
    pub file: String,
    /// data:image/png;base64,... —— 直接塞进 <img src>
    pub image: String,
}

/// 学期 → 校历图片候选地址。学校每年的扩展名不统一（有的 .png 有的 .jpg），逐个试。
pub fn calendar_urls(term: &str) -> Vec<String> {
    let mut out = Vec::new();
    let parts: Vec<&str> = term.split('-').collect();
    if parts.len() != 3 {
        return out;
    }
    let Ok(y1) = parts[0].parse::<u32>() else { return out };
    let Ok(y2) = parts[1].parse::<u32>() else { return out };
    if y2 != y1 + 1 {
        return out;
    }
    let n = parts[2];
    if n != "1" && n != "2" {
        return out;
    }
    for ext in ["png", "jpg"] {
        out.push(format!("https://www.gzhmu.edu.cn/xl/{y1}-{y2}-{n}.{ext}"));
    }
    out
}

pub async fn calendar(term: Option<String>, force: bool) -> Result<crate::edu::Cached<Calendar>, String> {
    let term = match term {
        Some(t) if !calendar_urls(&t).is_empty() => t,
        _ => crate::edu::current_term(),
    };
    let key = format!("cal-{term}");
    let local = crate::paths::file(&format!("static-{term}.png"));
    // 本地已有：直接给，不再联网（除非用户点刷新）
    if let (false, Ok(bytes)) = (force, std::fs::read(&local)) {
        if bytes.len() > 1024 {
            let at = age_secs(&key).map(|_| stamp()).unwrap_or_else(stamp);
            return Ok(crate::edu::Cached {
                data: Calendar {
                    term: term.clone(),
                    file: format!("static-{term}.png"),
                    image: to_data_url(img_mime(&bytes), &bytes),
                },
                cached: true,
                cached_at: at,
                v: CACHE_V,
            });
        }
    }
    let mut last_err = String::from("校历图片没找到");
    for url in calendar_urls(&term) {
        match tokio::time::timeout(std::time::Duration::from_secs(30), get_bytes(&url)).await {
            Ok(Ok((200, body))) if body.len() > 1024 => {
                let _ = std::fs::write(&local, &body);
                let at = write_cache(&key, &term);
                return Ok(crate::edu::Cached {
                    data: Calendar {
                        term: term.clone(),
                        file: format!("static-{term}.png"),
                        image: to_data_url(img_mime(&body), &body),
                    },
                    cached: false,
                    cached_at: at,
                    v: CACHE_V,
                });
            }
            Ok(Ok((st, _))) => last_err = format!("校历图片返回 HTTP {st}（{url}）"),
            Ok(Err(e)) => last_err = e,
            Err(_) => last_err = "校历图片下载超时".to_string(),
        }
    }
    Err(last_err)
}

// ---------------------------------------------------------------- 校园地图

/// 学校官网「校园地图」页（/xyfw/syxx/xydt.htm）只挂了两张**番禺校区**的图，
/// 没有越秀校区的地图：xydt1.jpg 是 3D 鸟瞰（带 1–31 编号 + 图例），
/// xydt2.jpg 是手绘插画版。尺寸写死是为了前端不用先解码图片就能排版。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MapImage {
    pub key: String,
    pub title: String,
    pub campus: String,
    pub width: u32,
    pub height: u32,
    pub file: String,
    pub bytes: usize,
    /// data:image/jpeg;base64,... —— 首次下载后由前端自己缓存在内存里
    pub image: String,
}

/// (键, 标题, 宽, 高)：键同时是官网图片名 xydt{键尾}.jpg 的后缀
pub fn map_specs() -> Vec<(&'static str, &'static str, u32, u32)> {
    vec![
        ("xydt1", "番禺校区 · 3D 鸟瞰（带编号图例）", 5905, 3740),
        ("xydt2", "番禺校区 · 手绘插画版", 2000, 1785),
    ]
}

pub fn map_file(key: &str) -> Result<std::path::PathBuf, String> {
    if !map_specs().iter().any(|(k, _, _, _)| *k == key) {
        return Err(format!("没有这张地图：{key}"));
    }
    Ok(crate::paths::file(&format!("static-map-{key}.jpg")))
}

pub async fn map(key: &str) -> Result<crate::edu::Cached<MapImage>, String> {
    let (key, title, width, height) = map_specs()
        .into_iter()
        .find(|(k, _, _, _)| *k == key)
        .ok_or_else(|| format!("没有这张地图：{key}"))?;
    let local = map_file(key)?;
    let name = format!("static-map-{key}.jpg");
    let build = |bytes: &[u8], cached: bool| crate::edu::Cached {
        data: MapImage {
            key: key.to_string(),
            title: title.to_string(),
            campus: "番禺校区".to_string(),
            width,
            height,
            file: name.clone(),
            bytes: bytes.len(),
            image: to_data_url(img_mime(bytes), bytes),
        },
        cached,
        cached_at: stamp(),
        v: CACHE_V,
    };
    if let Ok(bytes) = std::fs::read(&local) {
        if bytes.len() > 10_000 {
            return Ok(build(&bytes, true));
        }
    }
    // 有本地文件就不再下载；map() 本身没有 force 开关（图基本不变）
    let url = format!("https://www.gzhmu.edu.cn/images/{key}.jpg");
    match tokio::time::timeout(std::time::Duration::from_secs(60), get_bytes(&url)).await {
        Ok(Ok((200, body))) if body.len() > 10_000 => {
            let _ = std::fs::write(&local, &body);
            Ok(build(&body, false))
        }
        Ok(Ok((st, _))) => Err(format!("地图下载返回 HTTP {st}")),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("地图下载超时".to_string()),
    }
}

/// 按文件头判图片类型：校历图有时是 .png 其实内容是 jpg，data URL 的 MIME 报错了浏览器不一定肯解码
fn img_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else {
        "image/png"
    }
}

fn to_data_url(mime: &str, bytes: &[u8]) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:{mime};base64,{b64}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lib_table_span_expanded() {
        // 结构与真页面一致：楼层 rowspan、时间 colspan、表头两行
        let html = r#"<p>番禺总馆开放时间</p><table>
<tr><td rowspan="2">楼层</td><td rowspan="2">功能区</td><td colspan="2">开放时间</td></tr>
<tr><td>周一至周五</td><td>周六、日</td></tr>
<tr><td rowspan="2">二楼</td><td>自修阅览区</td><td colspan="2">7:00～21:45</td></tr>
<tr><td>借还中心</td><td colspan="2">8:30～21:45</td></tr>
<tr><td>三楼</td><td>电子阅览室</td><td>8:30～12:00 14:00～21:45</td><td>8:30～12:00 14:00～17:00</td></tr>
</table><p>越秀分馆开放时间</p><table>
<tr><td rowspan="2">楼层</td><td rowspan="2">功能区</td><td colspan="2">开放时间</td></tr>
<tr><td>周一至周五</td><td>周六、日</td></tr>
<tr><td>一楼</td><td>自修区I</td><td colspan="2">7:00～21:45</td></tr>
</table>"#;
        let v = parse_lib(html);
        assert_eq!(v.len(), 2, "两个馆都要有: {v:?}");
        assert_eq!(v[0].campus, "番禺总馆");
        assert_eq!(v[0].rows.len(), 3);
        assert_eq!(v[0].rows[0].floor, "二楼");
        assert_eq!(v[0].rows[0].weekend, "7:00～21:45", "colspan 应摊到周末列");
        assert_eq!(v[0].rows[1].floor, "二楼", "rowspan 的楼层要带到下一行");
        assert_eq!(v[0].rows[2].weekend, "8:30～12:00 14:00～17:00");
        assert_eq!(v[1].rows.len(), 1);
    }

    #[test]
    fn phones_pair_name_and_number() {
        let html = r#"<table>
<tr><td>部门</td><td>电话</td><td>部门</td><td>电话</td></tr>
<tr><td>教务处</td><td>37103523</td><td>学生工作部</td><td>37103482</td></tr>
<tr><td>第六临床学院</td><td>0763-3113803</td><td></td><td></td></tr>
</table>"#;
        let v = parse_phones(html);
        assert_eq!(v.len(), 3, "{v:?}");
        assert_eq!(v[0].dept, "教务处");
        assert_eq!(v[0].number, "37103523");
        assert_eq!(v[1].dept, "学生工作部");
        assert_eq!(v[1].number, "37103482");
        assert_eq!(v[2].number, "0763-3113803");
    }

    #[test]
    fn transit_two_sections() {
        let html = r#"<p>一、广州医科大学越秀校区 地址：东风西路195号 （一）乘坐公交车 广医站下车。</p>
<p>二、广州医科大学番禺校区 地址：新造镇 （一）乘坐地铁 4号线新造站下车，转乘番85路。</p>
<p>番禺校区：广州市番禺区新造镇新造路1号（邮编：511436）</p>"#;
        let v = parse_transit(html);
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[0].campus, "越秀校区");
        assert!(v[0].body.contains("东风西路"));
        assert_eq!(v[1].campus, "番禺校区");
        assert!(v[1].body.contains("番85"));
        assert!(!v[1].body.contains("邮编"), "尾部地址不要带进正文");
    }

    #[test]
    fn calendar_urls_only_for_valid_term() {
        let u = calendar_urls("2026-2027-1");
        assert_eq!(u[0], "https://www.gzhmu.edu.cn/xl/2026-2027-1.png");
        assert_eq!(u[1], "https://www.gzhmu.edu.cn/xl/2026-2027-1.jpg");
        assert!(calendar_urls("2026-2027-3").is_empty());
        assert!(calendar_urls("2026-2028-1").is_empty());
        assert!(calendar_urls("").is_empty());
    }
}
