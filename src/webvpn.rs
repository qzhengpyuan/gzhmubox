//! 校外访问用的 WebVPN 地址加密。
//!
//! 学校 WebVPN 的做法：把内网 URL 的 host 用 AES-128-CFB 加密（密钥与 IV 都是
//! `wrdvpnisthebest!`），前面拼上 IV 的十六进制，再挂到
//! `https://webvpn.gzhmu.edu.cn/{scheme}[-{port}]/{加密 host}{原路径}` 下面。
//! 这套算法和 gzhmu-api 的 `Gzhmu.encrypt_host` / `encrypt_url` 一致。
//!
//!   http://jwgl.gzhmu.edu.cn/jsxsd/
//!   -> https://webvpn.gzhmu.edu.cn/http/77726476706e69737468656265737421fae0469069377258731dc7a99c406d36d6/jsxsd/

use aes::cipher::{AsyncStreamCipher, KeyIvInit};
use aes::Aes128;

type CfbEnc = cfb_mode::Encryptor<Aes128>;

/// 学校 WebVPN 用的固定密钥与 IV（与 gzhmu-api 相同）。
const KEY: &[u8; 16] = b"wrdvpnisthebest!";
const IV: &[u8; 16] = b"wrdvpnisthebest!";

/// 加密主机名：返回 `IV 十六进制 + 密文十六进制`。
pub fn encrypt_host(host: &str) -> String {
    let mut buf = host.as_bytes().to_vec();
    let cipher = CfbEnc::new(KEY.into(), IV.into());
    cipher.encrypt(&mut buf);
    format!("{}{}", hex::encode(IV), hex::encode(buf))
}

/// 把内网 URL 换成 WebVPN URL。只支持 http / https。
pub fn encrypt_url(url: &str) -> Result<String, String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| format!("不是完整 URL：{url}"))?;
    if scheme != "http" && scheme != "https" {
        return Err(format!("只支持 http/https：{url}"));
    }
    let (authority, tail) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h, Some(p)),
        _ => (authority, None),
    };
    let encrypted = encrypt_host(host);
    let mut path = String::from("/");
    path.push_str(scheme);
    if let Some(p) = port {
        path.push('-');
        path.push_str(p);
    }
    path.push('/');
    path.push_str(&encrypted);
    path.push_str(tail);
    Ok(format!("https://webvpn.gzhmu.edu.cn{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 这两个期望值直接取自 gzhmu-api 的文档字符串，改算法就会挂
    #[test]
    fn encrypts_host_like_the_library() {
        assert_eq!(
            encrypt_host("jwgl.gzhmu.edu.cn"),
            "77726476706e69737468656265737421fae0469069377258731dc7a99c406d36d6"
        );
    }

    #[test]
    fn encrypts_url_like_the_library() {
        assert_eq!(
            encrypt_url("http://jwgl.gzhmu.edu.cn/jsxsd/").unwrap(),
            "https://webvpn.gzhmu.edu.cn/http/77726476706e69737468656265737421fae0469069377258731dc7a99c406d36d6/jsxsd/"
        );
    }

    #[test]
    fn keeps_port_and_query() {
        let u = encrypt_url("http://192.168.12.3:801/eportal/portal/login?lang=en&a=1").unwrap();
        assert!(u.starts_with("https://webvpn.gzhmu.edu.cn/http-801/77726476706e"));
        assert!(u.ends_with("/eportal/portal/login?lang=en&a=1"));
    }
}

/// 资源清单里给的是校内地址（可能是 host、完整 URL，或已经是 webvpn 地址），
/// 统一算成一个可以在 WebVPN 窗口里打开的地址。
pub fn resource_url(target: &str) -> String {
    let t = target.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.contains("webvpn.gzhmu.edu.cn") {
        return t.to_string();
    }
    if t.starts_with("http://") || t.starts_with("https://") {
        return encrypt_url(t).unwrap_or_else(|_| t.to_string());
    }
    if t.contains('/') {
        return encrypt_url(&format!("https://{t}")).unwrap_or_else(|_| t.to_string());
    }
    format!("https://webvpn.gzhmu.edu.cn/https/{}/", encrypt_host(t))
}

#[cfg(test)]
mod resource_tests {
    use super::resource_url;

    #[test]
    fn portal_url_goes_through_vpn() {
        let u = resource_url("https://portal.gzhmu.edu.cn/portal");
        assert!(u.starts_with("https://webvpn.gzhmu.edu.cn/https/"), "{u}");
        assert!(u.ends_with("/portal"), "{u}");
    }

    #[test]
    fn bare_host_gets_slash() {
        let u = resource_url("lib.gzhmu.edu.cn");
        assert!(u.starts_with("https://webvpn.gzhmu.edu.cn/https/"), "{u}");
        assert!(u.ends_with('/'), "{u}");
    }

    #[test]
    fn already_vpn_url_untouched() {
        let u = "https://webvpn.gzhmu.edu.cn/https/abc/portal";
        assert_eq!(resource_url(u), u);
    }
}
