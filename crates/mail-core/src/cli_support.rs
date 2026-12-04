//! 命令行工具（100mail CLI）的内核支持，不依赖 Tauri。
//!
//! - 授权：存在数据库 kv 表的 `cli_access` 键（JSON）。桌面应用「设置 → AI 智能体」读写它，
//!   命令行每次执行都先读它；没开启、账号没共享、权限不够时一律拒绝。
//! - 权限分三档：只读（accounts / list / search / show）、可整理（+ archive / mark-read / mark-unread / sync）、
//!   可发送（+ send / reply，包括 `--draft`）。
//! - 命令行不常驻：不调用 `Engine::start()`，不起后台同步；远程操作和发信都在当前进程里等到完成再退出。
//! - 密钥：命令行用 macOS 钥匙串（见 mail-cli 的 KeychainSecrets，格式与桌面应用一致）。
//!   `MemorySecrets` / `FileSecrets` 只给测试和演示用，不会被默认启用。

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::engine::{read_draft_files, Engine, Event, EventSink, Secrets};
use crate::model::*;
use crate::store::{DraftRow, Store, StoredMessage};
use crate::{mime, now_ms, smtp, Error, Result};

/// kv 表里保存授权的键名。
pub const CLI_ACCESS_KEY: &str = "cli_access";
/// 所有拒绝信息末尾统一引导用户去的位置。
const SETTINGS_HINT: &str = "请在百邮 设置 → AI 智能体 中";

// ---------------------------------------------------------------- 授权

/// 权限档位，从低到高。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CliLevel {
    /// 只读：accounts、list、search、show
    #[default]
    Read,
    /// 可整理：+ archive、mark-read、mark-unread、sync
    Organize,
    /// 可发送：+ send、reply（含 --draft）
    Send,
}

impl CliLevel {
    /// 给用户看的中文名（错误文案用）。
    pub fn label(self) -> &'static str {
        match self {
            CliLevel::Read => "只读",
            CliLevel::Organize => "可整理",
            CliLevel::Send => "可发送",
        }
    }
}

/// 命令行授权（存 kv 表 `cli_access`）。默认关闭、不共享任何账号、只读。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CliAccess {
    /// 总开关「允许命令行访问」。
    pub enabled: bool,
    /// 共享的账号 id 列表。
    pub accounts: Vec<Id>,
    /// 权限档位。
    pub level: CliLevel,
}

/// 读取授权；没有记录时返回默认（关闭）。
pub fn load_access(store: &Store) -> Result<CliAccess> {
    match store.get_kv(CLI_ACCESS_KEY)? {
        Some(s) => serde_json::from_str(&s).map_err(|e| Error::msg(format!("命令行授权数据损坏，请在设置里重新保存：{e}"))),
        None => Ok(CliAccess::default()),
    }
}

/// 保存授权。已不存在的账号 id 会被去掉，列表排序去重。返回实际保存的内容。
pub fn save_access(store: &Store, access: &CliAccess) -> Result<CliAccess> {
    let known: Vec<Id> = store.list_accounts()?.into_iter().map(|a| a.id).collect();
    let mut clean = access.clone();
    clean.accounts.retain(|id| known.contains(id));
    clean.accounts.sort();
    clean.accounts.dedup();
    let json = serde_json::to_string(&clean).map_err(|e| Error::msg(format!("保存失败：{e}")))?;
    store.set_kv(CLI_ACCESS_KEY, &json)?;
    Ok(clean)
}

/// 检查授权。`required` 是操作需要的档位；`accounts` 是操作涉及的账号（None = 不针对具体账号）。
pub fn check_access(access: &CliAccess, required: CliLevel, accounts: Option<&[Id]>) -> Result<()> {
    if !access.enabled {
        return Err(Error::msg(format!("命令行访问尚未开启。{SETTINGS_HINT}开启「允许命令行访问」。")));
    }
    if let Some(ids) = accounts {
        if ids.iter().any(|id| !access.accounts.contains(id)) {
            return Err(Error::msg(format!("这个账号没有共享给命令行。{SETTINGS_HINT}勾选它。")));
        }
    }
    if access.level < required {
        return Err(Error::msg(format!(
            "权限不足：这个操作需要「{}」权限，当前是「{}」。{SETTINGS_HINT}调高权限。",
            required.label(),
            access.level.label()
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------- 小工具

/// 文件夹名 → 角色（list --folder 的别名）。其它名字按服务器路径处理。
pub fn parse_role(name: &str) -> Option<FolderRole> {
    match name.trim().to_ascii_lowercase().as_str() {
        "inbox" => Some(FolderRole::Inbox),
        "sent" => Some(FolderRole::Sent),
        "drafts" => Some(FolderRole::Drafts),
        "archive" => Some(FolderRole::Archive),
        "trash" => Some(FolderRole::Trash),
        "junk" | "spam" => Some(FolderRole::Junk),
        _ => None,
    }
}

fn cst() -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8")
}

/// 毫秒时间戳 → `2026-06-01T10:00:00+08:00`（产品面向中国大陆，固定 UTC+8）。
pub fn iso_time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&cst()).to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
        .unwrap_or_default()
}

/// 毫秒时间戳 → `2026-06-01 10:00`（人类可读，UTC+8）。
pub fn human_time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&cst()).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// 解析一个收件人地址（只接受 `a@b.c` 形式）。
pub fn parse_address(s: &str) -> Result<Address> {
    let t = s.trim();
    let ok = match t.split_once('@') {
        Some((local, domain)) => !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !t.contains(char::is_whitespace),
        None => false,
    };
    if !ok {
        return Err(Error::msg(format!("收件人地址不对：{t}")));
    }
    Ok(Address { name: None, email: t.to_string() })
}

/// 解析逗号、分号或空白分隔的地址列表。
pub fn parse_address_list(items: &[String]) -> Result<Vec<Address>> {
    let mut out = Vec::new();
    for raw in items {
        for part in raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
            if !part.trim().is_empty() {
                out.push(parse_address(part)?);
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- 事件收集

/// 命令行用的事件接收器：不推送给任何界面，只记下来，用于把「保存到已发送失败」之类的提示带回输出。
#[derive(Default)]
pub struct CaptureSink {
    events: Mutex<Vec<Event>>,
}

impl EventSink for CaptureSink {
    fn emit(&self, event: Event) {
        self.events.lock().unwrap().push(event);
    }
}

// ---------------------------------------------------------------- 会话

/// 一次命令行执行的上下文：打开数据目录、读取授权、提供经过权限检查的操作。
pub struct CliSession {
    engine: Arc<Engine>,
    sink: Arc<CaptureSink>,
    access: CliAccess,
}

/// `list` / `search` 的参数。
#[derive(Debug, Clone)]
pub struct ListSpec {
    /// 账号（邮箱或 id）；None = 所有共享账号。
    pub account: Option<String>,
    /// 文件夹：inbox / sent / drafts / archive / trash / junk，或服务器上的路径。
    pub folder: String,
    pub unread_only: bool,
    pub limit: i64,
}

#[derive(Debug, Clone)]
pub struct Listing {
    pub total: i64,
    pub items: Vec<MessageSummary>,
    /// 给 AI 和用户看的提示（例如账号还没有同步过，结果为空不代表收件箱是空的）。
    pub notices: Vec<String>,
}

/// 写信的内容（send 用）。
#[derive(Debug, Clone, Default)]
pub struct Compose {
    /// 发件账号（邮箱或 id）。
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    /// 纯文本正文。
    pub body: String,
    pub attachments: Vec<PathBuf>,
}

/// send / reply 的结果。
#[derive(Debug, Clone)]
pub struct SendOutcome {
    pub account_id: Id,
    /// true = 已经通过 SMTP 发出；false = 只存成草稿。
    pub sent: bool,
    pub draft_id: Option<Id>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
}

impl CliSession {
    /// 打开数据目录（不启动后台任务）并读取授权。
    pub fn open(data_dir: &Path, secrets: Arc<dyn Secrets>) -> Result<CliSession> {
        let sink = Arc::new(CaptureSink::default());
        let engine = Engine::open(data_dir, secrets, sink.clone())?;
        let access = load_access(engine.store())?;
        Ok(CliSession { engine, sink, access })
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    pub fn access(&self) -> &CliAccess {
        &self.access
    }

    /// 取出执行过程中收到的提示（例如「邮件已发出，但保存到已发送失败」）。
    pub fn take_warnings(&self) -> Vec<String> {
        let events = std::mem::take(&mut *self.sink.events.lock().unwrap());
        events
            .into_iter()
            .filter_map(|e| match e {
                Event::OpFailed(o) => Some(o.message),
                _ => None,
            })
            .collect()
    }

    fn require(&self, level: CliLevel, accounts: Option<&[Id]>) -> Result<()> {
        check_access(&self.access, level, accounts)?;
        // 第 37 节：停用的账号即使共享也不能通过命令行访问
        if let Some(ids) = accounts {
            for id in ids {
                if let Some(a) = self.engine.store().get_account(id)? {
                    if !a.enabled {
                        return Err(Error::msg(format!("账号 {} 已在百邮里停用，请在 设置 → 账号 中启用后再用", a.email)));
                    }
                }
            }
        }
        Ok(())
    }

    /// `--account` 的值（邮箱或 id）→ 账号，并检查授权。
    pub fn resolve_account(&self, selector: &str, level: CliLevel) -> Result<Account> {
        let sel = selector.trim();
        let lower = sel.to_lowercase();
        let acc = self
            .engine
            .list_accounts()?
            .into_iter()
            .find(|a| a.id == sel || a.email.to_lowercase() == lower)
            .ok_or_else(|| Error::msg(format!("找不到账号：{sel}")))?;
        self.require(level, Some(&[acc.id.clone()]))?;
        Ok(acc)
    }

    /// 检查整体授权（开关和档位），不针对具体账号。
    pub fn ensure(&self, level: CliLevel) -> Result<()> {
        self.require(level, None)
    }

    /// 检查「按邮件 id 操作」的授权（reply 等）。命令行在读取标准输入之前调用它，拒绝时不等待输入。
    pub fn authorize_message(&self, id: &str, level: CliLevel) -> Result<()> {
        self.message(id, level).map(|_| ())
    }

    /// 所有共享账号（没有共享时报错，提示去设置里勾选）。
    pub fn scope(&self, level: CliLevel) -> Result<Vec<Account>> {
        self.require(level, None)?;
        let shared = self.shared_accounts()?;
        if shared.is_empty() {
            return Err(Error::msg(format!("还没有共享任何账号。{SETTINGS_HINT}勾选要共享的账号。")));
        }
        Ok(shared)
    }

    /// 共享给命令行的账号（不报「没有共享」，列表可能为空）。停用的账号不算在内。
    pub fn shared_accounts(&self) -> Result<Vec<Account>> {
        Ok(self
            .engine
            .list_accounts()?
            .into_iter()
            .filter(|a| a.enabled && self.access.accounts.contains(&a.id))
            .collect())
    }

    /// 按 id 取邮件并检查它所属账号的授权。
    fn message(&self, id: &str, level: CliLevel) -> Result<StoredMessage> {
        let m = self.engine.store().get_message(id)?.ok_or_else(|| Error::msg("邮件不存在或已删除"))?;
        self.require(level, Some(&[m.summary.account_id.clone()]))?;
        Ok(m)
    }

    fn account_of(&self, account_id: &str) -> Result<Account> {
        self.engine.store().get_account(account_id)?.ok_or_else(|| Error::msg("账号不存在"))
    }

    // ---------------- 只读 ----------------

    /// 列出文件夹里的邮件（不分会话，按日期倒序）。
    pub fn list(&self, spec: &ListSpec) -> Result<Listing> {
        let accounts = match &spec.account {
            Some(s) => vec![self.resolve_account(s, CliLevel::Read)?],
            None => self.scope(CliLevel::Read)?,
        };
        let role = parse_role(&spec.folder);
        let mut found_any = role.is_some();
        let mut total = 0;
        let mut items = Vec::new();
        let notices = unsynced_notices(&accounts);
        for acc in &accounts {
            let mailbox = match role {
                Some(r) => MailboxRef::Role { role: r, account_id: Some(acc.id.clone()) },
                None => match self.engine.store().folder_by_path(&acc.id, &spec.folder)? {
                    Some(f) => {
                        found_any = true;
                        MailboxRef::Folder { folder_id: f.id }
                    }
                    None => continue,
                },
            };
            let r = self.engine.list_messages(&ListQuery {
                mailbox,
                search: None,
                unread_only: spec.unread_only,
                offset: 0,
                limit: spec.limit,
                threaded: false,
            })?;
            total += r.total;
            items.extend(r.items);
        }
        if !found_any {
            return Err(Error::msg(format!("找不到文件夹：{}。可以用 inbox、sent、drafts、archive、trash、junk，或服务器上的文件夹路径", spec.folder)));
        }
        items.sort_by(|a, b| b.date.cmp(&a.date));
        items.truncate(spec.limit.max(0) as usize);
        Ok(Listing { total, items, notices })
    }

    /// 搜索：与界面同一套语法（from: to: subject: has:attachments in: is:unread since: before: 「短语」等）。
    /// 解析在 mail-core 的 store 查询里完成，这里只把字符串交给它。
    pub fn search(&self, query: &str, account: Option<&str>, limit: i64) -> Result<Listing> {
        if query.trim().is_empty() {
            return Err(Error::msg("请输入搜索内容，例如：100mail search \"from:boss@example.com is:unread\""));
        }
        let accounts = match account {
            Some(s) => vec![self.resolve_account(s, CliLevel::Read)?],
            None => self.scope(CliLevel::Read)?,
        };
        let mut total = 0;
        let mut items = Vec::new();
        let notices = unsynced_notices(&accounts);
        for acc in &accounts {
            let r = self.engine.list_messages(&ListQuery {
                mailbox: MailboxRef::Everything { account_id: Some(acc.id.clone()) },
                search: Some(query.to_string()),
                unread_only: false,
                offset: 0,
                limit,
                threaded: false,
            })?;
            total += r.total;
            items.extend(r.items);
        }
        items.sort_by(|a, b| b.date.cmp(&a.date));
        items.truncate(limit.max(0) as usize);
        Ok(Listing { total, items, notices })
    }

    /// 读一封邮件的正文。本地没有正文时从服务器拉取。不改已读状态（读取不算操作）。
    pub async fn show(&self, id: &str) -> Result<MessageDetail> {
        self.message(id, CliLevel::Read)?;
        let m = self.engine.ensure_body(id).await?;
        let mut d = self.engine.to_detail(m, false);
        // 单封邮件本身就是一个「会话」的成员：与 list / search（不分会话时）保持一致，至少为 1
        d.summary.thread_count = d.summary.thread_count.max(1);
        Ok(d)
    }

    // ---------------- 可整理 ----------------

    /// 归档（移到「归档」文件夹，服务器上没有则创建）。返回实际移动的数量。
    pub async fn archive(&self, ids: &[String]) -> Result<i64> {
        let mut accounts = BTreeSet::new();
        for id in ids {
            accounts.insert(self.message(id, CliLevel::Organize)?.summary.account_id);
        }
        let res = self.engine.archive(ids.to_vec()).await?;
        // 远程移动在后台队列里执行：等它们做完再退出，否则服务器上什么都没发生
        for acc in accounts {
            self.engine.wait_remote_idle(&acc).await;
        }
        Ok(res.moved)
    }

    /// 标已读 / 标未读。返回处理的邮件数。
    pub async fn mark(&self, ids: &[String], seen: bool) -> Result<usize> {
        let mut accounts = BTreeSet::new();
        for id in ids {
            accounts.insert(self.message(id, CliLevel::Organize)?.summary.account_id);
        }
        self.engine.set_seen(ids.to_vec(), seen)?;
        for acc in accounts {
            self.engine.wait_remote_idle(&acc).await;
        }
        Ok(ids.len())
    }

    /// 手动同步一次（None = 所有共享账号）。每个账号的结果单独返回，一个失败不影响其它。
    pub async fn sync(&self, account: Option<&str>) -> Result<Vec<(Account, Result<()>)>> {
        let accounts = match account {
            Some(s) => vec![self.resolve_account(s, CliLevel::Organize)?],
            None => self.scope(CliLevel::Organize)?,
        };
        let mut out = Vec::new();
        for acc in accounts {
            let r = self.engine.sync_account(&acc.id).await;
            out.push((acc, r));
        }
        Ok(out)
    }

    // ---------------- 可发送 ----------------

    /// 写信：`draft_only` 为 true 时只存到草稿箱（本地 + 服务器草稿箱），否则直接通过 SMTP 发出。
    pub async fn send(&self, c: &Compose, draft_only: bool) -> Result<SendOutcome> {
        let acc = self.resolve_account(&c.from, CliLevel::Send)?;
        let draft = Draft {
            account_id: acc.id.clone(),
            to: parse_address_list(&c.to)?,
            cc: parse_address_list(&c.cc)?,
            bcc: parse_address_list(&c.bcc)?,
            subject: c.subject.clone(),
            text: Some(c.body.clone()),
            attachments: attachment_refs(&c.attachments)?,
            ..Default::default()
        };
        self.finish(acc, draft, draft_only).await
    }

    /// 回复一封邮件：收件人是对方（Reply-To 优先），`all` 时把其它收件人放进抄送。引用原文。
    pub async fn reply(&self, id: &str, all: bool, body: &str, draft_only: bool) -> Result<SendOutcome> {
        let m = self.message(id, CliLevel::Send)?;
        let acc = self.account_of(&m.summary.account_id)?;
        let full = self.engine.ensure_body(id).await?;
        let d = self.engine.to_detail(full, false);

        let to = if d.reply_to.is_empty() { vec![d.summary.from.clone()] } else { d.reply_to.clone() };
        let mut cc: Vec<Address> = Vec::new();
        if all {
            let me = acc.email.to_lowercase();
            for a in d.summary.to.iter().chain(d.summary.cc.iter()) {
                let l = a.email.to_lowercase();
                let dup = l == me || to.iter().chain(cc.iter()).any(|x| x.email.to_lowercase() == l);
                if !dup {
                    cc.push(a.clone());
                }
            }
        }
        let subj = d.summary.subject.trim();
        let subject = if subj.to_lowercase().starts_with("re:") { subj.to_string() } else { format!("Re: {subj}") };
        let mut references = d.references.clone();
        if let Some(mid) = &d.message_id_header {
            if !references.contains(mid) {
                references.push(mid.clone());
            }
        }
        let who = d.summary.from.name.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| d.summary.from.email.clone());
        let quoted: String = d.text.clone().unwrap_or_default().lines().map(|l| format!("> {l}\n")).collect();
        let text = format!("{}\n\n{} {} 写道：\n{}", body.trim_end(), human_time(d.summary.date), who, quoted);

        let draft = Draft {
            account_id: acc.id.clone(),
            to,
            cc,
            subject,
            text: Some(text),
            in_reply_to: d.message_id_header.clone(),
            references,
            reply_to_message_id: Some(id.to_string()),
            ..Default::default()
        };
        self.finish(acc, draft, draft_only).await
    }

    async fn finish(&self, acc: Account, draft: Draft, draft_only: bool) -> Result<SendOutcome> {
        let to: Vec<String> = draft.to.iter().map(|a| a.email.clone()).collect();
        let cc: Vec<String> = draft.cc.iter().map(|a| a.email.clone()).collect();
        let subject = draft.subject.clone();
        let engine = self.engine.clone();
        if draft_only {
            let id = save_draft_now(&engine, draft).await?;
            return Ok(SendOutcome { account_id: acc.id, sent: false, draft_id: Some(id), to, cc, subject });
        }
        if draft.to.is_empty() && draft.cc.is_empty() && draft.bcc.is_empty() {
            return Err(Error::msg("请至少填写一个收件人（--to）"));
        }
        send_now(&engine, &draft).await?;
        Ok(SendOutcome { account_id: acc.id, sent: true, draft_id: None, to, cc, subject })
    }
}

/// 共享账号里还没同步过的账号 → 提示。空结果在这种情况下不代表收件箱是空的。
fn unsynced_notices(accounts: &[Account]) -> Vec<String> {
    accounts
        .iter()
        .filter(|a| a.last_sync_at.is_none())
        .map(|a| format!("账号 {} 还没有同步过，结果可能不完整。请先运行 100mail sync", a.email))
        .collect()
}

fn attachment_refs(paths: &[PathBuf]) -> Result<Vec<DraftAttachment>> {
    let mut out = Vec::new();
    for p in paths {
        let meta = std::fs::metadata(p).map_err(|e| Error::msg(format!("找不到附件 {}：{e}", p.display())))?;
        if !meta.is_file() {
            return Err(Error::msg(format!("附件不是文件：{}", p.display())));
        }
        let abs = std::fs::canonicalize(p)?;
        let filename = abs.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "附件".into());
        out.push(DraftAttachment { path: abs.to_string_lossy().into_owned(), filename, size: meta.len() as i64 });
    }
    Ok(out)
}

/// 命令行版的「保存草稿」：同步等待服务器草稿箱写完（不走后台任务，进程退出前一定完成）。
async fn save_draft_now(engine: &Arc<Engine>, mut draft: Draft) -> Result<Id> {
    let id = draft.id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    draft.id = Some(id.clone());
    engine.store().put_draft(&id, &DraftRow { draft: draft.clone(), server_folder: None, server_uid: None }, now_ms())?;
    engine
        .save_draft_remote(&draft, &id)
        .await
        .map_err(|e| Error::msg(format!("草稿已存到本地，但没能保存到服务器草稿箱：{e}")))?;
    Ok(id)
}

/// 命令行版的发送：同步发送，SMTP 成功后同步等待「已发送副本、回复标记、草稿清理」完成。
async fn send_now(engine: &Arc<Engine>, draft: &Draft) -> Result<()> {
    let acc = engine.store().get_account(&draft.account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
    let cred = engine.credential(&acc).await?;
    let files = read_draft_files(draft)?;
    let from = Address { name: Some(acc.display_name.clone()), email: acc.email.clone() };
    let mid = format!("{}@100mail.local", uuid::Uuid::new_v4());
    let msg = mime::build_message(&from, draft, &files, Some(&mid))?;
    let raw = msg.formatted();
    smtp::send(&acc.smtp, &acc.username, &cred, msg).await?;
    engine.clone().after_sent(acc, cred, draft.clone(), raw).await;
    Ok(())
}

// ---------------------------------------------------------------- 密钥存储（测试 / 演示用）

/// 钥匙串保险库里的键格式（与桌面应用 KeyringSecrets 一致）：`pw:<账号id>`、`rt:<账号id>`。
pub fn password_key(account_id: &str) -> String {
    format!("pw:{account_id}")
}

pub fn refresh_token_key(account_id: &str) -> String {
    format!("rt:{account_id}")
}

/// 内存里的密钥表，格式就是保险库的 JSON（键 `pw:<id>` / `rt:<id>`）。
#[derive(Default)]
pub struct MemorySecrets {
    map: Mutex<HashMap<String, String>>,
}

impl MemorySecrets {
    pub fn from_json(json: &str) -> Result<MemorySecrets> {
        let map: HashMap<String, String> = serde_json::from_str(json).map_err(|e| Error::msg(format!("密钥数据损坏：{e}")))?;
        Ok(MemorySecrets { map: Mutex::new(map) })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&*self.map.lock().unwrap()).unwrap_or_else(|_| "{}".into())
    }

    pub fn put(&self, key: String, value: String) {
        self.map.lock().unwrap().insert(key, value);
    }
}

impl Secrets for MemorySecrets {
    fn get(&self, account_id: &str) -> Result<Option<String>> {
        Ok(self.map.lock().unwrap().get(&password_key(account_id)).cloned())
    }
    fn set(&self, account_id: &str, password: &str) -> Result<()> {
        self.put(password_key(account_id), password.to_string());
        Ok(())
    }
    fn delete(&self, account_id: &str) -> Result<()> {
        self.map.lock().unwrap().remove(&password_key(account_id));
        Ok(())
    }
    fn get_refresh_token(&self, account_id: &str) -> Result<Option<String>> {
        Ok(self.map.lock().unwrap().get(&refresh_token_key(account_id)).cloned())
    }
    fn set_refresh_token(&self, account_id: &str, token: &str) -> Result<()> {
        self.put(refresh_token_key(account_id), token.to_string());
        Ok(())
    }
    fn delete_refresh_token(&self, account_id: &str) -> Result<()> {
        self.map.lock().unwrap().remove(&refresh_token_key(account_id));
        Ok(())
    }
}

/// 明文 JSON 文件保存的密钥表。只在设置了环境变量 MAIL100_SECRETS_FILE 时使用（测试与演示），
/// 正式使用一律走钥匙串。
pub struct FileSecrets {
    path: PathBuf,
    mem: MemorySecrets,
}

impl FileSecrets {
    pub fn open(path: &Path) -> Result<FileSecrets> {
        let mem = match std::fs::read_to_string(path) {
            Ok(s) => MemorySecrets::from_json(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => MemorySecrets::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(FileSecrets { path: path.to_path_buf(), mem })
    }

    /// 测试与演示：直接写入一个账号的密码（不落盘，保存时才写）。
    pub fn put_password(&self, account_id: &str, password: &str) {
        self.mem.put(password_key(account_id), password.to_string());
    }

    pub fn save(&self) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.path, self.mem.to_json())?;
        Ok(())
    }

    fn persist(&self) -> Result<()> {
        self.save()
    }
}

impl Secrets for FileSecrets {
    fn get(&self, account_id: &str) -> Result<Option<String>> {
        self.mem.get(account_id)
    }
    fn set(&self, account_id: &str, password: &str) -> Result<()> {
        self.mem.set(account_id, password)?;
        self.persist()
    }
    fn delete(&self, account_id: &str) -> Result<()> {
        self.mem.delete(account_id)?;
        self.persist()
    }
    fn get_refresh_token(&self, account_id: &str) -> Result<Option<String>> {
        self.mem.get_refresh_token(account_id)
    }
    fn set_refresh_token(&self, account_id: &str, token: &str) -> Result<()> {
        self.mem.set_refresh_token(account_id, token)?;
        self.persist()
    }
    fn delete_refresh_token(&self, account_id: &str) -> Result<()> {
        self.mem.delete_refresh_token(account_id)?;
        self.persist()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access(enabled: bool, shared: &[&str], level: CliLevel) -> CliAccess {
        CliAccess { enabled, accounts: shared.iter().map(|s| s.to_string()).collect(), level }
    }

    #[test]
    fn disabled_refuses_everything_with_settings_hint() {
        let a = access(false, &["acc-1"], CliLevel::Send);
        let e = check_access(&a, CliLevel::Read, None).unwrap_err().to_string();
        assert!(e.contains("尚未开启") && e.contains("请在百邮 设置 → AI 智能体 中"), "{e}");
    }

    #[test]
    fn levels_are_cumulative() {
        let read = access(true, &["acc-1"], CliLevel::Read);
        let organize = access(true, &["acc-1"], CliLevel::Organize);
        let send = access(true, &["acc-1"], CliLevel::Send);
        let acc = ["acc-1".to_string()];
        assert!(check_access(&read, CliLevel::Read, Some(&acc)).is_ok());
        assert!(check_access(&read, CliLevel::Organize, Some(&acc)).is_err());
        assert!(check_access(&read, CliLevel::Send, Some(&acc)).is_err());
        assert!(check_access(&organize, CliLevel::Organize, Some(&acc)).is_ok());
        assert!(check_access(&organize, CliLevel::Send, Some(&acc)).is_err());
        assert!(check_access(&send, CliLevel::Read, Some(&acc)).is_ok());
        assert!(check_access(&send, CliLevel::Organize, Some(&acc)).is_ok());
        assert!(check_access(&send, CliLevel::Send, Some(&acc)).is_ok());
    }

    #[test]
    fn unshared_account_is_refused_even_with_high_level() {
        let a = access(true, &["acc-1"], CliLevel::Send);
        let e = check_access(&a, CliLevel::Read, Some(&["acc-2".to_string()])).unwrap_err().to_string();
        assert!(e.contains("没有共享给命令行"), "{e}");
    }

    #[test]
    fn insufficient_level_message_names_both_levels() {
        let a = access(true, &["acc-1"], CliLevel::Read);
        let e = check_access(&a, CliLevel::Send, None).unwrap_err().to_string();
        assert!(e.contains("可发送") && e.contains("只读") && e.contains("设置 → AI 智能体"), "{e}");
    }

    #[test]
    fn address_parsing() {
        assert_eq!(parse_address(" a@x.com ").unwrap().email, "a@x.com");
        assert!(parse_address("a@x").is_err());
        assert!(parse_address("@x.com").is_err());
        assert!(parse_address("a b@x.com").is_err());
        let list = parse_address_list(&["a@x.com, b@y.org;c@z.cn".to_string()]).unwrap();
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn role_names_and_times() {
        assert_eq!(parse_role("INBOX"), Some(FolderRole::Inbox));
        assert_eq!(parse_role("spam"), Some(FolderRole::Junk));
        assert_eq!(parse_role("Sent Messages"), None);
        assert_eq!(iso_time(0), "1970-01-01T08:00:00+08:00");
        assert_eq!(human_time(0), "1970-01-01 08:00");
    }

    #[test]
    fn access_defaults_are_closed_read_only() {
        let d = CliAccess::default();
        assert!(!d.enabled && d.accounts.is_empty() && d.level == CliLevel::Read);
        let s: CliAccess = serde_json::from_str(r#"{"enabled":true,"accounts":["a"],"level":"organize"}"#).unwrap();
        assert_eq!(s.level, CliLevel::Organize);
    }
}
