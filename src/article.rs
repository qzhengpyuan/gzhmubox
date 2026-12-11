//! 正文抓取：从内容页提取正文，供全文检索与详情面板使用。
//!
//! 校内 CMS 的正文一般落在下列容器之一：
//!     <div class="v_news_content">   图文消息（最常见）
//!     <div id="vsb_content">         维赛思 CMS 通用正文
//!     <div class="content"> / .article / .info-text
//!     <article> / <div id="content">
//!
//! 只抓【需要看的条目】的正文，避免对学校服务器造成无谓压力。

use std::sync::OnceLock;

use regex::Regex;

use crate::fetch::{decode, is_maintenance, client};
use crate::parser::unescape_html;

fn script_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?is)<script\b.*?</script\s*>|<style\b.*?</style\s*>|<noscript\b.*?</noscript\s*>").unwrap())
}

/// 按优先级排列的正文容器（与 Python 版一一对应）。
fn content_patterns() -> &'static Vec<Regex> {
    static R: OnceLock<Vec<Regex>> = OnceLock::new();
    R.get_or_init(|| {
        [
            r#"(?is)<div[^>]*class="[^"]*v_news_content[^"]*"[^>]*>(.*?)</div>\s*(?:<div[^>]*class="[^"]*(?:share|bottom|next)|</body>)"#,
            r#"(?is)<div[^>]*id="vsb_content"[^>]*>(.*?)(?:<div[^>]*id="vsb_content_2"|</body>)"#,
            r#"(?is)<div[^>]*class="[^"]*(?:article|content|info-text|text)[^"]*"[^>]*>(.*?)</div>"#,
            r#"(?is)<article[^>]*>(.*?)</article\s*>"#,
            r#"(?is)<div[^>]*id="content"[^>]*>(.*?)</div>"#,
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    })
}

fn tag_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"<[^>]+>").unwrap())
}

fn ws_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\s+").unwrap())
}

fn block_break_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)</(p|div|br|li|tr|h[1-6])\s*>|<br\s*/?>").unwrap())
}

fn tail_noise_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?is)(上一篇|下一篇|返回列表|关闭窗口|分享到|打印本页|版权所有|Copyright).*$").unwrap()
    })
}

fn body_tag_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?is)<body[^>]*>(.*?)</body\s*>").unwrap())
}

/// 汉字之间的空白去掉；汉字与全角标点之间也去掉。
/// Rust regex 不支持 lookaround，这里按字符扫描实现。
fn squeeze_cjk_spaces(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            // 看前一个已输出的非空白字符与下一个非空白字符
            let prev = out.chars().rev().find(|c| !c.is_whitespace());
            let next = cs[i + 1..].iter().find(|c| !c.is_whitespace()).copied();
            if let (Some(p), Some(n)) = (prev, next) {
                let cjk_prev = is_cjk(p);
                let cjk_next = is_cjk(n);
                let close_punct = matches!(n, '，' | '。' | '、' | '；' | '：' | '？' | '！' | '）' | '》' | '」' | '』');
                let open_punct = matches!(p, '（' | '《' | '「' | '『');
                if (cjk_prev && cjk_next) || (cjk_prev && close_punct) || open_punct {
                    i += 1;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

fn is_cjk(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

pub fn extract_text(page_html: &str) -> String {
    let body = script_re().replace_all(page_html, " ").into_owned();
    let mut raw = String::new();

    for pat in content_patterns() {
        if let Some(m) = pat.captures(&body) {
            let seg = m.get(1).map(|x| x.as_str()).unwrap_or("");
            // 段落转换行，保留可读性
            let with_breaks = block_break_re().replace_all(seg, "\n");
            let no_tags = tag_re().replace_all(&with_breaks, " ");
            // 实体要在去标签之后解：先解会把 &lt;p&gt; 变成真标签再被删掉。
            let text = ws_re().replace_all(&unescape_html(&no_tags), " ").into_owned();
            let text = squeeze_cjk_spaces(&text);
            if text.chars().count() > 40 {
                raw = text;
                break;
            }
        }
    }

    if raw.is_empty() {
        // 退化：取 <body> 全部文本
        let seg = body_tag_re()
            .captures(&body)
            .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
            .unwrap_or_else(|| body.clone());
        let no_tags = tag_re().replace_all(&seg, " ");
        raw = ws_re().replace_all(&unescape_html(&no_tags), " ").into_owned();
    }

    let cleaned = tail_noise_re().replace(&raw, "").into_owned();
    cleaned.trim().chars().take(20000).collect()
}

/// 抓取单篇文章正文；维护页或非 200 返回空串。
pub fn fetch_article(cli: &reqwest::blocking::Client, url: &str) -> String {
    let Ok(resp) = cli
        .get(url)
        .header("Accept-Language", "zh-CN,zh;q=0.9")
        .send()
    else {
        return String::new();
    };
    let status = resp.status();
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let Ok(bytes) = resp.bytes() else {
        return String::new();
    };
    let text = decode(&bytes, ctype.as_deref());
    if !status.is_success() || status.as_u16() == 483 || is_maintenance(&text) {
        return String::new();
    }
    extract_text(&text)
}

/// 并发抓取一批正文，返回 (url, 正文) 列表；progress(done, total)。
pub fn fetch_many(
    urls: &[String],
    max_workers: usize,
    progress: Option<std::sync::Arc<dyn Fn(usize, usize) + Send + Sync>>,
) -> Vec<(String, String)> {
    if urls.is_empty() {
        return Vec::new();
    }
    let cli = client();
    let total = urls.len();
    // 用 Arc<Vec> 把 URL 列表搬进线程，避免借用逃逸
    let all: std::sync::Arc<Vec<String>> = std::sync::Arc::new(urls.to_vec());
    let queue: std::sync::Arc<std::sync::Mutex<std::vec::IntoIter<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(all.clone().to_vec().into_iter()));
    let done = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let results = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

    let mut handles = Vec::new();
    for _ in 0..max_workers.max(1) {
        let cli = cli.clone();
        let queue = queue.clone();
        let done = done.clone();
        let results = results.clone();
        let progress = progress.clone();
        handles.push(std::thread::spawn(move || loop {
            let next = { queue.lock().unwrap().next() };
            let Some(url) = next else { break };
            let text = fetch_article(&cli, &url);
            if let Ok(mut r) = results.lock() {
                r.push((url, text));
            }
            let n = done.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            if let Some(ref p) = progress {
                p(n, total);
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }

    let out = results.lock().map(|g| g.clone()).unwrap_or_default();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_news_content() {
        let html = r#"<html><body>
            <div class="nav">导航导航导航导航导航导航导航导航导航导航</div>
            <div class="v_news_content">
              <p>各学院、各教学单位：</p><p>本学期重修考试安排已定，现将有关事项通知如下。</p>
            </div>
            <div class="share">上一篇：没有了</div>
        </body></html>"#;
        let t = extract_text(html);
        assert!(t.contains("重修考试安排"), "got: {t}");
        assert!(!t.contains("上一篇"), "got: {t}");
    }

    #[test]
    fn decodes_html_entities() {
        let html = r#"<html><body><div class="v_news_content">
            <p>A&amp;B&nbsp;C&#39;D&#x4e2d;</p>
            <p>后半句补足长度补足长度补足长度补足长度补足长度补足长度</p>
        </div></body></html>"#;
        let t = extract_text(html);
        assert!(t.contains("A&B C'D中"), "got: {t}");
        assert!(!t.contains("&amp;") && !t.contains("&nbsp;") && !t.contains("&#"), "got: {t}");
    }

    #[test]
    fn attachments_are_found() {
        let html = r#"<div class="v_news_content">
            <p>详见附件。</p>
            <a href="/system/_content/download.jsp?urltype=news.DownloadAttachUrl&owner=2107&wbfileid=CFF8">
               附件1：报名登记表.docx</a>
            <a href="/upload/2026/安排.xlsx">安排.xlsx</a>
            <a href="/news/other.htm">普通链接</a>
        </div>"#;
        let list = extract_attachments(html, "https://www.gzhmu.edu.cn/info/2541/1.htm");
        assert_eq!(list.len(), 2, "{list:?}");
        assert_eq!(list[0].name, "附件1：报名登记表.docx");
        assert!(list[0].url.starts_with("https://www.gzhmu.edu.cn/system/"));
        assert_eq!(list[1].name, "安排.xlsx");
    }

    #[test]
    fn squeezes_chinese_spaces() {
        assert_eq!(squeeze_cjk_spaces("教 务 处 通 知"), "教务处通知");
        // 汉字与数字之间保留空格（可读）
        assert!(squeeze_cjk_spaces("教务处 2026 年").contains("教务处 2026"));
    }
}

// ---------------- 附件 ----------------

/// 页面里的一个附件。
#[derive(Debug, Clone, serde::Serialize)]
pub struct Attachment {
    /// 建议保存的文件名（取自链接文字，没有则从 URL 推）
    pub name: String,
    /// 绝对下载地址
    pub url: String,
}

fn anchor_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // Rust regex 不支持反向引用，这里用非贪婪直接匹配到固定的 </a>
    R.get_or_init(|| Regex::new(r#"(?is)<a\b([^>]*)href=["']([^"']+)["']([^>]*)>(.*?)</a\s*>"#).unwrap())
}

fn file_ext_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)\.(pdf|docx?|xlsx?|pptx?|zip|rar|7z|txt|csv|wps|et)$").unwrap()
    })
}

/// 从正文页 HTML 抽取附件列表。
///
/// 校内 CMS 的附件有两种形态：
///   1. 下载中转：`/system/_content/download.jsp?urltype=news.DownloadAttachUrl&owner=..&wbfileid=..`
///   2. 直链：`/xxx/yyy.xlsx`
/// 链接文字一般就是文件名（含后缀），所以优先用它。
pub fn extract_attachments(page_html: &str, base_url: &str) -> Vec<Attachment> {
    let body = script_re().replace_all(page_html, " ").into_owned();
    let mut out: Vec<Attachment> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for caps in anchor_re().captures_iter(&body) {
        let href = caps.get(2).map(|m| m.as_str().trim()).unwrap_or("");
        if href.is_empty() || href.starts_with("javascript:") || href.starts_with('#') {
            continue;
        }
        let inner = caps.get(4).map(|m| m.as_str()).unwrap_or("");
        let text = tag_re().replace_all(inner, " ");
        let text = ws_re().replace_all(&text, " ").into_owned();
        let text = text.trim();

        let is_download = href.to_ascii_lowercase().contains("download.jsp");
        let url_has_ext = file_ext_re().is_match(href);
        let text_has_ext = file_ext_re().is_match(text);
        if !is_download && !url_has_ext && !text_has_ext {
            continue;
        }

        let url = crate::parser::urljoin(base_url, href);
        if !seen.insert(url.clone()) {
            continue;
        }

        // 文件名：优先链接文字（它通常带后缀），否则从 URL 里猜
        let mut name = text.to_string();
        if name.is_empty() || !file_ext_re().is_match(&name) {
            if let Some(seg) = url.split('/').next_back() {
                name = seg.split('?').next().unwrap_or(seg).to_string();
            }
        }
        // 去掉文件名里不能用于路径的字符
        name = name
            .chars()
            .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
            .collect();
        name = name.trim().to_string();
        if name.is_empty() {
            name = format!("附件{}", out.len() + 1);
        }

        out.push(Attachment { name, url });
        if out.len() >= 40 {
            break;
        }
    }
    out
}

/// 下载一个附件到指定目录，返回保存后的完整路径。
pub fn download_attachment(
    cli: &reqwest::blocking::Client,
    url: &str,
    save_dir: &std::path::Path,
    preferred_name: &str,
) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(save_dir).map_err(|e| format!("创建目录失败: {e}"))?;

    let resp = cli.get(url).send().map_err(|e| format!("下载失败: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("服务器返回 {}", status.as_u16()));
    }
    let bytes = resp.bytes().map_err(|e| format!("读取内容失败: {e}"))?;
    if bytes.is_empty() {
        return Err("下载到的文件是空的".to_string());
    }

    // 同名文件加序号，不覆盖用户已有的
    let base = std::path::Path::new(preferred_name);
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("附件")
        .to_string();
    let ext = base
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{s}"))
        .unwrap_or_default();

    let mut target = save_dir.join(format!("{stem}{ext}"));
    let mut n = 1;
    while target.exists() {
        target = save_dir.join(format!("{stem}({n}){ext}"));
        n += 1;
        if n > 99 {
            return Err("同名文件太多".to_string());
        }
    }

    std::fs::write(&target, &bytes).map_err(|e| format!("写入失败: {e}"))?;
    Ok(target)
}
