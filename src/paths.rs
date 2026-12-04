//! 数据目录的唯一来源。
//!
//! 桌面是 `~/.config/gzhmubox`；Android 上没有 `HOME`，只能用系统给的应用私有目录，
//! 该目录必须在启动时由 `AppHandle` 取一次（见 `app::data_dir`），其余模块一律读这里。

use std::path::PathBuf;
use std::sync::OnceLock;

static DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set(dir: PathBuf) {
    let _ = DIR.set(dir);
}

pub fn data_dir() -> PathBuf {
    DIR.get().cloned().unwrap_or_else(|| {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".config").join("gzhmubox")
    })
}

/// 数据目录下的某个文件，顺带把目录建出来。
pub fn file(name: &str) -> PathBuf {
    let d = data_dir();
    let _ = std::fs::create_dir_all(&d);
    d.join(name)
}
