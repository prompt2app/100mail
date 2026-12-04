//! SMTP 发信（lettre，tokio1 + rustls）。465 为隐式 TLS，587 为 STARTTLS，`None` 仅用于测试。

use lettre::address::Envelope;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::model::{Security, ServerConfig};
use crate::oauth::Credential;
use crate::{Error, Result};

type Transport = AsyncSmtpTransport<Tokio1Executor>;

fn transport(cfg: &ServerConfig, username: &str, cred: &Credential) -> Result<Transport> {
    let tls = match cfg.security {
        Security::Tls => Tls::Wrapper(
            TlsParameters::new(cfg.host.clone()).map_err(|e| Error::msg(format!("TLS 参数错误：{e}")))?,
        ),
        Security::Starttls => Tls::Required(
            TlsParameters::new(cfg.host.clone()).map_err(|e| Error::msg(format!("TLS 参数错误：{e}")))?,
        ),
        Security::None => Tls::None,
    };
    let (secret, mechanisms) = match cred {
        Credential::Password(p) => (p.clone(), vec![Mechanism::Plain, Mechanism::Login]),
        // XOAUTH2：凭据的 secret 为访问令牌
        Credential::XOAuth2(t) => (t.clone(), vec![Mechanism::Xoauth2]),
    };
    Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(cfg.host.clone())
        .port(cfg.port)
        .tls(tls)
        .credentials(Credentials::new(username.to_string(), secret))
        .authentication(mechanisms)
        .timeout(Some(std::time::Duration::from_secs(30)))
        .build())
}

fn smtp_err(e: impl std::fmt::Display) -> Error {
    let s = e.to_string();
    let lower = s.to_lowercase();
    if s.contains("535") || lower.contains("auth") {
        Error::msg(format!("SMTP 登录失败：请确认使用的是授权码而不是登录密码（{s}）"))
    } else if lower.contains("timed out") || lower.contains("timeout") {
        // 超时可能发生在服务器已接收之后：提示用户先确认，而不是直接让其重试（会重复发送）
        Error::msg("发送超时，邮件可能已经发出。请先到「已发送」确认，再决定是否重试")
    } else {
        Error::msg(format!("SMTP 错误：{s}"))
    }
}

/// 只测试能否连接并认证（授权码）。
pub async fn test_connection(cfg: &ServerConfig, username: &str, password: &str) -> Result<()> {
    test_connection_auth(cfg, username, &Credential::Password(password.to_string())).await
}

/// 只测试能否连接并认证（密码或 XOAUTH2）。
pub async fn test_connection_auth(cfg: &ServerConfig, username: &str, cred: &Credential) -> Result<()> {
    let t = transport(cfg, username, cred)?;
    match t.test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error::msg("SMTP 服务器拒绝连接")),
        Err(e) => Err(smtp_err(e)),
    }
}

/// 发出一封已构建好的邮件。收件人从邮件头取（含 Bcc）。
pub async fn send(cfg: &ServerConfig, username: &str, cred: &Credential, msg: Message) -> Result<()> {
    let t = transport(cfg, username, cred)?;
    t.send(msg).await.map_err(smtp_err)?;
    Ok(())
}

/// 直接用给定信封发送原始字节（测试或特殊场景）。
pub async fn send_raw(cfg: &ServerConfig, username: &str, cred: &Credential, env: Envelope, raw: &[u8]) -> Result<()> {
    let t = transport(cfg, username, cred)?;
    t.send_raw(&env, raw).await.map_err(smtp_err)?;
    Ok(())
}
