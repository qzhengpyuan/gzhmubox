//! HTTP 客户端的统一入口。
//!
//! Android 上 rustls 默认走 `rustls-platform-verifier`，它必须先拿 JNI 上下文
//! 初始化，否则第一次请求就 panic（`Expect rustls-platform-verifier to be
//! initialized`）。这里在 Android 上改为内置 Mozilla 根证书，桌面端保持系统根证书。

#[cfg(target_os = "android")]
fn android_tls() -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("rustls 协议版本")
    .with_root_certificates(roots)
    .with_no_client_auth()
}

#[cfg(target_os = "android")]
fn with_android_tls_blocking(b: reqwest::blocking::ClientBuilder) -> reqwest::blocking::ClientBuilder {
    b.use_preconfigured_tls(android_tls())
}

#[cfg(target_os = "android")]
fn with_android_tls_async(b: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    b.use_preconfigured_tls(android_tls())
}

#[cfg(not(target_os = "android"))]
fn with_android_tls_blocking(b: reqwest::blocking::ClientBuilder) -> reqwest::blocking::ClientBuilder {
    b
}

#[cfg(not(target_os = "android"))]
fn with_android_tls_async(b: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    b
}

/// 阻塞式客户端构造器（桌面与 Android 行为一致，只有证书来源不同）。
pub fn blocking() -> reqwest::blocking::ClientBuilder {
    with_android_tls_blocking(reqwest::blocking::Client::builder())
}

/// 异步客户端构造器。
pub fn async_builder() -> reqwest::ClientBuilder {
    with_android_tls_async(reqwest::Client::builder())
}
