//! Google OAuth2（第二轮）：PKCE、本机回环端口接收授权码、换 token、刷新、userinfo、配置读取。
//! 不直接开浏览器（由外壳传入 open_browser 回调）；不存钥匙串（由 Engine 通过 Secrets 完成）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use crate::model::ServerConfig;
use crate::{Error, Result};

pub const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const GOOGLE_USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
pub const GOOGLE_SCOPE: &str = "https://mail.google.com/ openid email profile";

/// 授权等待上限（5 分钟）。
pub const CALLBACK_TIMEOUT: Duration = Duration::from_secs(300);

/// 未配置 Client ID 时的文案（DESIGN.md 错误文案表）。
pub const ERR_NOT_CONFIGURED: &str = "需要配置 Google Client ID";
/// refresh 返回 invalid_grant 时写入账号 lastError 的文案。
pub const ERR_INVALID_GRANT: &str = "Google 授权已失效，请在账号设置中重新授权";

/// 登录凭据：密码/授权码，或 OAuth2 访问令牌（XOAUTH2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    Password(String),
    XOAuth2(String),
}

/// XOAUTH2 SASL 初始响应（IMAP 与 SMTP 通用）。
pub fn xoauth2_sasl(user: &str, token: &str) -> String {
    format!("user={user}\x01auth=Bearer {token}\x01\x01")
}

/// Google 应用配置。端点字段默认指向 Google；测试时可指向本地假服务器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthClient {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub auth_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    /// 覆盖 Gmail 预设的 IMAP/SMTP 服务器（仅测试用，默认 None）。
    pub imap_override: Option<ServerConfig>,
    pub smtp_override: Option<ServerConfig>,
}

impl OAuthClient {
    pub fn google(client_id: String, client_secret: Option<String>) -> OAuthClient {
        OAuthClient {
            client_id,
            client_secret,
            auth_url: GOOGLE_AUTH_URL.into(),
            token_url: GOOGLE_TOKEN_URL.into(),
            userinfo_url: GOOGLE_USERINFO_URL.into(),
            imap_override: None,
            smtp_override: None,
        }
    }
}

/// 编译期配置：环境变量 P2A_GOOGLE_CLIENT_ID / P2A_GOOGLE_CLIENT_SECRET。
pub fn compile_time_client() -> Option<OAuthClient> {
    let id = option_env!("P2A_GOOGLE_CLIENT_ID")?.trim();
    if id.is_empty() {
        return None;
    }
    let secret = option_env!("P2A_GOOGLE_CLIENT_SECRET").map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    Some(OAuthClient::google(id.to_string(), secret))
}

/// 读取 Google 配置：先数据目录 `oauth.json`（`{"google":{"clientId":"...","clientSecret":"..."}}`），
/// 再编译期环境变量。两者都没有返回 None（oauth_configured 为 false）。
pub fn load_client(data_dir: &Path) -> Option<OAuthClient> {
    if let Ok(text) = std::fs::read_to_string(data_dir.join("oauth.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(g) = v.get("google") {
                let id = g.get("clientId").and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty());
                if let Some(id) = id {
                    let secret = g.get("clientSecret").and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
                    return Some(OAuthClient::google(id.to_string(), secret));
                }
            }
        }
    }
    compile_time_client()
}

/// PKCE（S256）：verifier 为 43 字符的 base64url，challenge = base64url(sha256(verifier))。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

pub fn new_pkce() -> Pkce {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    let verifier = URL_SAFE_NO_PAD.encode(&bytes);
    let challenge = pkce_challenge(&verifier);
    Pkce { verifier, challenge }
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 拼出授权地址。`redirect_uri` 为本机回环地址。
pub fn auth_url(client: &OAuthClient, redirect_uri: &str, state: &str, pkce: &Pkce) -> Result<String> {
    let mut url = url::Url::parse(&client.auth_url).map_err(|e| Error::msg(format!("授权地址无效：{e}")))?;
    url.query_pairs_mut()
        .append_pair("client_id", &client.client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", GOOGLE_SCOPE)
        .append_pair("state", state)
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");
    Ok(url.into())
}

/// 授权码的回调结果解析：从请求行里取 path 与 query。
fn parse_request_target(request_line: &str) -> Option<&str> {
    let mut parts = request_line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    parts.next()
}

fn http_response(status: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

const PAGE_OK: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>百邮</title></head><body style=\"font-family:-apple-system,sans-serif;padding:48px\"><h2>授权成功，可以关闭此页面返回百邮</h2></body></html>";
const PAGE_FAIL: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>百邮</title></head><body style=\"font-family:-apple-system,sans-serif;padding:48px\"><h2>授权未完成，请回到百邮重试</h2></body></html>";

/// 读取请求头（直到空行，最多 16KB，5 秒超时）。
async fn read_head(sock: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let read = async {
        loop {
            match sock.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16 * 1024 {
                        break;
                    }
                }
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(5), read).await;
    String::from_utf8_lossy(&buf).into_owned()
}

/// 在回环端口上等待浏览器回调，返回授权码。state 不一致或无关请求直接忽略（回 400）。
/// Google 返回 error 时给出对应中文错误。
async fn accept_callback(listener: &TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut sock, _) = listener.accept().await?;
        let head = read_head(&mut sock).await;
        let line = head.lines().next().unwrap_or("");
        let Some(target) = parse_request_target(line) else {
            let _ = sock.write_all(&http_response("405 Method Not Allowed", "")).await;
            continue;
        };
        let Ok(url) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
            let _ = sock.write_all(&http_response("400 Bad Request", "")).await;
            continue;
        };
        if url.path() != "/callback" {
            let _ = sock.write_all(&http_response("404 Not Found", "")).await;
            continue;
        }
        let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
        if params.get("state").map(String::as_str) != Some(state) {
            let _ = sock.write_all(&http_response("400 Bad Request", "")).await;
            continue;
        }
        if let Some(err) = params.get("error") {
            let _ = sock.write_all(&http_response("200 OK", PAGE_FAIL)).await;
            return Err(Error::msg(if err == "access_denied" {
                "你没有同意授权，请重试".to_string()
            } else {
                format!("Google 返回错误：{err}")
            }));
        }
        match params.get("code").filter(|c| !c.is_empty()) {
            Some(code) => {
                let _ = sock.write_all(&http_response("200 OK", PAGE_OK)).await;
                return Ok(code.clone());
            }
            None => {
                let _ = sock.write_all(&http_response("400 Bad Request", "")).await;
            }
        }
    }
}

/// 等待回调：5 分钟超时，或 `cancel` 被触发（用户点取消）。
pub async fn wait_for_callback(listener: TcpListener, state: &str, cancel: Arc<Notify>) -> Result<String> {
    tokio::select! {
        r = tokio::time::timeout(CALLBACK_TIMEOUT, accept_callback(&listener, state)) => match r {
            Ok(res) => res,
            Err(_) => Err(Error::msg("授权超时（5 分钟内未完成），请重试")),
        },
        _ = cancel.notified() => Err(Error::msg("已取消 Google 授权")),
    }
}

/// 换取 token 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSet {
    pub access_token: String,
    pub expires_in: i64,
    pub refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct RawToken {
    access_token: Option<String>,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct RawUserinfo {
    email: Option<String>,
    name: Option<String>,
}

/// 用于 Google 请求的 HTTPS 客户端：rustls + ring（与 IMAP 一致，不引入 aws-lc）。
fn http_client() -> Result<reqwest::Client> {
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = tokio_rustls::rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| Error::msg(format!("网络组件初始化失败：{e}")))
}

async fn post_token(client: &OAuthClient, form: Vec<(&str, String)>) -> Result<TokenSet> {
    let http = http_client()?;
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form.iter().map(|(k, v)| (*k, v.as_str()))).finish();
    let resp = http
        .post(&client.token_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|_| Error::msg("无法连接 Google，请检查网络后重试"))?;
    let raw: RawToken = resp.json().await.map_err(|_| Error::msg("Google 返回了无法识别的响应，请重试"))?;
    if let Some(err) = raw.error {
        if err == "invalid_grant" {
            return Err(Error::msg(ERR_INVALID_GRANT));
        }
        let detail = raw.error_description.unwrap_or(err);
        return Err(Error::msg(format!("Google 授权失败：{detail}")));
    }
    let access_token = raw.access_token.filter(|t| !t.is_empty()).ok_or_else(|| Error::msg("Google 没有返回访问令牌，请重试"))?;
    Ok(TokenSet { access_token, expires_in: raw.expires_in.unwrap_or(3600), refresh_token: raw.refresh_token })
}

/// 用授权码换 token（带 PKCE verifier）。
pub async fn exchange_code(client: &OAuthClient, code: &str, verifier: &str, redirect_uri: &str) -> Result<TokenSet> {
    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code.to_string()),
        ("code_verifier", verifier.to_string()),
        ("redirect_uri", redirect_uri.to_string()),
        ("client_id", client.client_id.clone()),
    ];
    if let Some(s) = &client.client_secret {
        form.push(("client_secret", s.clone()));
    }
    post_token(client, form).await
}

/// 用 refresh token 换新的访问令牌。invalid_grant 返回 ERR_INVALID_GRANT。
pub async fn refresh_access_token(client: &OAuthClient, refresh_token: &str) -> Result<TokenSet> {
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh_token.to_string()),
        ("client_id", client.client_id.clone()),
    ];
    if let Some(s) = &client.client_secret {
        form.push(("client_secret", s.clone()));
    }
    post_token(client, form).await
}

/// 取 Google 账号的邮箱与显示名。
pub async fn fetch_userinfo(client: &OAuthClient, access_token: &str) -> Result<(String, String)> {
    let fail = || Error::msg("无法获取 Google 账号信息，请检查网络后重试");
    let http = http_client()?;
    let resp = http.get(&client.userinfo_url).bearer_auth(access_token).send().await.map_err(|_| fail())?;
    if !resp.status().is_success() {
        return Err(fail());
    }
    let raw: RawUserinfo = resp.json().await.map_err(|_| fail())?;
    let email = raw.email.filter(|e| e.contains('@')).ok_or_else(fail)?;
    let name = raw.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| email.clone());
    Ok((email, name))
}

/// 邮箱授权码：去首尾空白后是 16 位字母或数字，且至少有一个字母（排除 16 位卡号之类），保留大小写。
/// QQ 是 16 位小写字母；网易 163 / 126 是大写字母和数字混合（GitHub issue #1）。
pub fn match_auth_code(text: &str) -> Option<String> {
    let t = text.trim();
    if t.len() == 16 && t.bytes().all(|b| b.is_ascii_alphanumeric()) && t.bytes().any(|b| b.is_ascii_alphabetic()) {
        Some(t.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_example() {
        // RFC 7636 附录 B
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn pkce_verifier_is_long_and_unreserved() {
        let p = new_pkce();
        assert_eq!(p.verifier.len(), 43);
        assert!(p.verifier.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        assert_eq!(p.challenge, pkce_challenge(&p.verifier));
        assert_ne!(new_pkce().verifier, p.verifier);
    }

    #[test]
    fn auth_url_carries_required_parameters() {
        let c = OAuthClient::google("cid.apps".into(), None);
        let p = Pkce { verifier: "v".into(), challenge: "chal".into() };
        let u = url::Url::parse(&auth_url(&c, "http://127.0.0.1:5555/callback", "st", &p).unwrap()).unwrap();
        let q: HashMap<String, String> = u.query_pairs().into_owned().collect();
        assert_eq!(u.host_str(), Some("accounts.google.com"));
        assert_eq!(q["client_id"], "cid.apps");
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:5555/callback");
        assert_eq!(q["code_challenge"], "chal");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["prompt"], "consent");
        assert_eq!(q["scope"], GOOGLE_SCOPE);
        assert_eq!(q["state"], "st");
    }

    #[test]
    fn qq_auth_code_must_be_sixteen_lowercase_letters() {
        assert_eq!(match_auth_code("  abcdefghijklmnop \n").as_deref(), Some("abcdefghijklmnop"));
        assert_eq!(match_auth_code("abcdefghijklmno"), None);
        assert_eq!(match_auth_code("abcdefghijklmnopq"), None);
        assert_eq!(match_auth_code("ABCDEFGHIJKLMNOP").as_deref(), Some("ABCDEFGHIJKLMNOP"));
        assert_eq!(match_auth_code("QWER1234ASDF5678").as_deref(), Some("QWER1234ASDF5678"));
        assert_eq!(match_auth_code("1234567812345678"), None);
        assert_eq!(match_auth_code("abcd-efgh-ijkl-mn"), None);
        assert_eq!(match_auth_code("hello world"), None);
    }

    #[test]
    fn xoauth2_sasl_format() {
        assert_eq!(xoauth2_sasl("a@b.com", "tok"), "user=a@b.com\x01auth=Bearer tok\x01\x01");
    }

    #[test]
    fn load_client_prefers_oauth_json() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("oauth.json"), r#"{"google":{"clientId":"from-file","clientSecret":"s"}}"#).unwrap();
        let c = load_client(dir.path()).unwrap();
        assert_eq!(c.client_id, "from-file");
        assert_eq!(c.client_secret.as_deref(), Some("s"));
        // 文件存在但缺 clientId：回退到编译期配置（测试环境通常没有）
        std::fs::write(dir.path().join("oauth.json"), r#"{"google":{"clientId":"  "}}"#).unwrap();
        assert_eq!(load_client(dir.path()).is_some(), compile_time_client().is_some());
    }
}
