//! Tauri 命令：把 mail-core 包成 DESIGN.md 里的命令表（名字与参数一一对应，参数自动 camelCase）。
//! 授权码只存 macOS 钥匙串：所有账号合存一条（service = com.prompt2app.100mail，account = __vault__），见 KeyringSecrets。

use std::path::PathBuf;
use std::sync::Arc;

use mail_core::engine::{Engine, Event, EventSink, Secrets};
use mail_core::model::*;
use mail_core::providers;
use mail_core::vault_merge::{merge_vault, parse_vault, Vault};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;

/// 钥匙串服务名。
pub const KEYRING_SERVICE: &str = "com.prompt2app.100mail";
/// Gmail refresh token 的钥匙串服务名（与授权码分开，account = 账号 id）。
pub const OAUTH_KEYRING_SERVICE: &str = "com.prompt2app.100mail.oauth";

pub struct AppState {
    pub engine: Arc<Engine>,
}

type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// macOS 钥匙串实现的授权码存储。
///
/// 所有账号的授权码和 Google refresh token 合存在**一条**钥匙串记录里（service = com.prompt2app.100mail，
/// account = __vault__，内容是 JSON），启动后第一次用到时读一次、缓存在内存。
/// 之前每个账号一条记录：macOS 按记录逐条弹「允许访问钥匙串」，3 个账号就弹 3 次，
/// 而且几个账号同时读时弹窗会互相挡住，没点到的那个账号会一直卡在「同步中」。
/// 旧版的逐账号记录在第一次读不到时自动迁移进来。
pub struct KeyringSecrets;

const VAULT_USER: &str = "__vault__";
static VAULT: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

fn kc_err(e: impl std::fmt::Display) -> mail_core::Error {
    mail_core::Error::msg(format!("钥匙串不可用：{e}"))
}

fn legacy_get(service: &str, account_id: &str) -> Option<String> {
    keyring::Entry::new(service, account_id).ok()?.get_password().ok()
}

fn legacy_delete(service: &str, account_id: &str) {
    if let Ok(e) = keyring::Entry::new(service, account_id) {
        let _ = e.delete_credential();
    }
}

/// 从钥匙串读一次保险库。内容损坏时报错（不当作空表，否则下一次写入会覆盖全部密码和 token）。
fn read_vault_strict() -> mail_core::Result<Vault> {
    match mail_core::vault_store::read(KEYRING_SERVICE, VAULT_USER) {
        Ok(Some(json)) => parse_vault(&json),
        Ok(None) => Ok(Default::default()),
        Err(e) => Err(mail_core::Error::msg(format!("读取钥匙串失败：{e}"))),
    }
}

/// 在锁内操作保险库：首次调用时从钥匙串读入（整个进程只读一次，只弹一次授权框）。
/// 写入时先重新读钥匙串，只把本次改动的键合并进去再整体写回：命令行（mail-cli）可能在桌面端运行期间刷新过 token，
/// 直接用内存缓存整体覆盖会把它改回旧值。
fn with_vault<R>(f: impl FnOnce(&mut Vault) -> (R, bool)) -> mail_core::Result<R> {
    let mut guard = VAULT.lock().unwrap_or_else(|p| p.into_inner());
    if guard.is_none() {
        let map = read_vault_strict()?;
        tracing::info!("钥匙串保险库已读取（{} 项）", map.len());
        *guard = Some(map);
    }
    let before = guard.clone().unwrap_or_default();
    let mut working = before.clone();
    let (r, dirty) = f(&mut working);
    if dirty {
        // 写前重读：别处（命令行）写入的键保留，本次改动的键覆盖（合并规则见 mail_core::vault_merge）
        let fresh = merge_vault(read_vault_strict()?, &before, &working);
        let json = serde_json::to_string(&fresh).map_err(kc_err)?;
        mail_core::vault_store::write(KEYRING_SERVICE, VAULT_USER, &json)
            .map_err(|e| mail_core::Error::msg(format!("保存到钥匙串失败：{e}")))?;
        *guard = Some(fresh);
    }
    Ok(r)
}

fn vault_get(prefix: &str, legacy_service: &str, account_id: &str) -> mail_core::Result<Option<String>> {
    let key = format!("{prefix}:{account_id}");
    with_vault(|m| {
        if let Some(v) = m.get(&key) {
            return (Some(v.clone()), false);
        }
        // 旧版逐账号记录：迁移进保险库（这一次可能还会再弹一个授权框，之后不再需要）
        match legacy_get(legacy_service, account_id) {
            Some(v) => {
                tracing::info!("迁移旧钥匙串记录 {legacy_service}/{account_id}");
                m.insert(key, v.clone());
                (Some(v), true)
            }
            None => (None, false),
        }
    })
}

fn vault_set(prefix: &str, account_id: &str, value: &str) -> mail_core::Result<()> {
    let key = format!("{prefix}:{account_id}");
    with_vault(|m| {
        let dirty = m.get(&key).map(|v| v != value).unwrap_or(true);
        m.insert(key, value.to_string());
        ((), dirty)
    })
}

fn vault_delete(prefix: &str, legacy_service: &str, account_id: &str) -> mail_core::Result<()> {
    let key = format!("{prefix}:{account_id}");
    with_vault(|m| ((), m.remove(&key).is_some()))?;
    legacy_delete(legacy_service, account_id);
    Ok(())
}

impl Secrets for KeyringSecrets {
    fn get(&self, account_id: &str) -> mail_core::Result<Option<String>> {
        vault_get("pw", KEYRING_SERVICE, account_id)
    }

    fn set(&self, account_id: &str, password: &str) -> mail_core::Result<()> {
        vault_set("pw", account_id, password)
    }

    fn delete(&self, account_id: &str) -> mail_core::Result<()> {
        vault_delete("pw", KEYRING_SERVICE, account_id)
    }

    fn get_refresh_token(&self, account_id: &str) -> mail_core::Result<Option<String>> {
        vault_get("rt", OAUTH_KEYRING_SERVICE, account_id)
    }

    fn set_refresh_token(&self, account_id: &str, token: &str) -> mail_core::Result<()> {
        vault_set("rt", account_id, token)
    }

    fn delete_refresh_token(&self, account_id: &str) -> mail_core::Result<()> {
        vault_delete("rt", OAUTH_KEYRING_SERVICE, account_id)
    }
}

/// 引擎事件 → DESIGN.md 中的 `mail://...` 事件；新邮件发系统通知。
pub struct TauriSink {
    pub app: AppHandle,
}

impl EventSink for TauriSink {
    fn emit(&self, event: Event) {
        let r = match event {
            Event::Accounts(list) => self.app.emit("mail://accounts", list),
            Event::Changed(ev) => self.app.emit("mail://changed", ev),
            Event::Outbox(item) => self.app.emit("mail://outbox", item),
            Event::NewMail(ev) => {
                // 每封一条系统通知（超过 3 封合并），拼装与通道选择见 notify.rs；应用内 toast 照旧由前端发
                crate::notify::notify_new_mail(&self.app, &ev);
                self.app.emit("mail://new-mail", ev)
            }
            Event::OpFailed(ev) => self.app.emit("mail://op-failed", ev),
            Event::Blocked(ev) => self.app.emit("mail://blocked", ev),
            Event::Oauth(ev) => self.app.emit("mail://oauth", ev),
        };
        if let Err(e) = r {
            eprintln!("事件发送失败：{e}");
        }
    }
}

fn engine(state: &State<'_, AppState>) -> Arc<Engine> {
    state.engine.clone()
}

// ---------- 账号与服务商 ----------

#[tauri::command]
pub async fn list_providers() -> CmdResult<Vec<ProviderPreset>> {
    Ok(providers::list_providers())
}

#[tauri::command]
pub async fn detect_provider(email: String) -> CmdResult<Option<ProviderPreset>> {
    Ok(providers::detect_provider(&email))
}

#[tauri::command]
pub async fn test_account(
    state: State<'_, AppState>,
    email: String,
    username: String,
    password: String,
    imap: ServerConfig,
    smtp: ServerConfig,
) -> CmdResult<()> {
    let new = NewAccount { email, display_name: String::new(), username, imap, smtp };
    engine(&state).test_account(&new, &password).await.map_err(err)
}

#[tauri::command]
pub async fn add_account(
    state: State<'_, AppState>,
    email: String,
    display_name: String,
    username: String,
    password: String,
    imap: ServerConfig,
    smtp: ServerConfig,
) -> CmdResult<Account> {
    let new = NewAccount { email, display_name, username, imap, smtp };
    engine(&state).add_account(new, password).await.map_err(err)
}

#[tauri::command]
pub async fn update_account(state: State<'_, AppState>, account: Account, password: Option<String>) -> CmdResult<Account> {
    engine(&state).update_account(account, password).await.map_err(err)
}

#[tauri::command]
pub async fn remove_account(state: State<'_, AppState>, account_id: String) -> CmdResult<()> {
    engine(&state).remove_account(&account_id).map_err(err)
}

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> CmdResult<Vec<Account>> {
    engine(&state).list_accounts().map_err(err)
}

#[tauri::command]
pub async fn list_folders(state: State<'_, AppState>, account_id: Option<String>) -> CmdResult<Vec<Folder>> {
    engine(&state).list_folders(account_id.as_deref()).map_err(err)
}

/// 新建文件夹（侧栏账号右键 / 「+」）
#[tauri::command]
pub async fn create_folder(state: State<'_, AppState>, account_id: String, name: String) -> CmdResult<Folder> {
    engine(&state).create_folder(&account_id, &name).await.map_err(err)
}

/// 删除用户自建的文件夹（侧栏文件夹右键）
#[tauri::command]
pub async fn delete_folder(state: State<'_, AppState>, folder_id: String) -> CmdResult<()> {
    engine(&state).delete_folder(&folder_id).await.map_err(err)
}

#[tauri::command]
pub async fn sync_now(state: State<'_, AppState>, account_id: Option<String>) -> CmdResult<()> {
    engine(&state).sync_now(account_id.as_deref());
    Ok(())
}

// ---------- 邮件查询 ----------

#[tauri::command]
pub async fn list_messages(state: State<'_, AppState>, query: ListQuery) -> CmdResult<ListResult> {
    engine(&state).list_messages(&query).map_err(err)
}

#[tauri::command]
pub async fn get_thread(state: State<'_, AppState>, thread_id: String) -> CmdResult<Vec<MessageDetail>> {
    engine(&state).get_thread(&thread_id).await.map_err(err)
}

#[tauri::command]
pub async fn get_message(state: State<'_, AppState>, message_id: String) -> CmdResult<MessageDetail> {
    engine(&state).get_message(&message_id).await.map_err(err)
}

#[tauri::command]
pub async fn load_remote_images(state: State<'_, AppState>, message_id: String) -> CmdResult<String> {
    engine(&state).load_remote_images(&message_id).await.map_err(err)
}

/// 第 15 节：原始邮件（RFC822）的 base64 文本。
#[tauri::command]
pub async fn get_raw_message(state: State<'_, AppState>, message_id: String) -> CmdResult<String> {
    use base64::Engine as _;
    let raw = engine(&state).get_raw_message(&message_id).await.map_err(err)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(raw))
}

/// 第 15 节：导出到 dest_path（前端用 dialog 插件选好保存位置）。format = "eml" | "html"。
#[tauri::command]
pub async fn export_message(state: State<'_, AppState>, message_id: String, format: String, dest_path: String) -> CmdResult<()> {
    let bytes = engine(&state).export_message(&message_id, &format).await.map_err(err)?;
    std::fs::write(&dest_path, bytes).map_err(|e| format!("保存失败：{e}"))
}

// ---------- 标记与整理 ----------

#[tauri::command]
pub async fn set_seen(state: State<'_, AppState>, message_ids: Vec<String>, seen: bool) -> CmdResult<()> {
    engine(&state).set_seen(message_ids, seen).map_err(err)
}

/// 当前视图里的未读邮件全部标为已读，返回标记数量。
#[tauri::command]
pub async fn mark_all_read(state: State<'_, AppState>, mailbox: MailboxRef, search: Option<String>) -> CmdResult<usize> {
    engine(&state).mark_all_read(mailbox, search).map_err(err)
}

#[tauri::command]
pub async fn set_flagged(state: State<'_, AppState>, message_ids: Vec<String>, flagged: bool) -> CmdResult<()> {
    engine(&state).set_flagged(message_ids, flagged).map_err(err)
}

#[tauri::command]
pub async fn set_pinned(state: State<'_, AppState>, message_ids: Vec<String>, pinned: bool) -> CmdResult<()> {
    engine(&state).set_pinned(message_ids, pinned).map_err(err)
}

#[tauri::command]
pub async fn archive(state: State<'_, AppState>, message_ids: Vec<String>) -> CmdResult<MoveResult> {
    engine(&state).archive(message_ids).await.map_err(err)
}

#[tauri::command]
pub fn count_by_date(
    state: State<'_, AppState>,
    mailbox: MailboxRef,
    before: Option<i64>,
    after: Option<i64>,
    skip_pinned: bool,
) -> CmdResult<DateCount> {
    engine(&state).count_by_date(&mailbox, &DateRange { before, after, skip_pinned }).map_err(err)
}

#[tauri::command]
pub async fn archive_by_date(
    state: State<'_, AppState>,
    mailbox: MailboxRef,
    before: Option<i64>,
    after: Option<i64>,
    skip_pinned: bool,
) -> CmdResult<MoveResult> {
    engine(&state).archive_by_date(&mailbox, &DateRange { before, after, skip_pinned }).await.map_err(err)
}

#[tauri::command]
pub async fn undo_move(state: State<'_, AppState>, undo_token: String) -> CmdResult<()> {
    engine(&state).undo_move(&undo_token).await.map_err(err)
}

// ---------- 黑名单（第二轮） ----------

#[tauri::command]
pub async fn list_blocklist(state: State<'_, AppState>) -> CmdResult<Vec<BlockRule>> {
    engine(&state).list_blocklist().map_err(err)
}

#[tauri::command]
pub async fn add_block_rule(state: State<'_, AppState>, pattern: String, account_id: Option<String>) -> CmdResult<BlockRule> {
    engine(&state).add_block_rule(&pattern, account_id.as_deref()).map_err(err)
}

#[tauri::command]
pub async fn import_block_rules(state: State<'_, AppState>, lines: Vec<String>, account_id: Option<String>) -> CmdResult<BlockImportResult> {
    engine(&state).import_block_rules(&lines, account_id.as_deref()).map_err(err)
}

#[tauri::command]
pub async fn remove_block_rule(state: State<'_, AppState>, rule_id: String) -> CmdResult<()> {
    engine(&state).remove_block_rule(&rule_id).map_err(err)
}

#[tauri::command]
pub async fn preview_block(state: State<'_, AppState>, message_ids: Vec<String>, scope: BlockScope) -> CmdResult<BlockPreview> {
    engine(&state).preview_block(&message_ids, scope).map_err(err)
}

#[tauri::command]
pub async fn block_senders(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    scope: BlockScope,
    apply_existing: bool,
    account_id: Option<String>,
) -> CmdResult<BlockSendersResult> {
    engine(&state).block_senders(message_ids, scope, apply_existing, account_id).map_err(err)
}

/// 第 37 节：启用 / 停用账号。
#[tauri::command]
pub async fn set_account_enabled(state: State<'_, AppState>, account_id: String, enabled: bool) -> CmdResult<Account> {
    engine(&state).set_account_enabled(&account_id, enabled).map_err(err)
}

/// 第 38 节：收件规则。
#[tauri::command]
pub async fn list_rules(state: State<'_, AppState>) -> CmdResult<Vec<MailRule>> {
    engine(&state).list_rules().map_err(err)
}

#[tauri::command]
pub async fn add_rule(
    state: State<'_, AppState>,
    conditions: RuleConditions,
    action: RuleAction,
    account_id: Option<String>,
    apply_existing: bool,
) -> CmdResult<RuleSaveResult> {
    engine(&state).add_rule(conditions, action, account_id, apply_existing).await.map_err(err)
}

#[tauri::command]
pub async fn update_rule(state: State<'_, AppState>, rule: MailRule, apply_existing: bool) -> CmdResult<RuleSaveResult> {
    engine(&state).update_rule(rule, apply_existing).await.map_err(err)
}

#[tauri::command]
pub async fn reorder_rules(state: State<'_, AppState>, rule_ids: Vec<String>) -> CmdResult<()> {
    engine(&state).reorder_rules(&rule_ids).map_err(err)
}

#[tauri::command]
pub async fn remove_rule(state: State<'_, AppState>, rule_id: String) -> CmdResult<()> {
    engine(&state).remove_rule(&rule_id).map_err(err)
}

#[tauri::command]
pub async fn preview_rule(state: State<'_, AppState>, conditions: RuleConditions, account_id: Option<String>) -> CmdResult<i64> {
    engine(&state).preview_rule(&conditions, account_id.as_deref()).map_err(err)
}

#[tauri::command]
pub async fn list_block_log(state: State<'_, AppState>, limit: i64) -> CmdResult<Vec<BlockLogEntry>> {
    engine(&state).list_block_log(limit).map_err(err)
}

#[tauri::command]
pub async fn restore_blocked(state: State<'_, AppState>, log_id: String, remove_rule: Option<bool>) -> CmdResult<()> {
    engine(&state).restore_blocked(&log_id, remove_rule.unwrap_or(true)).await.map_err(err)
}

// ---------- 一键授权（第二轮） ----------

#[tauri::command]
pub async fn oauth_configured(state: State<'_, AppState>, provider: String) -> CmdResult<bool> {
    Ok(engine(&state).oauth_configured(&provider))
}

/// 发件人图标（round2 §15）：按发件人域名取 apple-touch-icon / favicon，返回 data URL 或 null。
/// 规则见 mail-core/src/sender_icon.rs（只请求发件人域名、不带 Cookie、3 秒超时、256KB 上限、7 天缓存）。
#[tauri::command]
pub async fn get_sender_icon(app: AppHandle, domain: String) -> CmdResult<Option<String>> {
    let cache_dir = mail_core::sender_icon::cache_dir(&data_dir(&app)?);
    let cache = mail_core::sender_icon::IconCache::new(cache_dir);
    let client = mail_core::sender_icon::build_client(true).map_err(err)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(mail_core::sender_icon::resolve_sender_icon(&client, &cache, &domain, now).await)
}

#[tauri::command]
pub async fn oauth_start(app: AppHandle, state: State<'_, AppState>, provider: String) -> CmdResult<Account> {
    let eng = engine(&state);
    let opener_app = app.clone();
    eng.oauth_start(&provider, move |url: &str| {
        opener_app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| mail_core::Error::msg(format!("无法打开浏览器：{e}")))
    })
    .await
    .map_err(err)
}

#[tauri::command]
pub async fn oauth_cancel(state: State<'_, AppState>) -> CmdResult<()> {
    engine(&state).oauth_cancel();
    Ok(())
}

/// 读取剪贴板里的邮箱授权码（16 位字母或数字）；不匹配或读取失败返回 null。
#[tauri::command]
pub async fn read_clipboard_auth_code(app: AppHandle) -> CmdResult<Option<String>> {
    let text = app.clipboard().read_text().ok();
    Ok(text.as_deref().and_then(mail_core::oauth::match_auth_code))
}

#[tauri::command]
pub async fn trash(state: State<'_, AppState>, message_ids: Vec<String>) -> CmdResult<()> {
    engine(&state).trash(message_ids).map_err(err)
}

#[tauri::command]
pub async fn move_messages(state: State<'_, AppState>, message_ids: Vec<String>, folder_id: String) -> CmdResult<()> {
    engine(&state).move_messages(message_ids, &folder_id).map_err(err)
}

#[tauri::command]
pub async fn mark_spam(state: State<'_, AppState>, message_ids: Vec<String>) -> CmdResult<()> {
    engine(&state).mark_spam(message_ids).map_err(err)
}

#[tauri::command]
pub async fn snooze(state: State<'_, AppState>, message_ids: Vec<String>, until: i64) -> CmdResult<()> {
    engine(&state).snooze(message_ids, until).map_err(err)
}

#[tauri::command]
pub async fn unsnooze(state: State<'_, AppState>, message_ids: Vec<String>) -> CmdResult<()> {
    engine(&state).unsnooze(message_ids).map_err(err)
}

// ---------- 附件 ----------

#[tauri::command]
pub async fn save_attachment(state: State<'_, AppState>, message_id: String, attachment_id: String, dest_path: String) -> CmdResult<()> {
    let eng = engine(&state);
    // 大邮件打开时只下了正文：附件没下完就先等它下完
    eng.ensure_attachments(&message_id).await.map_err(err)?;
    eng.save_attachment(&message_id, &attachment_id, &PathBuf::from(dest_path)).map_err(err)
}

/// 可执行或会直接运行脚本/安装器的文件类型：不直接打开，只允许「另存为」。
const EXECUTABLE_EXTENSIONS: &[&str] = &[
    "command", "tool", "sh", "bash", "zsh", "app", "pkg", "mpkg", "dmg", "scpt", "scptd", "applescript", "terminal",
    "workflow", "action", "webloc", "inetloc", "url", "jar", "exe", "bat", "cmd", "ps1", "js", "vbs", "py", "rb", "pl",
    "com", "scr", "msi", "lnk", "hta",
];

fn is_executable_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    EXECUTABLE_EXTENSIONS.contains(&ext.as_str())
}

/// 给复制出来的文件加上 com.apple.quarantine，使系统对它做 Gatekeeper 确认（与浏览器下载的文件一致）。
#[cfg(target_os = "macos")]
fn mark_quarantine(path: &std::path::Path) {
    let ts = chrono::Utc::now().timestamp();
    let value = format!("0081;{:x};100mail;", ts);
    let _ = std::process::Command::new("/usr/bin/xattr")
        .arg("-w")
        .arg("com.apple.quarantine")
        .arg(value)
        .arg(path)
        .status();
}

#[cfg(not(target_os = "macos"))]
fn mark_quarantine(_path: &std::path::Path) {}

/// 清理超过一天的附件临时目录（打开过的附件副本不长期留在 $TMPDIR 里）。
fn cleanup_old_attachment_dirs(root: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for entry in rd.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map(|d| d > std::time::Duration::from_secs(24 * 3600))
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[tauri::command]
pub async fn open_attachment(app: AppHandle, state: State<'_, AppState>, message_id: String, attachment_id: String) -> CmdResult<()> {
    let eng = engine(&state);
    eng.ensure_attachments(&message_id).await.map_err(err)?;
    let src = eng.attachment_path(&message_id, &attachment_id).map_err(err)?;
    let info = eng.attachment_info(&message_id, &attachment_id).map_err(err)?;
    // 附件名来自邮件，不可信：只取安全的文件名（去掉路径、控制字符），绝不用原始名拼路径
    let index: usize = attachment_id.parse().unwrap_or(0);
    let safe_name = mail_core::mime::safe_attachment_name(&info.filename, index);
    if is_executable_name(&safe_name) {
        return Err(format!("出于安全考虑，不直接打开「{safe_name}」这类可执行文件。请使用「另存为」保存后再确认来源"));
    }
    let root = std::env::temp_dir().join("100mail-attachments");
    std::fs::create_dir_all(&root).map_err(err)?;
    cleanup_old_attachment_dirs(&root);
    let dir = root.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).map_err(err)?;
    let dest = dir.join(&safe_name);
    // 双保险：目标必须直接位于本次新建的随机目录中，且之前不存在（不覆盖任何已有文件）
    if dest.parent() != Some(dir.as_path()) || dest.exists() {
        return Err("附件路径无效".into());
    }
    std::fs::copy(&src, &dest).map_err(err)?;
    mark_quarantine(&dest);
    app.opener().open_path(dest.to_string_lossy(), None::<&str>).map_err(err)
}

/// 粘贴的文件（访达/资源管理器里复制的文件）：读系统剪贴板里的文件路径，作为附件。
/// 只返回确实存在的普通文件；剪贴板里不是文件（截图、文字）时返回空。
#[tauri::command]
pub fn clipboard_file_paths() -> CmdResult<Vec<String>> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
        let pb = NSPasteboard::generalPasteboard();
        let mut out = Vec::new();
        if let Some(items) = pb.pasteboardItems() {
            for item in items.iter() {
                let Some(s) = item.stringForType(unsafe { NSPasteboardTypeFileURL }) else { continue };
                let Ok(u) = url::Url::parse(&s.to_string()) else { continue };
                let Ok(path) = u.to_file_path() else { continue };
                if path.is_file() {
                    out.push(path.to_string_lossy().into_owned());
                }
            }
        }
        Ok(out)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(Vec::new())
    }
}

/// 拿不到真实路径时（Windows 等）：把粘贴进来的文件内容存到数据目录的 pasted/ 下，返回路径作为附件。
/// 放数据目录而不是临时目录：草稿里记的是路径，重启后还要能发。
#[tauri::command]
pub fn save_pasted_file(app: AppHandle, request: tauri::ipc::Request<'_>) -> CmdResult<String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("粘贴的文件内容无效".into());
    };
    // 文件名放在请求头里，前端用 encodeURIComponent 编码过
    let raw_name = request.headers().get("x-filename").and_then(|v| v.to_str().ok()).unwrap_or("file");
    let filename = url::form_urlencoded::parse(format!("n={raw_name}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| "file".into());
    let name = mail_core::mime::safe_attachment_name(&filename, 0);
    let dir = data_dir(&app)?.join("pasted").join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).map_err(err)?;
    let dest = dir.join(&name);
    if dest.parent() != Some(dir.as_path()) {
        return Err("文件名无效".into());
    }
    std::fs::write(&dest, data).map_err(err)?;
    Ok(dest.to_string_lossy().into_owned())
}

// ---------- 草稿与发送 ----------

#[tauri::command]
pub async fn save_draft(state: State<'_, AppState>, draft: Draft) -> CmdResult<String> {
    engine(&state).save_draft(draft).map_err(err)
}

/// 本地草稿（UUID → Draft）。打开草稿箱里的服务器草稿副本时，用它拿回还没同步到服务器的收件人等信息。
#[tauri::command]
pub fn get_draft(state: State<'_, AppState>, draft_id: String) -> CmdResult<Option<Draft>> {
    let row = engine(&state).store().get_draft(&draft_id).map_err(err)?;
    Ok(row.map(|r| r.draft))
}

#[tauri::command]
pub async fn delete_draft(state: State<'_, AppState>, draft_id: String) -> CmdResult<()> {
    engine(&state).delete_draft(&draft_id).map_err(err)
}

#[tauri::command]
pub async fn send(state: State<'_, AppState>, draft: Draft, send_at: Option<i64>) -> CmdResult<OutboxItem> {
    engine(&state).send(draft, send_at).map_err(err)
}

#[tauri::command]
pub async fn cancel_send(state: State<'_, AppState>, outbox_id: String) -> CmdResult<Draft> {
    engine(&state).cancel_send(&outbox_id).map_err(err)
}

#[tauri::command]
pub async fn list_outbox(state: State<'_, AppState>) -> CmdResult<Vec<OutboxItem>> {
    engine(&state).list_outbox().map_err(err)
}

#[tauri::command]
pub async fn retry_send(state: State<'_, AppState>, outbox_id: String) -> CmdResult<()> {
    engine(&state).retry_send(&outbox_id).map_err(err)
}

// ---------- 联系人与设置 ----------

/// 查询最新版本（菜单「检查更新」和自动检查都用它）。
#[tauri::command]
pub async fn check_update() -> CmdResult<mail_core::update::UpdateInfo> {
    let platform = if cfg!(target_os = "macos") { "macos" } else if cfg!(windows) { "windows" } else { "other" };
    mail_core::update::check(env!("CARGO_PKG_VERSION"), platform).await.map_err(err)
}

#[tauri::command]
pub async fn list_contacts(state: State<'_, AppState>, query: String) -> CmdResult<Vec<mail_core::model::Contact>> {
    engine(&state).list_contacts(&query).map_err(err)
}

#[tauri::command]
pub async fn delete_contact(state: State<'_, AppState>, email: String) -> CmdResult<()> {
    engine(&state).delete_contact(&email).map_err(err)
}

/// 写信时的通讯录窗口：最近联系人 + 各邮箱服务器上的通讯录（只读本地）
#[tauri::command]
pub fn address_book(state: State<'_, AppState>) -> CmdResult<mail_core::model::AddressBook> {
    engine(&state).address_book().map_err(err)
}

/// 从邮箱服务器同步通讯录；force=false 时 6 小时内同步过的跳过。返回同步了几个账号
#[tauri::command]
pub async fn sync_address_books(state: State<'_, AppState>, force: bool) -> CmdResult<usize> {
    engine(&state).sync_address_books(force).await.map_err(err)
}

#[tauri::command]
pub async fn search_contacts(state: State<'_, AppState>, prefix: String) -> CmdResult<Vec<Address>> {
    engine(&state).search_contacts(&prefix).map_err(err)
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CmdResult<Settings> {
    // 首次启动（没保存过设置）语言按系统语言，见 menu::effective_settings（第 14 节）
    crate::menu::effective_settings(&engine(&state)).map_err(err)
}

#[tauri::command]
pub async fn set_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> CmdResult<Settings> {
    let saved = engine(&state).set_settings(settings).map_err(err)?;
    // 菜单栏文案跟随语言设置（第 14 节），立即重建
    crate::menu::refresh(&app, &saved);
    Ok(saved)
}

/// 设置里打开「新邮件通知」时请求系统通知权限（macOS 打包后会弹一次系统授权窗口）。返回是否允许。
#[tauri::command]
pub async fn request_notification_permission() -> CmdResult<bool> {
    Ok(crate::notify::request_permission().await)
}

/// 前端把错误写进日志文件（~/Library/Logs/100mail/100mail.log），方便排查打包版里看不到的前端问题。
/// 以 "click:" 开头的点击追踪只在用 P2A_CLICK_DEBUG=1 启动时记录，平时不写日志。
#[tauri::command]
pub fn frontend_log(message: String) {
    if message.starts_with("click:") && std::env::var_os("P2A_CLICK_DEBUG").is_none() {
        return;
    }
    tracing::warn!("[前端] {message}");
}

/// 程序坞未读角标（macOS）。在 Rust 侧设置并写日志，便于排查「没有角标」。count 为 0 / None 时清除。
#[tauri::command]
pub fn set_dock_badge(window: tauri::WebviewWindow, count: Option<i64>) -> CmdResult<()> {
    let c = count.filter(|n| *n > 0);
    // 隐藏了程序坞图标时，未读数显示在菜单栏图标旁边
    #[cfg(target_os = "macos")]
    crate::tray::set_unread(window.app_handle(), Some(c.unwrap_or(0)));
    // macOS：直接设置程序坞图标的角标并强制重画。只调 set_badge_count(None) 时，
    // 偶尔出现「日志里已清除、程序坞上还挂着旧数字」的情况，所以清除时先设空串再设 nil，最后 display()
    #[cfg(target_os = "macos")]
    let r = window.app_handle().run_on_main_thread(move || mac_dock_badge(c));
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let r = window.set_badge_count(c);
    // Windows 任务栏不支持数字角标，用叠加图标（任务栏按钮右下角的红色圆点 1–9、9+）
    #[cfg(windows)]
    let r = window.set_overlay_icon(c.and_then(badge_overlay));
    match r {
        Ok(()) => tracing::info!("未读角标已设置：{:?}", c),
        Err(e) => tracing::warn!("未读角标设置失败：{e}"),
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn mac_dock_badge(count: Option<i64>) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let tile = NSApplication::sharedApplication(mtm).dockTile();
    match count {
        Some(n) => tile.setBadgeLabel(Some(&NSString::from_str(&n.to_string()))),
        None => {
            tile.setBadgeLabel(Some(&NSString::from_str("")));
            tile.setBadgeLabel(None);
        }
    }
    tile.display();
}

#[cfg(windows)]
fn badge_overlay(n: i64) -> Option<tauri::image::Image<'static>> {
    let bytes: &'static [u8] = match n {
        1 => include_bytes!("../icons/badge/1.png"),
        2 => include_bytes!("../icons/badge/2.png"),
        3 => include_bytes!("../icons/badge/3.png"),
        4 => include_bytes!("../icons/badge/4.png"),
        5 => include_bytes!("../icons/badge/5.png"),
        6 => include_bytes!("../icons/badge/6.png"),
        7 => include_bytes!("../icons/badge/7.png"),
        8 => include_bytes!("../icons/badge/8.png"),
        9 => include_bytes!("../icons/badge/9.png"),
        _ => include_bytes!("../icons/badge/9plus.png"),
    };
    tauri::image::Image::from_bytes(bytes).ok()
}

/// 应用数据目录（DESIGN：~/Library/Application Support/com.prompt2app.100mail/）。
pub fn data_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    if let Some(dir) = test_data_dir() {
        return Ok(dir);
    }
    app.path().app_data_dir().map_err(err)
}

/// 界面测试 / 演示：设置了 P2A_DATA_DIR 时用这个目录代替正式数据目录，
/// 并且密码存在目录里的 secrets.json（见 lib.rs），绝不读写钥匙串里的真实授权码。
pub fn test_data_dir() -> Option<PathBuf> {
    std::env::var_os("P2A_DATA_DIR").filter(|v| !v.is_empty()).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_attachment_types_are_refused() {
        assert!(is_executable_name("发票.command"));
        assert!(is_executable_name("报告.PKG"));
        assert!(is_executable_name("x.scpt"));
        assert!(is_executable_name("x.terminal"));
        assert!(!is_executable_name("合同.pdf"));
        assert!(!is_executable_name("noext"));
    }
}
