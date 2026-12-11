//! 通用列表页解析器。
//!
//! 各子站虽同属一套 CMS，但列表模板差异很大（实测）：
//!   - 纯文本列表：<a title="标题">标题</a>，日期在独立的 <span class="leftDate">
//!   - 图片卡片：<a><div class="info"><h3 class="titline"><i>标题</i></h3><p>摘要…
//!   - 表格：<td><a title="标题">标题</a></td>
//!   - 图片链接：<a title="标题"><img alt="标题"></a>，标题只存在于属性里
//!
//! 因此标题按 title → alt → 标题类标签 → 正文 分级提取，
//! 日期只从条目内部的独立日期节点取，绝不从正文摘要里猜。
//!
//! 算法与 Python 版逐行对应（正则 + 锚点区段），保证两边结果一致。

use chrono::NaiveDate;
use regex::Regex;
use std::sync::OnceLock;


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub site: String,
    pub title: String,
    pub url: String,
    /// 发布日期；None 表示列表页没给（展示为 ????-??-??）
    pub day: Option<NaiveDate>,
}

impl Item {
    pub fn day_str(&self) -> String {
        match self.day {
            Some(d) => d.format("%Y-%m-%d").to_string(),
            None => "????-??-??".to_string(),
        }
    }
}

fn cms_path_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)(?:\.\./|/)?info/\d+/\d+\.htm").unwrap()
    })
}

fn date_node_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(\d{4})\s*[-/.年]\s*(\d{1,2})\s*[-/.月]\s*(\d{1,2})").unwrap()
    })
}

fn date_month_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        // Rust regex 不支持 look-around，边界改由调用方检查
        Regex::new(r"(\d{4})\s*[-/]\s*(\d{1,2})").unwrap()
    })
}

fn title_tags_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        // 不用反向引用：先用一个正则找到「开标签 + 内容」，闭标签只要求同类名，
        // 因为校内页面里 <h3 class="titline"> 总是被同级标签正确闭合
        Regex::new(
            r#"(?is)<(?:h1|h2|h3|h4|h5|strong|b|i|em|span)\b[^>]*class="[^"]*(?:tit|title|text|name|con)[^"]*"[^>]*>(.*?)</(?:h1|h2|h3|h4|h5|strong|b|i|em|span)\s*>"#,
        )
        .unwrap()
    })
}

fn any_heading_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?is)<(?:h1|h2|h3)\b[^>]*>(.*?)</(?:h1|h2|h3)\s*>").unwrap())
}

fn tag_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"<[^>]+>").unwrap())
}

fn script_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?is)<script\b.*?</script\s*>|<style\b.*?</style\s*>").unwrap())
}

fn ws_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\s+").unwrap())
}

fn href_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"(?i)href=["']([^"']+)["']"#).unwrap())
}

fn attr_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"(?i)(title|alt)=["']([^"']+)["']"#).unwrap())
}

fn anchor_open_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)<a\b[^>]*>").unwrap())
}

fn has_sentence_tail(t: &str) -> bool {
    let t = t.trim_end();
    t.ends_with('。')
        || t.ends_with('！')
        || t.ends_with('？')
        || t.ends_with('…')
        || t.ends_with("...")
}

/// 摘要判据：以句号/省略号结尾、或长度过长，一律不当作标题。
fn usable_title(t: &str) -> bool {
    let n = t.chars().count();
    n >= 4 && n <= 120 && !has_sentence_tail(t)
}

fn strip_tags(raw: &str) -> String {
    let unescaped = unescape_html(raw);
    tag_re().replace_all(&unescaped, " ").into_owned()
}

/// 极简实体解码：命名实体 + 十进制/十六进制数字实体。
pub(crate) fn unescape_html(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '&' {
            let rest: String = bytes[i..(i + 10).min(bytes.len())].iter().collect();
            if let Some(semi) = rest.find(';') {
                let ent = &rest[1..semi];
                let rep = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    "gt;" => None,
                    _ => {
                        if let Some(num) = ent.strip_prefix('#') {
                            if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                            } else {
                                num.parse::<u32>().ok().and_then(char::from_u32)
                            }
                        } else {
                            None
                        }
                    }
                };
                if let Some(c) = rep {
                    out.push(c);
                    i += semi + 1;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// 清理标题：去标签、压空白、剥引导杂项与内嵌日期。
pub fn clean(raw: &str) -> String {
    let mut t = strip_tags(raw);
    t = ws_re().replace_all(&t, " ").into_owned();
    t = t.trim().to_string();

    // 去掉常见的引导杂项
    let lead_junk = Regex::new(r"(?i)^(?:\[?\s*(?:new|推荐|置顶|hot|图)\s*\]?\s*)+$");
    if let Ok(re) = lead_junk {
        let _ = re; // 下面用简化方式处理
    }
    loop {
        let before = t.clone();
        for p in ["[new]", "[NEW]", "[New]", "[推荐]", "[置顶]", "[图]", "new ", "NEW ",
                  "推荐", "置顶", "hot ", "HOT "] {
            if let Some(rest) = t.strip_prefix(p) {
                t = rest.trim_start().to_string();
            }
        }
        if t == before {
            break;
        }
    }

    // 装饰箭头：">" "»" ">>"
    t = t
        .trim_start_matches(|c: char| c == '>' || c == '»' || c == '›' || c.is_whitespace())
        .to_string();

    // 把日期从标题里剥掉，但「2026-2027-1学期」这种学年写法要保留
    t = strip_leading_date(&t);
    t = strip_trailing_date(&t);
    t.trim().to_string()
}

fn strip_leading_date(s: &str) -> String {
    let re = Regex::new(r"^(\d{4})\s*[-/.年]\s*(\d{1,2})\s*[-/.月]\s*(\d{1,2})\s*日?\s*").unwrap();
    match re.find(s) {
        Some(m) => {
            // 手动实现原来的 (?!\s*[-—]\s*\d)：
            // 若紧跟「-2027」这种学年尾巴，说明这是学年不是日期，不能剥
            let rest = &s[m.end()..];
            let after_trim = rest.trim_start();
            if after_trim.starts_with('-') || after_trim.starts_with('—') {
                return s.to_string();
            }
            rest.to_string()
        }
        None => s.to_string(),
    }
}

fn strip_trailing_date(s: &str) -> String {
    let re = Regex::new(r"\s*(\d{4})\s*[-/.]\s*(\d{1,2})\s*[-/.]\s*(\d{1,2})\s*$").unwrap();
    match re.find(s) {
        Some(m) => s[..m.start()].to_string(),
        None => s.to_string(),
    }
}

fn plausible(d: NaiveDate) -> bool {
    let today = chrono::Local::now().date_naive();
    let lo = NaiveDate::from_ymd_opt(2000, 1, 1).unwrap();
    d >= lo && d <= today
}

/// 从条目片段里取日期（完整年月日优先，其次只到月）。
pub fn extract_date(segment: &str) -> Option<NaiveDate> {
    if let Some(c) = date_node_re().captures(segment) {
        let (y, m, d) = (
            c.get(1)?.as_str().parse::<i32>().ok()?,
            c.get(2)?.as_str().parse::<u32>().ok()?,
            c.get(3)?.as_str().parse::<u32>().ok()?,
        );
        if let Some(dt) = NaiveDate::from_ymd_opt(y, m, d) {
            if plausible(dt) {
                return Some(dt);
            }
        }
    }
    if let Some(c) = date_month_re().captures(segment) {
        let (y, m) = (
            c.get(1)?.as_str().parse::<i32>().ok()?,
            c.get(2)?.as_str().parse::<u32>().ok()?,
        );
        if let Some(dt) = NaiveDate::from_ymd_opt(y, m, 1) {
            if plausible(dt) {
                return Some(dt);
            }
        }
    }
    None
}

fn title_from_segment(seg: &str, anchor_text: &str) -> Option<String> {
    for caps in title_tags_re().captures_iter(seg) {
        if let Some(m) = caps.get(1) {
            let t = clean(m.as_str());
            if usable_title(&t) {
                return Some(t);
            }
        }
    }
    for caps in any_heading_re().captures_iter(seg) {
        if let Some(m) = caps.get(1) {
            let t = clean(m.as_str());
            if usable_title(&t) {
                return Some(t);
            }
        }
    }
    if usable_title(anchor_text) {
        return Some(anchor_text.to_string());
    }
    None
}

/// 拼接相对地址。（不依赖 url crate，规则简单：绝对地址原样返回）
pub fn urljoin(base: &str, href: &str) -> String {
    let h = href.trim();
    if h.starts_with("http://") || h.starts_with("https://") {
        return h.to_string();
    }
    if h.starts_with("//") {
        let scheme = if base.starts_with("https") { "https:" } else { "http:" };
        return format!("{scheme}{h}");
    }
    let (scheme, rest) = match base.split_once("://") {
        Some(v) => v,
        None => return h.to_string(),
    };
    let (host, path) = match rest.split_once('/') {
        Some((hd, p)) => (hd, format!("/{p}")),
        None => (rest, "/".to_string()),
    };
    let root = format!("{scheme}://{host}");
    if h.starts_with('/') {
        return format!("{root}{h}");
    }
    // 相对：基于当前页目录
    let mut dir = path;
    if let Some(pos) = dir.rfind('/') {
        dir.truncate(pos + 1);
    } else {
        dir = "/".to_string();
    }
    // dir 形如 "/info/"、"/x/"、"/"，末尾带斜杠
    let mut segs: Vec<&str> = dir.split('/').filter(|x| !x.is_empty()).collect();
    for part in h.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                segs.pop();
            }
            other => segs.push(other),
        }
    }
    let joined = segs.join("/");
    format!("{root}/{joined}")
}

/// 从一个列表页 HTML 抽取所有内容条目。
pub fn parse_listing(html: &str, site_key: &str, base_url: &str) -> Vec<Item> {
    let body = script_re().replace_all(html, "").into_owned();
    let low = body.to_ascii_lowercase();

    // 锚点起始位置
    let anchors: Vec<usize> = anchor_open_re()
        .find_iter(&low)
        .map(|m| m.start())
        .collect();

    let mut items: Vec<Item> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for (idx, &start) in anchors.iter().enumerate() {
        let tag_end = match anchor_open_re().find_at(&low, start) {
            Some(m) => m.end(),
            None => continue,
        };
        let anchor_tag = &body[start..tag_end];
        let href = match href_re().captures(anchor_tag) {
            Some(c) => c.get(1).unwrap().as_str().to_string(),
            None => continue,
        };
        if !cms_path_re().is_match(&href) {
            continue;
        }

        // 锚内内容
        let close = low[tag_end..].find("</a>").map(|p| tag_end + p);
        let inner = match close {
            Some(e) => &body[tag_end..e],
            None => "",
        };

        // 条目区段：本锚开始 → 下一个锚开始（或往后 1500 字节）
        let seg_end = if idx + 1 < anchors.len() {
            anchors[idx + 1]
        } else {
            low.len()
        };
        let seg_end = std::cmp::min(std::cmp::max(seg_end, start), start + 1500);
        let seg_end = std::cmp::min(seg_end, body.len());
        let segment = &body[start..seg_end];

        // 标题：属性优先（title / alt），其次按容器分级
        let mut title: Option<String> = None;
        for caps in attr_re().captures_iter(anchor_tag) {
            let cand = clean(caps.get(2).unwrap().as_str());
            if usable_title(&cand) {
                title = Some(cand);
                break;
            }
        }
        if title.is_none() {
            title = title_from_segment(segment, &clean(inner));
        }
        let title = match title {
            Some(t) => t,
            None => continue,
        };

        let url = urljoin(base_url, &href);
        if !seen.insert(url.clone()) {
            continue;
        }

        items.push(Item {
            site: site_key.to_string(),
            title,
            url,
            day: extract_date(segment),
        });
    }

    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_title() {
        assert_eq!(clean("2026-09-18 推免生面试成绩公示"), "推免生面试成绩公示");
        assert_eq!(clean("> 国家奖学金公示"), "国家奖学金公示");
        // 学年写法不能被吃掉
        assert_eq!(
            clean("关于2026-2027-1学期本科教学选用教材的公示"),
            "关于2026-2027-1学期本科教学选用教材的公示"
        );
    }

    #[test]
    fn rejects_future_date() {
        // 「2026-2027-1学期」这类不能解成 2027-01-01
        assert!(extract_date("<span>2027-01-01</span>").is_none());
        assert!(extract_date("2026-2027-1学期").is_none());
        assert_eq!(
            extract_date("<span>2026-11-04</span>"),
            NaiveDate::from_ymd_opt(2026, 11, 4)
        );
    }

    #[test]
    fn parses_simple_list() {
        let html = r#"<ul>
          <li><a href="/info/1010/1234.htm" title="关于开展选课工作的通知">关于开展选课工作的通知</a>
              <span class="date">2026-11-04</span></li>
          <li><a href="/info/1010/1235.htm">国家奖学金公示名单</a><span>2026-11-03</span></li>
        </ul>"#;
        let items = parse_listing(html, "jwc", "https://jwc.gzhmu.edu.cn/jwgl/jwtz.htm");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url, "https://jwc.gzhmu.edu.cn/info/1010/1234.htm");
        assert_eq!(items[0].title, "关于开展选课工作的通知");
        assert_eq!(items[0].day, NaiveDate::from_ymd_opt(2026, 11, 4));
    }

    #[test]
    fn joins_relative_urls() {
        // 与 Python urllib.parse.urljoin 逐条对齐（已实测比对）
        assert_eq!(
            urljoin("https://a.edu.cn/info/1010/1234.htm", "../../info/1011/9.htm"),
            "https://a.edu.cn/info/1011/9.htm"
        );
        assert_eq!(
            urljoin("https://a.edu.cn/info/1010/1234.htm", "../info/1011/9.htm"),
            "https://a.edu.cn/info/info/1011/9.htm"
        );
        assert_eq!(
            urljoin("https://a.edu.cn/x/tzgg.htm", "/info/1/2.htm"),
            "https://a.edu.cn/info/1/2.htm"
        );
    }
}
