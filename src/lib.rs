// 让 app 模块里原来的 `gzhmubox::xxx` 路径继续有效
extern crate self as gzhmubox;

mod app;

/// 测试里改 GZHMUBOX_CONFIG_DIR 必须串行：cred 与 edu 两个模块都会用它。
#[doc(hidden)]
pub static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub mod article;
pub mod channel;
pub mod fetch;
pub mod http;
pub mod keywords;
pub mod logs;
pub mod net;
pub mod net_auto;
pub mod usage;
pub mod update;
pub mod webvpn;
pub mod xk;
pub mod xkplan;
pub mod xkusheet;
pub mod parser;
pub mod portal;
pub mod power;
pub mod paths;
pub mod service;
pub mod sources;
pub mod store;


pub mod campus;
pub mod cred;
pub mod edu;
pub mod ics;
pub mod links;
pub mod sso;
pub mod selfsvc;

/// 桌面二进制与移动端入口共用同一个启动流程。
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    app::run()
}
