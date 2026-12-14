//! 运行日志：内存里留最近 500 行，同时按天落到 `<数据目录>/logs`。
//!
//! 落盘失败不影响功能，只往 stderr 报一句；panic hook 里禁止阻塞取锁，
//! 否则二次 panic 会吞掉原始报错。

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

const CAP: usize = 500;
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const KEEP_DAYS: i64 = 7;

static BUF: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static SINK: Mutex<Option<Sink>> = Mutex::new(None);
static DIR: OnceLock<PathBuf> = OnceLock::new();

static RE_KV: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)(password|passwd|pwd|captcha|ticket|tgc|token|secret|code)=([^&\s;]+)")
        .unwrap()
});
static RE_ID: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"\b20\d{8,10}\b").unwrap());
static RE_COOKIE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)cookie:[^\r\n]*").unwrap());

struct Sink {
    dir: PathBuf,
    day: String,
    file: File,
    bytes: u64,
}

impl Sink {
    fn open(dir: &Path, day: &str) -> std::io::Result<Sink> {
        let path = dir.join(file_name(day));
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        set_mode(&path, 0o600);
        let bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Sink { dir: dir.to_path_buf(), day: day.to_string(), file, bytes })
    }

    fn write(&mut self, line: &str) -> std::io::Result<()> {
        let day = day_key();
        if day != self.day {
            self.switch_day(&day)?;
        }
        if self.bytes >= MAX_BYTES {
            self.rotate()?;
        }
        writeln!(self.file, "{line}")?;
        self.bytes = self
            .file
            .metadata()
            .map(|m| m.len())
            .unwrap_or(self.bytes + line.len() as u64 + 1);
        Ok(())
    }

    fn switch_day(&mut self, day: &str) -> std::io::Result<()> {
        let path = self.dir.join(file_name(day));
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        set_mode(&path, 0o600);
        self.file = file;
        self.day = day.to_string();
        self.bytes = self.file.metadata().map(|m| m.len()).unwrap_or(0);
        prune(&self.dir, chrono::Local::now().date_naive());
        Ok(())
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        let cur = self.dir.join(file_name(&self.day));
        let bak = self.dir.join(format!("app-{}.1.log", self.day));
        let _ = std::fs::remove_file(&bak);
        std::fs::rename(&cur, &bak)?;
        self.file = OpenOptions::new().create(true).write(true).truncate(true).open(&cur)?;
        set_mode(&cur, 0o600);
        self.bytes = 0;
        Ok(())
    }
}

fn file_name(day: &str) -> String {
    format!("app-{day}.log")
}

/// 目录 700、文件 600：日志里有请求地址与账号线索，别给同机其它用户读。
fn set_mode(p: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (p, mode);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn day_key() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn push(buf: &mut VecDeque<String>, line: &str) {
    if buf.len() >= CAP {
        buf.pop_front();
    }
    buf.push_back(line.to_string());
}

/// 打码：密码类键值、学号、整条 Cookie 头。日志要能贴给 agent，就不能带凭证。
pub fn redact(s: &str) -> String {
    let kv = RE_KV.replace_all(s, "$1=***");
    let id = RE_ID.replace_all(&kv, "20****");
    RE_COOKIE.replace_all(&id, "Cookie: ***").to_string()
}

fn log(level: char, tag: &str, msg: &str) {
    let line = redact(&format!("{} {level} {tag} {msg}", stamp()));
    {
        let mut buf = lock(&BUF);
        push(&mut buf, &line);
    }
    let mut sink = lock(&SINK);
    if let Some(s) = sink.as_mut() {
        if let Err(e) = s.write(&line) {
            eprintln!("写日志失败：{e}");
        }
    }
}

pub fn info(tag: &str, msg: impl AsRef<str>) {
    log('I', tag, msg.as_ref());
}

pub fn warn(tag: &str, msg: impl AsRef<str>) {
    log('W', tag, msg.as_ref());
}

pub fn error(tag: &str, msg: impl AsRef<str>) {
    log('E', tag, msg.as_ref());
}

/// 建目录、开当天文件、清过期文件，然后写一行启动信息。
pub fn init(dir: impl Into<PathBuf>) {
    let dir = dir.into();
    let _ = DIR.set(dir.clone());
    let logs = dir.join("logs");
    if let Err(e) = std::fs::create_dir_all(&logs) {
        eprintln!("建日志目录失败（{}）：{e}", logs.display());
        return;
    }
    set_mode(&logs, 0o700);
    prune(&logs, chrono::Local::now().date_naive());
    let day = day_key();
    *lock(&SINK) = match Sink::open(&logs, &day) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("打开日志文件失败（{}）：{e}", logs.display());
            None
        }
    };
    info(
        "启动",
        format!(
            "gzhmubox {} {} {} 数据目录 {} 通道 {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            dir.display(),
            crate::channel::mode_in(&dir)
        ),
    );
}

/// 只删 `app-*.log*` 里 7 天以前的；日期取自文件名，不看 mtime（拷贝/解包会改 mtime）。
fn prune(dir: &Path, today: chrono::NaiveDate) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(day) = day_of(&name) else { continue };
        let Ok(d) = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") else { continue };
        if (today - d).num_days() >= KEEP_DAYS {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn day_of(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("app-")?;
    let day = rest.get(..10)?;
    if rest.as_bytes().get(10) != Some(&b'.') {
        return None;
    }
    let b = day.as_bytes();
    if b.len() == 10 && b[4] == b'-' && b[7] == b'-' && day.chars().all(|c| c.is_ascii_digit() || c == '-') {
        Some(day)
    } else {
        None
    }
}

/// 最近的 `limit` 行与缓冲总行数。
pub fn tail(limit: usize) -> (Vec<String>, usize) {
    let buf = lock(&BUF);
    let total = buf.len();
    let take = limit.min(total);
    (buf.iter().skip(total - take).cloned().collect(), total)
}

pub fn today_file() -> Option<PathBuf> {
    let dir = DIR.get()?;
    Some(dir.join("logs").join(file_name(&day_key())))
}

/// 当天文件 + 文件里还没有的缓冲行。两者是同一条流的「已落盘」与「最近若干行」，
/// 直接拼会把最近的行重复一遍，所以先算文件尾部与缓冲前缀的最大重合。
fn merge_lines(file: &[String], buf: &[String]) -> Vec<String> {
    let mut k = buf.len().min(file.len());
    while k > 0 && file[file.len() - k..] != buf[..k] {
        k -= 1;
    }
    let mut out = file.to_vec();
    out.extend_from_slice(&buf[k..]);
    out
}

/// 当天文件 + 缓冲，写成新的导出文件；导出失败要把原因带回给界面。
pub fn export() -> Result<(PathBuf, u64, usize), String> {
    let dir = DIR.get().ok_or_else(|| "日志目录还没准备好".to_string())?.join("logs");
    std::fs::create_dir_all(&dir).map_err(|e| format!("导出日志失败：{e}"))?;
    let (buf, _) = tail(CAP);
    let file: Vec<String> = std::fs::read_to_string(dir.join(file_name(&day_key())))
        .map(|t| t.lines().map(|l| l.to_string()).collect())
        .unwrap_or_default();
    let lines = merge_lines(&file, &buf);
    let mut text = String::new();
    for l in &lines {
        text.push_str(l);
        text.push('\n');
    }
    let name = format!("export-{}.txt", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let path = dir.join(name);
    std::fs::write(&path, &text).map_err(|e| format!("导出日志失败：{e}"))?;
    set_mode(&path, 0o600);
    let bytes = text.len() as u64;
    let n = text.lines().count();
    Ok((path, bytes, n))
}

pub fn clear() {
    {
        let mut buf = lock(&BUF);
        buf.clear();
    }
    let Some(dir) = DIR.get().cloned() else { return };
    let logs = dir.join("logs");
    // 先放掉文件句柄，Windows 上不放开就删不掉
    drop(lock(&SINK).take());
    if let Ok(rd) = std::fs::read_dir(&logs) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let ours = (n.starts_with("app-") && n.ends_with(".log"))
                || (n.starts_with("export-") && n.ends_with(".txt"));
            if ours {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    *lock(&SINK) = Sink::open(&logs, &day_key()).ok();
}

/// panic 那一行也要进日志：hook 里只 try_lock，取不到就自己追加，绝不再 panic。
pub fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = match info.payload().downcast_ref::<&str>() {
            Some(s) => (*s).to_string(),
            None => match info.payload().downcast_ref::<String>() {
                Some(s) => s.clone(),
                None => "未知 panic".to_string(),
            },
        };
        let loc = info
            .location()
            .map(|l| format!(" {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let line = redact(&format!("{} E panic {msg}{loc}", stamp()));
        if let Ok(mut buf) = BUF.try_lock() {
            push(&mut buf, &line);
        }
        let written = match SINK.try_lock() {
            Ok(mut sink) => match sink.as_mut() {
                Some(s) => {
                    let _ = s.write(&line);
                    true
                }
                None => false,
            },
            Err(_) => false,
        };
        if !written {
            write_append(&line);
        }
        prev(info);
    }));
}

fn write_append(line: &str) {
    let Some(dir) = DIR.get() else { return };
    let path = dir.join("logs").join(file_name(&day_key()));
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gzh-diag-log-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn export_merge_does_not_repeat_tail() {
        let v = |s: &str| s.split('|').map(|x| x.to_string()).collect::<Vec<_>>();
        let file = v("a|b|c");
        // 缓冲是文件的后缀：导出就是文件本身
        assert_eq!(merge_lines(&file, &v("b|c")), file);
        assert_eq!(merge_lines(&file, &v("c")), file);
        // 缓冲整段覆盖：没有重复
        assert_eq!(merge_lines(&v("a|b"), &v("c|d")), v("a|b|c|d"));
        // 文件写了 2 行后落盘失败：补上文件里没有的
        assert_eq!(merge_lines(&v("a|b"), &v("a|b|c|d")), v("a|b|c|d"));
        // 文件还没建：全用缓冲
        assert_eq!(merge_lines(&[], &v("a|b")), v("a|b"));
        assert!(merge_lines(&[], &[]).is_empty());
    }

    #[test]
    fn redact_masks_credentials() {
        assert_eq!(redact("password=abc123&user=x"), "password=***&user=x");
        assert_eq!(redact("captcha=9f2e"), "captcha=***");
        assert_eq!(redact("ticket=ST-12345"), "ticket=***");
        assert_eq!(redact("TGC=abc; path=/"), "TGC=***; path=/");
        assert_eq!(redact("access_token=xyz"), "access_token=***");
    }

    #[test]
    fn redact_masks_student_id_only() {
        assert_eq!(redact("学号 2024110001 登录"), "学号 20**** 登录");
        assert_eq!(redact("端口 8080 正常"), "端口 8080 正常");
        assert_eq!(redact("2026-12-15 01:20:03 I 启动"), "2026-12-15 01:20:03 I 启动");
    }

    #[test]
    fn redact_masks_whole_cookie_header() {
        assert_eq!(redact("Cookie: JSESSIONID=abc; tgc=xyz"), "Cookie: ***");
        assert_eq!(redact("cookie: a=b"), "Cookie: ***");
    }

    #[test]
    fn redact_keeps_clean_text() {
        let s = "2026-12-15 01:20:03 I cmd_log_tail 3ms ok";
        assert_eq!(redact(s), s);
    }

    #[test]
    fn buffer_keeps_last_lines() {
        for i in 0..(CAP + 40) {
            log('I', "test", &format!("n{i}"));
        }
        let (lines, total) = tail(CAP);
        assert_eq!(total, CAP);
        assert_eq!(lines.len(), CAP);
        assert!(lines.last().unwrap().contains(&format!("n{}", CAP + 39)));
    }

    #[test]
    fn prune_keeps_recent_and_foreign_files() {
        let d = tmp_dir("prune");
        for n in ["01", "02", "03", "04", "05", "06", "07", "08", "09"] {
            std::fs::write(d.join(format!("app-2026-12-{n}.log")), "x").unwrap();
        }
        std::fs::write(d.join("app-2026-12-09.1.log"), "x").unwrap();
        std::fs::write(d.join("export-2026-12-01.txt"), "x").unwrap();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        prune(&d, today);
        let mut left: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        left.sort();
        assert_eq!(left, vec!["app-2026-12-09.1.log", "app-2026-12-09.log", "export-2026-12-01.txt"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rotates_at_size_limit() {
        let d = tmp_dir("rotate");
        let day = day_key();
        let cur = d.join(format!("app-{day}.log"));
        std::fs::write(&cur, "old\n").unwrap();
        let mut s = Sink::open(&d, &day).unwrap();
        s.bytes = MAX_BYTES;
        s.write("hello").unwrap();
        let bak = d.join(format!("app-{day}.1.log"));
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), "old\n");
        assert_eq!(std::fs::read_to_string(&cur).unwrap(), "hello\n");
        assert!(s.bytes < MAX_BYTES);
        let _ = std::fs::remove_dir_all(&d);
    }
}
