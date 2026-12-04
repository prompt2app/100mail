//! 授权码向导的「连接检查清单」：分步测试并通过 `mail://account-step` 报告进度，
//! 全部通过后保存账号（复用 Engine::add_account）。

use mail_core::imap::ImapConn;
use mail_core::model::{Account, NewAccount, Security, ServerConfig};
use mail_core::smtp;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AccountStepPayload {
    /// imap / smtp / folders
    pub step: &'static str,
    /// running / ok / failed
    pub status: &'static str,
    /// 失败原因分类：auth（授权码不对）/ imapOff（未开启 IMAP）/ network / other
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<&'static str>,
    /// 原始错误（不含授权码）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// 把服务器错误归类，供前端给出人话指引。
pub fn classify(msg: &str) -> &'static str {
    let m = msg.to_ascii_lowercase();
    if m.contains("authenticationfailed")
        || m.contains("authentication failed")
        || m.contains("invalid credentials")
        || m.contains("login failed")
        || m.contains("535")
        || m.contains("授权码")
    {
        "auth"
    } else if m.contains("未开启")
        || m.contains("not enabled")
        || m.contains("imap") && (m.contains("disabled") || m.contains("denied") || m.contains("service"))
    {
        "imapOff"
    } else if m.contains("timed out")
        || m.contains("timeout")
        || m.contains("connect")
        || m.contains("resolve")
        || m.contains("refused")
        || m.contains("unreachable")
        || m.contains("network")
    {
        "network"
    } else {
        "other"
    }
}

fn is_local(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

fn emit(app: &AppHandle, step: &'static str, status: &'static str, hint: Option<&'static str>, message: Option<String>) {
    let _ = app.emit("mail://account-step", AccountStepPayload { step, status, hint, message });
}

/// 失败时发出 failed 事件并返回错误文案。
fn fail(app: &AppHandle, step: &'static str, e: impl std::fmt::Display) -> String {
    let msg = e.to_string();
    emit(app, step, "failed", Some(classify(&msg)), Some(msg.clone()));
    msg
}

#[tauri::command]
pub async fn test_account_steps(
    app: AppHandle,
    state: State<'_, AppState>,
    email: String,
    display_name: String,
    username: String,
    password: String,
    imap: ServerConfig,
    smtp: ServerConfig,
) -> CmdResult<Account> {
    let username = if username.trim().is_empty() { email.clone() } else { username };
    if imap.security == Security::None && !is_local(&imap.host) {
        let msg = "为保护授权码，不允许对非本机服务器使用无加密连接（请选择 SSL/TLS 或 STARTTLS）".to_string();
        emit(&app, "imap", "failed", Some("other"), Some(msg.clone()));
        return Err(msg);
    }

    emit(&app, "imap", "running", None, None);
    let mut conn = ImapConn::connect(&imap, &username, &password).await.map_err(|e| fail(&app, "imap", e))?;
    emit(&app, "imap", "ok", None, None);

    emit(&app, "smtp", "running", None, None);
    if let Err(e) = smtp::test_connection(&smtp, &username, &password).await {
        conn.logout().await;
        return Err(fail(&app, "smtp", e));
    }
    emit(&app, "smtp", "ok", None, None);

    emit(&app, "folders", "running", None, None);
    if let Err(e) = conn.list_folders().await {
        conn.logout().await;
        return Err(fail(&app, "folders", e));
    }
    conn.logout().await;
    emit(&app, "folders", "ok", None, None);

    // 通过检查后保存（Engine::add_account 会再测一次并把密码写入钥匙串）。
    let new = NewAccount { email, display_name, username, imap, smtp };
    let eng = state.engine.clone();
    eng.add_account(new, password).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::classify;

    #[test]
    fn classifies_common_errors_into_hints() {
        assert_eq!(classify("AUTHENTICATIONFAILED Invalid credentials"), "auth");
        assert_eq!(classify("535 Authentication failed"), "auth");
        assert_eq!(classify("IMAP service is disabled, LOGIN denied"), "imapOff");
        assert_eq!(classify("未开启 IMAP 服务"), "imapOff");
        assert_eq!(classify("connection timed out"), "network");
        assert_eq!(classify("failed to resolve host"), "network");
        assert_eq!(classify("something odd"), "other");
    }
}
