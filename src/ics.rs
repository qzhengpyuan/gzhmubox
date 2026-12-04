//! 课表导出 iCalendar（`.ics`）。
//!
//! 时间来源：教务「教学进度」只给节次编号（`10102` = 周一第 1-2 节）和日期，
//! 所以节次起止时刻取教务处公开的《广州医科大学新教学作息时间表》
//! （2018-2019-2 学期开始执行，教务处 教务管理 → 作息时间表：
//! https://jwc.gzhmu.edu.cn/info/1118/5748.htm ，2026-11 核对仍为该表）。
//! 学校改作息时只改下面的 `PERIODS` 一处。

use serde::{Deserialize, Serialize};

/// 第 1..16 节的起止时刻（一节课 40 分钟）。
pub const PERIODS: [(&str, &str); 16] = [
    ("08:30", "09:10"), // 第 1 节
    ("09:15", "09:55"), // 第 2 节
    ("10:05", "10:45"), // 第 3 节
    ("10:50", "11:30"), // 第 4 节
    ("11:35", "12:15"), // 第 5 节
    ("12:20", "13:00"), // 第 6 节
    ("13:00", "13:40"), // 第 7 节
    ("14:00", "14:40"), // 第 8 节
    ("14:45", "15:25"), // 第 9 节
    ("15:35", "16:15"), // 第 10 节
    ("16:20", "17:00"), // 第 11 节
    ("17:05", "17:45"), // 第 12 节
    ("17:45", "18:25"), // 第 13 节
    ("18:30", "19:10"), // 第 14 节
    ("19:15", "19:55"), // 第 15 节
    ("20:00", "20:40"), // 第 16 节
];

/// 一条可导出的课次（教学进度里的一行）。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Lesson {
    pub course: String,
    /// 课程编号，参与 UID，课程改时间后不会覆盖旧日程
    pub code: String,
    /// `YYYY-MM-DD`
    pub date: String,
    pub period_from: u8,
    pub period_to: u8,
    pub week: String,
    pub place: String,
    pub teacher: String,
    pub content: String,
}

/// 生成结果：`.ics` 正文 + 统计。
#[derive(Clone, Debug, Default)]
pub struct Cal {
    pub text: String,
    /// 有节次的定时日程
    pub events: usize,
    /// 学校只给了日期、没排节次（讲座/实践/线上这类）→ 导出成全天日程
    pub allday: usize,
    /// 连日期都没有、没法写进日历的条数
    pub skipped: usize,
}

/// 第 `from` 节开始、第 `to` 节结束的时刻；节次不合法（0、越界、to<from）返回 None。
pub fn period_span(from: u8, to: u8) -> Option<(&'static str, &'static str)> {
    if from == 0 || to < from {
        return None;
    }
    let a = PERIODS.get(from as usize - 1)?;
    let b = PERIODS.get(to as usize - 1)?;
    Some((a.0, b.1))
}

/// `2026-11-25` → `20261125`；也收 `2026/9/21`、`2026.9.21`、`20261125`。
/// 不认的格式返回 None（宁可跳过也不写出错日期）。
pub fn compact_date(date: &str) -> Option<String> {
    let parts: Vec<&str> = date
        .trim()
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .collect();
    let (y, m, d) = match parts.as_slice() {
        [y, m, d] => (*y, *m, *d),
        [all] if all.len() == 8 => (&all[0..4], &all[4..6], &all[6..8]),
        _ => return None,
    };
    let y: i32 = y.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    let d: u32 = d.parse().ok()?;
    if !(1900..=2100).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(format!("{y:04}{m:02}{d:02}"))
}

/// iCalendar 文本字段转义（RFC 5545 §3.3.11）。
fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let normal = s.replace("\r\n", "\n");
    let mut chars = normal.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {
                // 单独的 CR 也当换行；后面紧跟的 LF 一起吃掉
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("\\n");
            }
            _ => out.push(ch),
        }
    }
    out
}

/// 写一行并折行：单行不超过 75 字节，续行以空格开头（按 UTF-8 字符边界切，不切坏汉字）。
fn push_line(out: &mut String, line: &str) {
    const MAX: usize = 75;
    let mut buf = String::new();
    let mut used = 0usize;
    let mut first = true;
    for ch in line.chars() {
        let n = ch.len_utf8();
        let limit = if first { MAX } else { MAX - 1 }; // 续行那个前导空格也占字节
        if used > 0 && used + n > limit {
            out.push_str(&buf);
            out.push_str("\r\n ");
            buf.clear();
            used = 0;
            first = false;
        }
        buf.push(ch);
        used += n;
    }
    out.push_str(&buf);
    out.push_str("\r\n");
}

/// `20261125` → `20261126`（全天事件的 DTEND 是开区间）。
fn next_day(day: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y%m%d")
        .ok()
        .and_then(|d| d.checked_add_days(chrono::Days::new(1)))
        .map(|d| d.format("%Y%m%d").to_string())
        .unwrap_or_else(|| day.to_string())
}

/// 稳定 UID：同一条课次每次导出都是同一个值，重复导入只会更新不会堆出一堆副本。
fn uid(term: &str, l: &Lesson) -> String {
    // FNV-1a 64：不引依赖，跨版本稳定
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let key = format!("{}|{}|{}|{}|{}|{}", term, l.code, l.course, l.date, l.period_from, l.period_to);
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}@gzhmubox")
}

/// 生成整学期的 `.ics`（每个上课日期一个 VEVENT，不用 RRULE —— 周次不连续）。
pub fn build(term: &str, lessons: &[Lesson]) -> Cal {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let mut out = String::new();
    push_line(&mut out, "BEGIN:VCALENDAR");
    push_line(&mut out, "VERSION:2.0");
    push_line(&mut out, "PRODID:-//gzhmubox//课表导出//ZH-CN");
    push_line(&mut out, "CALSCALE:GREGORIAN");
    push_line(&mut out, "METHOD:PUBLISH");
    push_line(&mut out, &format!("X-WR-CALNAME:{} 课表", term));
    push_line(&mut out, "X-WR-TIMEZONE:Asia/Shanghai");
    // 固定 +0800（1991 年后中国不再用夏令时），写出来省得部分客户端按 UTC 猜
    push_line(&mut out, "BEGIN:VTIMEZONE");
    push_line(&mut out, "TZID:Asia/Shanghai");
    push_line(&mut out, "BEGIN:STANDARD");
    push_line(&mut out, "DTSTART:19700101T000000");
    push_line(&mut out, "TZOFFSETFROM:+0800");
    push_line(&mut out, "TZOFFSETTO:+0800");
    push_line(&mut out, "TZNAME:CST");
    push_line(&mut out, "END:STANDARD");
    push_line(&mut out, "END:VTIMEZONE");

    let mut seen = std::collections::HashSet::new();
    let mut events = 0usize;
    let mut allday = 0usize;
    let mut skipped = 0usize;
    for l in lessons {
        let Some(day) = compact_date(&l.date) else {
            skipped += 1;
            continue;
        };
        let uid = uid(term, l);
        if !seen.insert(uid.clone()) {
            continue;
        }
        let timed = period_span(l.period_from, l.period_to);
        push_line(&mut out, "BEGIN:VEVENT");
        push_line(&mut out, &format!("UID:{uid}"));
        push_line(&mut out, &format!("DTSTAMP:{stamp}"));
        let mut title = l.course.clone();
        match timed {
            Some((start, end)) => {
                let hhmm = |t: &str| t.replace(':', "");
                push_line(
                    &mut out,
                    &format!("DTSTART;TZID=Asia/Shanghai:{}T{}00", day, hhmm(start)),
                );
                push_line(
                    &mut out,
                    &format!("DTEND;TZID=Asia/Shanghai:{}T{}00", day, hhmm(end)),
                );
                events += 1;
            }
            None => {
                // 学校只给了日期没排节次：写成全天，别让这堂课从日历上消失
                push_line(&mut out, &format!("DTSTART;VALUE=DATE:{day}"));
                push_line(&mut out, &format!("DTEND;VALUE=DATE:{}", next_day(&day)));
                title.push_str("（时间未定）");
                allday += 1;
            }
        }
        push_line(&mut out, &format!("SUMMARY:{}", escape_text(&title)));
        if !l.place.trim().is_empty() {
            push_line(&mut out, &format!("LOCATION:{}", escape_text(&l.place)));
        }
        let mut desc: Vec<String> = Vec::new();
        if !l.teacher.trim().is_empty() {
            desc.push(format!("教师：{}", l.teacher));
        }
        if !l.week.trim().is_empty() {
            desc.push(format!("周次：第 {} 周", l.week));
        }
        desc.push(match timed {
            Some(_) => format!("节次：第 {}-{} 节", l.period_from, l.period_to),
            None => "节次：学校未排定".to_string(),
        });
        if !l.content.trim().is_empty() {
            desc.push(format!("内容：{}", l.content));
        }
        push_line(&mut out, &format!("DESCRIPTION:{}", escape_text(&desc.join("\n"))));
        push_line(&mut out, "CATEGORIES:课表");
        push_line(&mut out, "TRANSP:OPAQUE");
        push_line(&mut out, "END:VEVENT");
    }
    push_line(&mut out, "END:VCALENDAR");
    Cal { text: out, events, allday, skipped }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lesson(date: &str, from: u8, to: u8) -> Lesson {
        Lesson {
            course: "发酵工程".into(),
            code: "C001".into(),
            date: date.into(),
            period_from: from,
            period_to: to,
            week: "12".into(),
            place: "番禺A3-504".into(),
            teacher: "程实".into(),
            content: "第9章".into(),
        }
    }

    #[test]
    fn period_span_matches_official_table() {
        assert_eq!(period_span(1, 2), Some(("08:30", "09:55")));
        assert_eq!(period_span(3, 4), Some(("10:05", "11:30")));
        assert_eq!(period_span(10, 11), Some(("15:35", "17:00")));
        assert_eq!(period_span(14, 16), Some(("18:30", "20:40")));
        assert_eq!(period_span(0, 2), None);
        assert_eq!(period_span(5, 4), None);
        assert_eq!(period_span(1, 17), None);
    }

    #[test]
    fn compact_date_accepts_common_separators() {
        assert_eq!(compact_date("2026-11-25").as_deref(), Some("20261125"));
        assert_eq!(compact_date("2026/09/21").as_deref(), Some("20260921"));
        assert_eq!(compact_date("2026.9.21").as_deref(), Some("20260921"));
        assert_eq!(compact_date(""), None);
        assert_eq!(compact_date("第12周"), None);
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(escape_text("a,b;c\\d"), "a\\,b\\;c\\\\d");
        assert_eq!(escape_text("第一行\n第二行"), "第一行\\n第二行");
        assert_eq!(escape_text("换行\r\n混用"), "换行\\n混用");
    }

    #[test]
    fn long_line_is_folded_without_breaking_utf8() {
        let mut s = String::new();
        push_line(&mut s, &format!("DESCRIPTION:{}", "很长的课程说明".repeat(30)));
        assert!(s.ends_with("\r\n"));
        for line in s.split("\r\n").filter(|x| !x.is_empty()) {
            assert!(line.len() <= 75, "line {} bytes: {}", line.len(), line);
        }
        let joined = s.replace("\r\n ", "");
        assert!(joined.contains(&"很长的课程说明".repeat(30)));
    }

    #[test]
    fn build_emits_one_event_per_lesson_with_crlf() {
        let l = vec![lesson("2026-11-25", 3, 4), lesson("2026-12-02", 3, 4)];
        let c = build("2026-2027-1", &l);
        assert_eq!(c.events, 2);
        assert_eq!(c.allday, 0);
        assert_eq!(c.skipped, 0);
        assert_eq!(c.text.matches("BEGIN:VEVENT\r\n").count(), 2);
        assert!(c.text.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(c.text.ends_with("END:VCALENDAR\r\n"));
        assert!(c.text.contains("DTSTART;TZID=Asia/Shanghai:20261125T100500\r\n"));
        assert!(c.text.contains("DTEND;TZID=Asia/Shanghai:20261125T113000\r\n"));
        assert!(c.text.contains("SUMMARY:发酵工程\r\n"));
        assert!(c.text.contains("LOCATION:番禺A3-504\r\n"));
        assert!(c.text.contains("BEGIN:VTIMEZONE\r\n"));
        // 正文里不能混进裸 LF（有些客户端只认 CRLF）
        assert!(!c.text.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn build_skips_undated_but_keeps_timeless_as_all_day() {
        let mut a = lesson("", 3, 4);
        a.course = "自行安排".into();
        let b = lesson("2026-11-25", 0, 0);
        let dup1 = lesson("2026-11-25", 3, 4);
        let dup2 = lesson("2026-11-25", 3, 4);
        let c = build("2026-2027-1", &[a, b, dup1, dup2]);
        assert_eq!(c.events, 1);
        assert_eq!(c.allday, 1);
        assert_eq!(c.skipped, 1);
        // 只有日期没有节次 → 全天事件，DTEND 用第二天（开区间），标题注明时间未定
        assert!(c.text.contains("DTSTART;VALUE=DATE:20261125\r\n"));
        assert!(c.text.contains("DTEND;VALUE=DATE:20261126\r\n"));
        assert!(c.text.contains("SUMMARY:发酵工程（时间未定）\r\n"));
        assert!(c.text.contains("节次：学校未排定"));
    }

    #[test]
    fn uid_is_stable_for_same_lesson() {
        let l = lesson("2026-11-25", 3, 4);
        let a = build("2026-2027-1", &[l.clone()]);
        let b = build("2026-2027-1", &[l]);
        let pick = |s: &str| {
            s.lines().find(|x| x.starts_with("UID:")).unwrap_or("").to_string()
        };
        assert_eq!(pick(&a.text), pick(&b.text));
        assert!(pick(&a.text).contains("@gzhmubox"));
    }
}
