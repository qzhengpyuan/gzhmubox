//! 校园网用量快照：每查一次账户信息就记一条，用来在界面里画趋势。
//!
//! 存 `net-history.json`，按日期去重（同一天只留最后一次），最多保留 180 天。
//! 这些数是学校接口原样给的（`use_flow` 形如 `7.81GB`），我们只做单位换算，不推算。

use std::path::{Path, PathBuf};

const FILE: &str = "net-history.json";
const MAX_POINTS: usize = 180;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Point {
    /// `YYYY-MM-DD`
    pub date: String,
    /// 本期已用流量（GB）
    pub used_gb: f64,
    /// 本期可用流量（GB）
    pub avail_gb: f64,
    /// 余额（元）
    pub balance: f64,
}

pub fn file(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

pub fn load(dir: &Path) -> Vec<Point> {
    let Ok(text) = std::fs::read_to_string(file(dir)) else {
        return Vec::new();
    };
    let Ok(mut v) = serde_json::from_str::<Vec<Point>>(&text) else {
        return Vec::new();
    };
    v.sort_by(|a, b| a.date.cmp(&b.date));
    v
}

/// 记一条快照：同一天覆盖，超出上限丢最旧的。
pub fn record(dir: &Path, p: Point) -> Vec<Point> {
    if p.date.is_empty() {
        return load(dir);
    }
    let mut v = load(dir);
    match v.iter_mut().find(|x| x.date == p.date) {
        Some(slot) => *slot = p,
        None => v.push(p),
    }
    v.sort_by(|a, b| a.date.cmp(&b.date));
    if v.len() > MAX_POINTS {
        let drop = v.len() - MAX_POINTS;
        v.drain(0..drop);
    }
    if let Some(parent) = file(dir).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(file(dir), serde_json::to_string_pretty(&v).unwrap_or_default());
    v
}

/// `7.81GB` / `930MB` / `1.2TB` → GB。
pub fn flow_gb(raw: &str) -> Option<f64> {
    let s = raw.trim().replace(' ', "");
    if s.is_empty() {
        return None;
    }
    let upper = s.to_uppercase();
    let (num, unit): (&str, &str) = if let Some(i) = upper.find(|c: char| c.is_alphabetic()) {
        (&upper[..i], &upper[i..])
    } else {
        (upper.as_str(), "")
    };
    let n: f64 = num.parse().ok()?;
    let k = match unit {
        "TB" | "T" => 1024.0,
        "GB" | "G" => 1.0,
        "MB" | "M" => 1.0 / 1024.0,
        "KB" | "K" => 1.0 / 1024.0 / 1024.0,
        "" | "B" => 1.0 / 1024.0 / 1024.0 / 1024.0,
        _ => return None,
    };
    Some(n * k)
}

/// `0 Yuan` / `¥12.5` → 12.5
pub fn balance_yuan(raw: &str) -> Option<f64> {
    let s = raw.trim();
    let num: String = s
        .chars()
        .skip_while(|c| !(c.is_ascii_digit() || *c == '-' || *c == '.'))
        .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.')
        .collect();
    num.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_units() {
        assert_eq!(flow_gb("7.81GB"), Some(7.81));
        assert_eq!(flow_gb("930MB").map(|v| (v * 1000.0).round() / 1000.0), Some(0.908));
        assert_eq!(flow_gb("1.5TB"), Some(1536.0));
        assert_eq!(flow_gb(""), None);
        assert_eq!(flow_gb("不限量"), None);
    }

    #[test]
    fn balance_parse() {
        assert_eq!(balance_yuan("0 Yuan"), Some(0.0));
        assert_eq!(balance_yuan("¥12.50"), Some(12.5));
        assert_eq!(balance_yuan(""), None);
    }

    #[test]
    fn record_dedupes_by_date() {
        let dir = std::env::temp_dir().join("gzhmubox-usage-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        record(&dir, Point { date: "2026-11-27".into(), used_gb: 1.0, ..Default::default() });
        record(&dir, Point { date: "2026-11-28".into(), used_gb: 2.0, ..Default::default() });
        record(&dir, Point { date: "2026-11-28".into(), used_gb: 3.5, ..Default::default() });
        let v = load(&dir);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].used_gb, 3.5);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
