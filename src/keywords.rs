//! 关键词订阅：在标题里匹配用户关心的词。
//!
//! 匹配是大小写不敏感的子串匹配（中文无词边界，子串最直观）。
//! 支持简单的容斥表达式：
//!     +词     必需
//!     -词     排除
//!     （不带前缀的普通词视为"任一命中即可"，即 OR）

use std::path::Path;

use crate::parser::Item;

/// 返回命中的关键词列表（空 = 未命中）。
pub fn matches(title: &str, keywords: &[String]) -> Vec<String> {
    if keywords.is_empty() {
        return Vec::new();
    }
    let low = title.to_lowercase();

    let required: Vec<&String> = keywords.iter().filter(|k| k.starts_with('+')).collect();
    let banned: Vec<&String> = keywords.iter().filter(|k| k.starts_with('-')).collect();
    let normal: Vec<&String> = keywords
        .iter()
        .filter(|k| !k.is_empty() && !k.starts_with('+') && !k.starts_with('-'))
        .collect();

    // 排除词命中 → 直接不匹配
    for b in &banned {
        let word = b[1..].trim().to_lowercase();
        if !word.is_empty() && low.contains(&word) {
            return Vec::new();
        }
    }
    // 必需词缺一个 → 不匹配
    for r in &required {
        let word = r[1..].trim().to_lowercase();
        if !word.is_empty() && !low.contains(&word) {
            return Vec::new();
        }
    }

    let mut hits: Vec<String> = normal
        .iter()
        .filter(|k| low.contains(&k.to_lowercase()))
        .map(|k| (*k).clone())
        .collect();

    // 只写了必需词时，把它们本身当作命中项展示
    if normal.is_empty() && !required.is_empty() {
        hits = required.iter().map(|k| (*k).clone()).collect();
    }
    hits
}

pub fn filter_items(items: &[Item], keywords: &[String]) -> Vec<(Item, Vec<String>)> {
    let mut out = Vec::new();
    for it in items {
        let hits = matches(&it.title, keywords);
        if !hits.is_empty() {
            out.push((it.clone(), hits));
        }
    }
    out
}

pub fn load_keywords(cfg: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(cfg) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    v.get("keywords")
        .and_then(|k| k.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_keywords(cfg: &Path, keywords: &[String]) -> std::io::Result<()> {
    if let Some(dir) = cfg.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let data = serde_json::json!({ "keywords": keywords });
    std::fs::write(cfg, serde_json::to_string_pretty(&data).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kw(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn plain_words_are_or() {
        let k = kw(&["推免", "奖学金"]);
        assert_eq!(matches("2027年拟录取推免生名单", &k), vec!["推免"]);
        assert!(matches("关于食堂营业时间调整", &k).is_empty());
    }

    #[test]
    fn required_and_banned() {
        let k = kw(&["+研究生", "考试"]);
        assert!(matches("研究生期末考试安排", &k).is_empty() == false);
        assert!(matches("本科生期末考试安排", &k).is_empty());

        let k2 = kw(&["招聘", "-博士"]);
        assert_eq!(matches("公开招聘辅导员", &k2), vec!["招聘"]);
        assert!(matches("招聘博士后研究人员", &k2).is_empty());
    }

    #[test]
    fn groups_round_trip() {
        let text = "# 推免\n推免\n保研\n\n# 奖学金（关）\n奖学金\n国奖\n";
        let g = parse_text(text);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "推免");
        assert!(g[0].on);
        assert_eq!(g[0].words, vec!["推免", "保研"]);
        assert_eq!(g[1].name, "奖学金");
        assert!(!g[1].on);
        assert_eq!(merged(&g), vec!["推免", "保研"]);
        assert_eq!(render_text(&g), text);
    }

    #[test]
    fn groups_without_header_become_ungrouped() {
        let g = parse_text("推免\n保研\n");
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "未分组");
        assert_eq!(g[0].words.len(), 2);
    }

    #[test]
    fn case_insensitive() {
        let k = kw(&["CET"]);
        assert_eq!(matches("2026年下半年 cet 考试", &k), vec!["CET"]);
    }
}

// ---------- 分组 ----------
//
// 文件形态（新）：{"groups":[{"name":"推免","on":true,"words":["推免","保研"]}]}
// 旧文件（{"keywords":[...]}）读的时候自动当成一个「未分组」组，不用手动迁移。

/// 一组订阅词。`on == false` 的组里所有词都不参与匹配，但词本身留着。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub on: bool,
    pub words: Vec<String>,
}

impl Group {
    pub fn new(name: &str, words: Vec<String>) -> Self {
        Self { name: name.to_string(), on: true, words }
    }
}

pub fn load_groups(cfg: &Path) -> Vec<Group> {
    let Ok(text) = std::fs::read_to_string(cfg) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    if let Some(arr) = v.get("groups").and_then(|g| g.as_array()) {
        let groups: Vec<Group> = arr
            .iter()
            .filter_map(|x| serde_json::from_value::<Group>(x.clone()).ok())
            .map(|g| Group { name: g.name.trim().to_string(), on: g.on, words: clean_words(&g.words) })
            .filter(|g| !g.name.is_empty() || !g.words.is_empty())
            .collect();
        return groups;
    }
    // 旧格式
    v.get("keywords")
        .and_then(|k| k.as_array())
        .map(|arr| {
            let words: Vec<String> = arr
                .iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect();
            let words = clean_words(&words);
            if words.is_empty() {
                Vec::new()
            } else {
                vec![Group::new("未分组", words)]
            }
        })
        .unwrap_or_default()
}

pub fn save_groups(cfg: &Path, groups: &[Group]) -> std::io::Result<()> {
    if let Some(dir) = cfg.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let clean: Vec<Group> = groups
        .iter()
        .map(|g| Group { name: g.name.trim().to_string(), on: g.on, words: clean_words(&g.words) })
        .filter(|g| !g.words.is_empty() || !g.name.is_empty())
        .collect();
    let data = serde_json::json!({ "groups": clean });
    std::fs::write(cfg, serde_json::to_string_pretty(&data).unwrap_or_default())
}

/// 只保留启用组里的词，顺序按组的顺序。
pub fn merged(groups: &[Group]) -> Vec<String> {
    groups
        .iter()
        .filter(|g| g.on)
        .flat_map(|g| g.words.iter().cloned())
        .collect()
}

fn clean_words(words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for w in words {
        let w = w.trim();
        if w.is_empty() || w == "#" {
            continue;
        }
        if !out.iter().any(|x: &String| x == w) {
            out.push(w.to_string());
        }
    }
    out
}

/// 文本 → 分组。`# 组名` 开一个新组，`# 组名（关）` 表示停用；其余非空行是词。
pub fn parse_text(text: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_on = true;
    let mut cur_words: Vec<String> = Vec::new();

    let flush = |groups: &mut Vec<Group>, name: &Option<String>, on: bool, words: &mut Vec<String>| {
        if name.is_none() && words.is_empty() {
            return;
        }
        let name = name.clone().unwrap_or_else(|| "未分组".to_string());
        groups.push(Group { name, on, words: clean_words(words) });
        words.clear();
    };

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('#') {
            flush(&mut groups, &cur_name, cur_on, &mut cur_words);
            let mut name = rest.trim().to_string();
            let mut on = true;
            for mark in ["（关）", "(关)", "（停用）", "(停用)"] {
                if let Some(pos) = name.rfind(mark) {
                    name.truncate(pos);
                    on = false;
                }
            }
            cur_name = Some(name.trim().to_string());
            cur_on = on;
            continue;
        }
        cur_words.push(line.to_string());
    }
    flush(&mut groups, &cur_name, cur_on, &mut cur_words);
    groups
}

/// 分组 → 文本（与 `parse_text` 互逆，界面直接显示这段）。
pub fn render_text(groups: &[Group]) -> String {
    let mut out = String::new();
    for (i, g) in groups.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str("# ");
        out.push_str(if g.name.is_empty() { "未分组" } else { &g.name });
        if !g.on {
            out.push_str("（关）");
        }
        out.push('\n');
        for w in &g.words {
            out.push_str(w);
            out.push('\n');
        }
    }
    out
}
