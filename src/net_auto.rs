//! 校园网掉线自动重登的后台守护。
//!
//! 前端轮询只在界面可见时有效；手机锁屏/退到后台后 WebView 定时器会停，
//! 所以这里用独立线程按固定间隔检查网关，Android 上由前台服务保活。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tauri::Emitter;

const CHECK_EVERY: Duration = Duration::from_secs(5);
const RETRY_AFTER_FAIL: Duration = Duration::from_secs(60);
const RETRY_AFTER_TRANSIENT: Duration = Duration::from_secs(10);
const RELOGIN_GAP: Duration = Duration::from_secs(30);
const FLAG_FILE: &str = "net-auto";

static ENABLED: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static THREAD_STARTED: AtomicBool = AtomicBool::new(false);
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

fn flag_path() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("GZHMUBOX_CONFIG_DIR") {
        return std::path::PathBuf::from(d).join(FLAG_FILE);
    }
    crate::paths::data_dir().join(FLAG_FILE)
}

pub fn read_flag() -> bool {
    std::fs::read_to_string(flag_path())
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
}

fn write_flag(on: bool) {
    let path = flag_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let r = if on {
        std::fs::write(&path, "1\n")
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    };
    if let Err(e) = r {
        crate::logs::warn("net_auto", format!("保存自动重登开关失败：{e}"));
    }
}

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if on {
        PAUSED.store(false, Ordering::Relaxed);
    }
    write_flag(on);
    #[cfg(target_os = "android")]
    android_service(on);
    if on {
        spawn_loop();
    }
}

pub fn pause() {
    PAUSED.store(true, Ordering::Relaxed);
}

pub fn resume() {
    PAUSED.store(false, Ordering::Relaxed);
}

/// 启动时读回上次的开关并接上后台线程；Android 的前台服务由 MainActivity 拉起。
pub fn start(app: tauri::AppHandle) {
    let _ = APP.set(app);
    let on = read_flag();
    ENABLED.store(on, Ordering::Relaxed);
    if on {
        spawn_loop();
    }
}

fn spawn_loop() {
    if THREAD_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("net-auto".into())
        .spawn(|| {
            crate::logs::info("net_auto", "后台自动重登线程已启动");
            let client = match crate::net::client() {
                Ok(c) => c,
                Err(e) => {
                    crate::logs::warn("net_auto", format!("创建 HTTP 客户端失败：{e}"));
                    return;
                }
            };
            let mut fail_until = Instant::now();
            loop {
                std::thread::sleep(CHECK_EVERY);
                if !is_enabled() || PAUSED.load(Ordering::Relaxed) {
                    continue;
                }
                if Instant::now() < fail_until {
                    continue;
                }
                let Some(cred) = crate::cred::get("net") else {
                    continue;
                };
                let account = cred.account.trim();
                if account.is_empty() || cred.password.is_empty() {
                    continue;
                }
                let st = crate::net::status_with_client(account, &client);
                if st.phase != crate::net::PHASE_UNAUTHED {
                    continue;
                }
                crate::logs::info("net_auto", "检测到未认证，尝试自动重登");
                match crate::net::login_with_client(&client, account, &cred.password) {
                    Ok(out) if out.ok => {
                        crate::logs::info("net_auto", "掉线自动重登成功");
                        fail_until = Instant::now() + RELOGIN_GAP;
                        if let Some(app) = APP.get() {
                            let _ = app.emit("net-changed", ());
                        }
                    }
                    Ok(out) => {
                        crate::logs::warn("net_auto", format!("自动重登未成功：{}", out.message));
                        let wait = if out.message.contains("密码") {
                            RETRY_AFTER_FAIL
                        } else {
                            RETRY_AFTER_TRANSIENT
                        };
                        fail_until = Instant::now() + wait;
                    }
                    Err(e) => {
                        crate::logs::warn("net_auto", format!("自动重登请求失败：{e}"));
                        fail_until = Instant::now() + RETRY_AFTER_TRANSIENT;
                    }
                }
            }
        });
}

#[cfg(target_os = "android")]
fn android_service(on: bool) {
    let ctx = ndk_context::android_context();
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }) else {
        crate::logs::warn("net_auto", "取 JavaVM 失败");
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        crate::logs::warn("net_auto", "附加 Java 线程失败");
        return;
    };
    let Ok(class) = env.find_class("cn/gzmu/gzhmubox/NetGuard") else {
        crate::logs::warn("net_auto", "找不到 NetGuard 类");
        return;
    };
    let r = env.call_static_method(
        class,
        "setEnabled",
        "(Z)V",
        &[jni::objects::JValue::Bool(on as u8)],
    );
    if let Err(e) = r {
        crate::logs::warn("net_auto", format!("调用 NetGuard 失败：{e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_roundtrip_uses_config_dir() {
        let _g = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gzhmubox-net-auto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        unsafe { std::env::set_var("GZHMUBOX_CONFIG_DIR", &dir) };
        assert!(!read_flag());
        write_flag(true);
        assert!(read_flag());
        write_flag(false);
        assert!(!read_flag());
        unsafe { std::env::remove_var("GZHMUBOX_CONFIG_DIR") };
        let _ = std::fs::remove_dir_all(&dir);
    }
}
