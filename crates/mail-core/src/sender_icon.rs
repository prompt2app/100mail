//! 发件人图标（round2 §15）。
//!
//! 获取顺序：`https://<发件人域名>/apple-touch-icon.png` → `https://<发件人域名>/favicon.ico`。
//! （BIMI 的 DNS TXT 查询需要 DNS 解析库，当前未接入，见 DESIGN.md「发件人图标」。）
//!
//! 隐私约束：
//! - 只请求发件人自己的域名，不经过第三方图标服务；
//! - 不带 Cookie（reqwest 未开启 cookie store，也不手动附加 Cookie）；
//! - 只允许 https；超时 3 秒（整个请求含读取响应体）；重定向最多 3 次；
//! - 大小上限 256KB（先看 Content-Length，再边读边计数）；
//! - 只接受图片类型：Content-Type 必须是 image/*（若给出），且响应体魔数必须是 PNG / JPEG / GIF / WebP / ICO。
//!   SVG、HTML 等一律拒绝（SVG 可含脚本）。返回 data URL，前端不直接访问网络。
//! - 公共邮箱域名（qq.com、gmail.com …）直接跳过，不发请求。
//! - 本地缓存 7 天，成功和失败（负缓存）都缓存。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 单个图标响应体的上限。
pub const MAX_ICON_BYTES: usize = 256 * 1024;
/// 单次请求（含读取响应体）的超时。
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(3);
/// 缓存有效期（秒）：7 天。
pub const CACHE_TTL_SECS: u64 = 7 * 24 * 3600;
const MAX_REDIRECTS: usize = 3;

/// 公共邮箱域名：这些域名的发件人是个人，不取网站图标（直接用首字母头像）。
const PUBLIC_MAIL_DOMAINS: &[&str] = &[
    "qq.com",
    "foxmail.com",
    "163.com",
    "126.com",
    "yeah.net",
    "188.com",
    "sina.com",
    "sina.cn",
    "sohu.com",
    "139.com",
    "189.cn",
    "aliyun.com",
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "outlook.cn",
    "hotmail.com",
    "live.com",
    "live.cn",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "yahoo.com",
    "yahoo.com.cn",
    "yahoo.co.jp",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "zoho.com",
    "yandex.com",
    "gmx.com",
    "gmx.net",
];

/// 把发件人域名规范化：去首尾空白、去掉前导 `@`、转小写、去掉结尾的 `.`。
/// 不是合法域名（无点、含非法字符、标签以 `-` 开头或结尾、IP 字面量）返回 None。
pub fn normalize_domain(input: &str) -> Option<String> {
    let d = input.trim().trim_start_matches('@').trim_end_matches('.').to_ascii_lowercase();
    if d.is_empty() || d.len() > 253 || !d.contains('.') {
        return None;
    }
    for label in d.split('.') {
        if label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-') {
            return None;
        }
        if !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
    }
    // 纯数字的最后一段 = IP 地址（1.2.3.4），不取图标
    if d.rsplit('.').next().map(|l| l.bytes().all(|b| b.is_ascii_digit())).unwrap_or(false) {
        return None;
    }
    Some(d)
}

/// 是否公共邮箱域名（精确匹配，或其子域名）。输入应已规范化。
pub fn is_public_mail_domain(domain: &str) -> bool {
    PUBLIC_MAIL_DOMAINS
        .iter()
        .any(|p| domain == *p || domain.ends_with(&format!(".{p}")))
}

/// 根据魔数判断是否为允许的光栅图片，返回 MIME。
pub fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 {
        return None;
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("image/x-icon");
    }
    None
}

/// 响应被拒的原因（用于日志与测试）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconReject {
    TooLarge,
    NotImageType,
    UnsupportedFormat,
    Empty,
}

/// 校验响应：大小、Content-Type、魔数。通过则返回 MIME。
pub fn check_icon_response(content_type: Option<&str>, bytes: &[u8]) -> Result<&'static str, IconReject> {
    if bytes.is_empty() {
        return Err(IconReject::Empty);
    }
    if bytes.len() > MAX_ICON_BYTES {
        return Err(IconReject::TooLarge);
    }
    if let Some(ct) = content_type {
        let ct = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if !ct.starts_with("image/") {
            return Err(IconReject::NotImageType);
        }
    }
    sniff_image_mime(bytes).ok_or(IconReject::UnsupportedFormat)
}

/// 组成 data URL。
pub fn to_data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// 候选图标地址（按顺序尝试）。`domain` 必须已规范化。
pub fn candidate_urls(domain: &str) -> Vec<String> {
    vec![
        format!("https://{domain}/apple-touch-icon.png"),
        format!("https://{domain}/favicon.ico"),
    ]
}

/// 本地图标缓存：每个域名一个 JSON 文件（文件名 = sha256(域名)）。
pub struct IconCache {
    dir: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    fetched_at: u64,
    /// None = 负缓存（取过但失败）
    data_url: Option<String>,
}

impl IconCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        IconCache { dir: dir.into() }
    }

    fn path_for(&self, domain: &str) -> PathBuf {
        let hash = format!("{:x}", Sha256::digest(domain.as_bytes()));
        self.dir.join(format!("{hash}.json"))
    }

    /// 命中且未过期：Some(Some(url)) = 图标；Some(None) = 负缓存；None = 未命中或已过期。
    pub fn get(&self, domain: &str, now: u64) -> Option<Option<String>> {
        let raw = fs::read_to_string(self.path_for(domain)).ok()?;
        let entry: CacheEntry = serde_json::from_str(&raw).ok()?;
        if now.saturating_sub(entry.fetched_at) >= CACHE_TTL_SECS {
            return None;
        }
        Some(entry.data_url)
    }

    pub fn put(&self, domain: &str, data_url: Option<String>, now: u64) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let entry = CacheEntry { fetched_at: now, data_url };
        let body = serde_json::to_string(&entry).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        let path = self.path_for(domain);
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, body)?;
        fs::rename(tmp, path)
    }
}

/// 构建图标请求用的 HTTP 客户端：不带 Cookie、超时 3 秒、有限重定向。
/// `https_only` 为 true 时拒绝 http（生产环境）；测试里用本地 http 服务时为 false。
pub fn build_client(https_only: bool) -> Result<reqwest::Client, String> {
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = tokio_rustls::rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .timeout(FETCH_TIMEOUT)
        .connect_timeout(FETCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
        .https_only(https_only)
        .user_agent("100mail-sender-icon")
        .build()
        .map_err(|e| format!("图标请求客户端初始化失败：{e}"))
}

/// 请求一个图标地址并校验，成功返回 data URL。失败返回原因（不对外暴露给界面）。
pub async fn fetch_image(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    if let Some(len) = resp.content_length() {
        if len > MAX_ICON_BYTES as u64 {
            return Err("图标过大".into());
        }
    }
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("读取失败：{e}"))? {
        if buf.len() + chunk.len() > MAX_ICON_BYTES {
            return Err("图标过大".into());
        }
        buf.extend_from_slice(&chunk);
    }
    let mime = check_icon_response(content_type.as_deref(), &buf).map_err(|r| format!("{r:?}"))?;
    Ok(to_data_url(mime, &buf))
}

/// 解析发件人图标：先查缓存，未命中则按候选地址依次获取，结果（含失败）写入缓存。
/// 不合法或公共邮箱域名直接返回 None（不请求、不缓存）。
pub async fn resolve_sender_icon(
    client: &reqwest::Client,
    cache: &IconCache,
    raw_domain: &str,
    now: u64,
) -> Option<String> {
    let domain = normalize_domain(raw_domain)?;
    if is_public_mail_domain(&domain) {
        return None;
    }
    if let Some(hit) = cache.get(&domain, now) {
        return hit;
    }
    let mut found = None;
    for url in candidate_urls(&domain) {
        if let Ok(data) = fetch_image(client, &url).await {
            found = Some(data);
            break;
        }
    }
    let _ = cache.put(&domain, found.clone(), now);
    found
}

/// 缓存文件所在目录（相对数据目录）。
pub fn cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("sender-icons")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];

    #[test]
    fn normalize_accepts_and_rejects() {
        assert_eq!(normalize_domain(" @GitHub.com. ").as_deref(), Some("github.com"));
        assert_eq!(normalize_domain("apple.com").as_deref(), Some("apple.com"));
        assert_eq!(normalize_domain("localhost"), None);
        assert_eq!(normalize_domain("192.168.1.1"), None);
        assert_eq!(normalize_domain("bad_name.com"), None);
        assert_eq!(normalize_domain("-x.com"), None);
        assert_eq!(normalize_domain("a..com"), None);
        assert_eq!(normalize_domain(""), None);
    }

    #[test]
    fn public_mail_domains_are_skipped() {
        for d in ["qq.com", "gmail.com", "163.com", "outlook.com", "icloud.com", "foxmail.com"] {
            assert!(is_public_mail_domain(d), "{d} should be public");
        }
        assert!(is_public_mail_domain("mail.gmail.com"));
        assert!(!is_public_mail_domain("github.com"));
        assert!(!is_public_mail_domain("example-corp.com"));
        // 类似后缀但不是子域名
        assert!(!is_public_mail_domain("notqq.com"));
    }

    #[test]
    fn sniff_rejects_svg_and_html() {
        assert_eq!(sniff_image_mime(PNG), Some("image/png"));
        assert_eq!(sniff_image_mime(b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"), None);
        assert_eq!(sniff_image_mime(b"<!DOCTYPE html><html></html>"), None);
        assert_eq!(sniff_image_mime(b"short"), None);
    }

    #[test]
    fn response_checks_reject_non_image_and_oversized() {
        assert_eq!(check_icon_response(Some("image/png"), PNG), Ok("image/png"));
        assert_eq!(check_icon_response(Some("text/html; charset=utf-8"), PNG), Err(IconReject::NotImageType));
        assert_eq!(check_icon_response(Some("image/svg+xml"), b"<svg></svg>xxxxxxxxxxxx"), Err(IconReject::UnsupportedFormat));
        assert_eq!(check_icon_response(None, PNG), Ok("image/png"));
        let big = {
            let mut v = PNG.to_vec();
            v.resize(MAX_ICON_BYTES + 1, 0);
            v
        };
        assert_eq!(check_icon_response(Some("image/png"), &big), Err(IconReject::TooLarge));
        assert_eq!(check_icon_response(Some("image/png"), &[]), Err(IconReject::Empty));
    }

    #[test]
    fn cache_hit_negative_hit_and_expiry() {
        let dir = tempfile::tempdir().unwrap();
        let cache = IconCache::new(dir.path().join("sender-icons"));
        let now = 1_000_000u64;
        assert_eq!(cache.get("github.com", now), None);
        cache.put("github.com", Some("data:image/png;base64,AAAA".into()), now).unwrap();
        assert_eq!(cache.get("github.com", now + 10), Some(Some("data:image/png;base64,AAAA".into())));
        cache.put("nothing.example", None, now).unwrap();
        assert_eq!(cache.get("nothing.example", now + 1), Some(None));
        // 7 天后过期
        assert_eq!(cache.get("github.com", now + CACHE_TTL_SECS), None);
        assert_eq!(cache.get("nothing.example", now + CACHE_TTL_SECS - 1), Some(None));
    }

    /// 起一个只回一次响应的本地 http 服务，返回 base url。
    fn serve_once(status: &str, content_type: &str, body: Vec<u8>, declared_len: Option<usize>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            declared_len.unwrap_or(body.len())
        );
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut req = [0u8; 2048];
                let _ = s.read(&mut req);
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
            }
        });
        format!("http://{addr}/icon")
    }

    #[tokio::test]
    async fn fetch_accepts_valid_png() {
        let url = serve_once("200 OK", "image/png", PNG.to_vec(), None);
        let client = build_client(false).unwrap();
        let data = fetch_image(&client, &url).await.unwrap();
        assert!(data.starts_with("data:image/png;base64,"));
    }

    #[tokio::test]
    async fn fetch_rejects_html_body() {
        let url = serve_once("200 OK", "text/html", b"<html>not an icon</html>".to_vec(), None);
        let client = build_client(false).unwrap();
        assert!(fetch_image(&client, &url).await.is_err());
    }

    #[tokio::test]
    async fn fetch_rejects_oversized_declared_length() {
        let url = serve_once("200 OK", "image/png", PNG.to_vec(), Some(MAX_ICON_BYTES + 1));
        let client = build_client(false).unwrap();
        let err = fetch_image(&client, &url).await.unwrap_err();
        assert!(err.contains("过大"), "{err}");
    }

    #[tokio::test]
    async fn fetch_rejects_oversized_body_without_length() {
        let mut body = PNG.to_vec();
        body.resize(MAX_ICON_BYTES + 100, 1);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut req = [0u8; 2048];
                let _ = s.read(&mut req);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nConnection: close\r\n\r\n");
                let _ = s.write_all(&body);
            }
        });
        let client = build_client(false).unwrap();
        let err = fetch_image(&client, &format!("http://{addr}/x")).await.unwrap_err();
        assert!(err.contains("过大"), "{err}");
    }

    #[tokio::test]
    async fn resolve_skips_public_domains_without_request_or_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = IconCache::new(dir.path());
        let client = build_client(true).unwrap();
        assert_eq!(resolve_sender_icon(&client, &cache, "qq.com", 1).await, None);
        assert_eq!(cache.get("qq.com", 1), None);
    }

    #[tokio::test]
    async fn resolve_uses_negative_cache_without_network() {
        let dir = tempfile::tempdir().unwrap();
        let cache = IconCache::new(dir.path());
        cache.put("cached-miss.example", None, 100).unwrap();
        let client = build_client(true).unwrap();
        // 负缓存命中：直接返回 None，不会去请求（example 域名在测试环境不可达也不会等待）
        assert_eq!(resolve_sender_icon(&client, &cache, "cached-miss.example", 200).await, None);
    }
}
