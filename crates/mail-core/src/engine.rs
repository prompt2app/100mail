//! 同步引擎：把 store / imap / smtp / mime / sanitize 串起来。
//! 不依赖 Tauri：外壳通过 `EventSink` 接收事件，通过 `Secrets` 读写授权码（macOS 钥匙串）。

use std::time::Instant;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use tokio::sync::Notify;

use crate::imap::{encode_mailbox_name, IdleOutcome, ImapConn, RemoteFlags, RemoteFolder, RemoteHeader, MOVE_BATCH, SEARCH_BATCH};
use crate::mime::{self, OutgoingFile};
use crate::model::*;
use crate::oauth::{self, Credential, OAuthClient};
use crate::store::{DetailExtra, DraftRow, FolderRow, PendingJob, StoredMessage, Store, UndoRow};
use crate::{blocklist, now_ms, providers, rules, sanitize, smtp, Error, Result};

/// 归档文件夹在服务器上的名字：UTF-8「归档」的 modified UTF-7 编码（已用 Python utf-7 codec 核对）。
pub const ARCHIVE_FOLDER_PATH: &str = "&X1JoYw-";
/// 归档文件夹的备用名字：服务器把「归档」这个名字保留给网页端、IMAP 又用不了时（QQ 邮箱），
/// 用它创建，避免归档功能永远失败。
pub const ARCHIVE_FOLDER_FALLBACK: &str = "Archive";
/// QQ 邮箱网页版「我的文件夹 → 已归档」的 modified UTF-7 编码（QQ 自带的归档文件夹用这个名字）。
pub const QQ_ARCHIVED_FOLDER_PATH: &str = "&XfJfUmhj-";
/// 100mail 自己的归档文件夹名（100mail归档）；老版本创建过，找到它就直接用。
pub const ARCHIVE_FOLDER_UNIQUE: &str = "100mail&X1JoYw-";
/// 访问令牌过期前这么久就续期（毫秒）。
const TOKEN_REFRESH_MARGIN_MS: i64 = 60_000;

/// 初次同步只拉最近这么多个 UID 附近的邮件。
const INITIAL_WINDOW: u32 = 300;
/// UIDNEXT 和游标相差超过这么多个 UID 时，认为 UID 稀疏，先 UID SEARCH 再按列表拉（见 sync_folder）。
const SPARSE_UID_SPAN: u32 = 200;
/// 每轮同步花在后台补齐旧邮件上的最长时间：没补完下一轮接着补，不拖慢新邮件。
/// 能补到多早由服务器决定（如腾讯企业邮箱「收取最近 1 年的邮件」），100mail 自己不限封数和天数。
const OLD_MAIL_BUDGET: Duration = Duration::from_secs(30);
/// 设置「最近 3 个月」按这么多天算。
const SYNC_MONTHS3_DAYS: i64 = 92;
/// 每轮刷新标记的最近邮件数。
const FLAG_REFRESH_WINDOW: usize = 500;
/// 定时收取间隔：没有 IDLE 或 IDLE 出错时每 60 秒同步一次。
const POLL_INTERVAL: Duration = Duration::from_secs(60);
/// 收件箱快速检查间隔：QQ/网易等服务器的 IDLE 推送并不可靠（实测新邮件到了也不推），
/// 所以每 10 秒重新 SELECT 一次 INBOX 看 UIDNEXT，有新邮件就立即收取（验证码不用等一分钟）。
const INBOX_CHECK: Duration = Duration::from_secs(10);
/// 同步进行超过这么久时，「立即收取」会放弃这一轮重新开始（电脑睡眠唤醒后旧连接已断，要等很久才超时）。
/// 每次同步收件箱后预取正文的最多封数（最近 3 天、还没下载过正文的；带附件的大邮件只预取正文）。
const PREFETCH_BODIES: i64 = 10;
/// 大于这个大小、带附件的邮件，打开时先只下载正文（和小的内嵌图片），附件在后台下载。
/// 实测腾讯企业邮箱 21MB 的邮件整封下载约 6 秒，只下正文约 0.6 秒。
const PARTIAL_BODY_MIN: u64 = 1024 * 1024;
/// 部分下载时一并下载的内嵌图片（有 Content-ID）上限，更大的当附件处理。
const PARTIAL_INLINE_MAX: u64 = 512 * 1024;
/// 正在后台补下载附件的邮件（防止同一封重复下载）
/// 正在后台补下正文的账号（每个账号同时只跑一个）
static BODY_BACKFILL: std::sync::LazyLock<std::sync::Mutex<HashSet<String>>> = std::sync::LazyLock::new(Default::default);
/// 补下正文失败过的邮件，本次运行内不再重试（避免每轮卡在同一封上）
static BODY_BACKFILL_FAILED: std::sync::LazyLock<std::sync::Mutex<HashSet<String>>> = std::sync::LazyLock::new(Default::default);
/// 每轮最多补下多少封、最长多久（每轮同步后跑一次，约每分钟一轮）
const BACKFILL_PER_ROUND: i64 = 80;
const BACKFILL_BUDGET: Duration = Duration::from_secs(40);

static FULL_BODY_JOBS: std::sync::LazyLock<std::sync::Mutex<HashSet<String>>> = std::sync::LazyLock::new(Default::default);

/// 同步进行超过这么久时，「立即收取」会放弃这一轮重新开始的阈值。
const STUCK_SYNC: Duration = Duration::from_secs(8);

/// 授权码存储（外壳用 keyring 实现；测试用内存实现）。
pub trait Secrets: Send + Sync {
    fn get(&self, account_id: &str) -> Result<Option<String>>;
    fn set(&self, account_id: &str, password: &str) -> Result<()>;
    fn delete(&self, account_id: &str) -> Result<()>;
    /// OAuth2 refresh token（第二轮，钥匙串的独立 service）。
    fn get_refresh_token(&self, account_id: &str) -> Result<Option<String>>;
    fn set_refresh_token(&self, account_id: &str, token: &str) -> Result<()>;
    fn delete_refresh_token(&self, account_id: &str) -> Result<()>;
}

/// 引擎产生的事件；外壳映射为 DESIGN.md 中的 `mail://...` 事件名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Accounts(Vec<Account>),
    Changed(ChangedEvent),
    Outbox(OutboxItem),
    NewMail(NewMailEvent),
    OpFailed(OpFailedEvent),
    /// 第二轮：一次同步中被黑名单拦截的邮件数。
    Blocked(BlockedEvent),
    /// 第二轮：一键授权进度。
    Oauth(OauthEvent),
}

pub trait EventSink: Send + Sync {
    fn emit(&self, event: Event);
}

/// 远程操作的目标文件夹。
#[derive(Debug, Clone)]
enum Target {
    /// 用户选择的固定文件夹路径（同一账号内）。
    Path(String),
    /// 按角色查找（归档/删除/垃圾邮件），按账号分别解析；找不到则在服务器创建 fallback 名字。
    Role { roles: &'static [FolderRole], fallback: &'static str },
}

/// 远程操作类型。
#[derive(Debug, Clone)]
enum RemoteOp {
    Flag { flag: &'static str, add: bool },
    Move { target: Target },
    Expunge,
}

pub struct Engine {
    store: Store,
    secrets: Arc<dyn Secrets>,
    sink: Arc<dyn EventSink>,
    cache_dir: PathBuf,
    wakers: Mutex<HashMap<String, Arc<Notify>>>,
    outbox_wake: Arc<Notify>,
    started: AtomicBool,
    /// 串行化草稿的服务器副本替换，避免同一草稿两次保存并发时留下两份。
    /// 每个账号一条远程操作队列：同一账号的标记/移动按提交顺序执行，避免快速切换时服务器状态与界面相反。
    remote_queues: Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<RemoteJob>>>,
    /// 本地改了但服务器可能还没体现的标记：(邮件 id, 标记) → 状态。同步时以本地值为准。
    local_flags: Mutex<HashMap<(String, &'static str), LocalFlag>>,
    /// Google 应用配置（第二轮）；None = 未配置，oauth_configured 为 false。
    google: Mutex<Option<OAuthClient>>,
    /// 是否有一键授权正在进行（同一时间只允许一个）。
    oauth_active: AtomicBool,
    /// 取消正在等待回调的授权。
    oauth_cancel: Arc<Notify>,
    /// 访问令牌缓存：账号 id → (access_token, 过期时间毫秒)。只放内存。
    access_tokens: Mutex<HashMap<String, (String, i64)>>,
}

/// 远程操作结束后的回调，参数是服务器上真正成功的邮件 id。用于「成功后才写拦截日志」。
type DoneFn = Box<dyn FnOnce(HashSet<String>) + Send>;

/// 一批待执行的远程操作（同一账号）。
struct RemoteJob {
    snaps: Vec<StoredMessage>,
    op: RemoteOp,
    changed: BTreeMap<String, Vec<String>>,
    on_done: Option<DoneFn>,
    /// 对应 `pending_remote` 里的记录；执行结束（成功或回滚）后删除。
    pending_id: Option<String>,
    /// 只用来等待：队列执行到这里时发送信号，之前排队的操作都已完成（撤销归档前使用）。
    barrier: Option<tokio::sync::oneshot::Sender<()>>,
}

/// 持久化到 `pending_remote.op` 的远程操作描述（只有移动和删除需要持久化）。
/// 两个可选 UID 取较小的那个（用于汇总失败的最小 UID）。
fn min_opt(a: Option<u32>, b: Option<u32>) -> Option<u32> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

/// 同一批次里动作相同的邮件合并成一次服务器操作。
fn rule_group_key(a: &RuleAction) -> String {
    match a {
        RuleAction::Folder { path } => format!("folder:{path}"),
        RuleAction::Archive => "archive".into(),
        RuleAction::MarkRead => "read".into(),
        RuleAction::Trash => "trash".into(),
        RuleAction::NewFolder { name } => format!("new:{name}"),
    }
}

fn encode_op(op: &RemoteOp) -> Option<String> {
    let v = match op {
        RemoteOp::Move { target: Target::Path(p) } => serde_json::json!({"kind": "path", "path": p}),
        RemoteOp::Move { target: Target::Role { fallback, .. } } => serde_json::json!({"kind": "role", "fallback": fallback}),
        RemoteOp::Expunge => serde_json::json!({"kind": "expunge"}),
        RemoteOp::Flag { .. } => return None,
    };
    Some(v.to_string())
}

fn decode_op(s: &str) -> Option<RemoteOp> {
    let v: serde_json::Value = serde_json::from_str(s).ok()?;
    match v["kind"].as_str()? {
        "path" => Some(RemoteOp::Move { target: Target::Path(v["path"].as_str()?.to_string()) }),
        "role" => {
            let target = match v["fallback"].as_str()? {
                "Trash" => Target::Role { roles: &[FolderRole::Trash], fallback: "Trash" },
                "Junk" => Target::Role { roles: &[FolderRole::Junk], fallback: "Junk" },
                _ => return None,
            };
            Some(RemoteOp::Move { target })
        }
        "expunge" => Some(RemoteOp::Expunge),
        _ => None,
    }
}

/// 按日期归档的范围校验：至少给一个边界；before 必须晚于 after。
fn check_date_range(r: &DateRange) -> Result<()> {
    match (r.before, r.after) {
        (None, None) => Err(Error::msg("请选择日期范围")),
        (Some(b), Some(a)) if b <= a => Err(Error::msg("日期范围不对：开始日期要早于结束日期")),
        _ => Ok(()),
    }
}

fn folder_id_of(account_id: &str, path: &str) -> String {
    format!("{account_id}:{path}")
}

/// 连接级错误（网络/超时）：不要继续在同一条连接上探测或创建，交给上层的重连逻辑。
fn is_connection_error(e: &Error) -> bool {
    let s = e.to_string();
    s.contains("io:") || s.contains("connection lost") || s.contains("超时") || s.contains("断开")
}

/// 服务器拒绝 CREATE 是不是因为文件夹已存在。
/// QQ 邮箱的响应码是 `ALREADYEXISTS`，正文是 "Folder exist with the same name!"。
fn already_exists_error(e: &Error) -> bool {
    let s = e.to_string().to_ascii_uppercase();
    s.contains("ALREADYEXISTS") || s.contains("ALREADY EXISTS") || s.contains("SAME NAME")
}

/// CREATE 一个文件夹并确认它能被 SELECT：有的服务器 CREATE 成功，但文件夹仍不可选。
async fn create_and_select(conn: &mut ImapConn, path: &str) -> Result<()> {
    conn.create(path).await?;
    conn.select(path).await?;
    Ok(())
}

/// 服务器广告「这个父文件夹下还有子文件夹」，但 LIST 一个子文件夹都没返回：用户文件夹被藏起来了。
/// QQ 邮箱关闭「收取我的文件夹」（或给文件夹区域加了锁）就是这样：子文件夹在网页端存在，
/// 对 IMAP 一律不下发、不可选；CREATE 反而会假装成功，下一条连接就失效。这时不能再试着创建，
/// 只能告诉用户去网页版打开开关。
fn hides_children(parent: &RemoteFolder, remote: &[RemoteFolder]) -> bool {
    if parent.selectable {
        return false;
    }
    let has_children = parent
        .attributes
        .iter()
        .any(|a| a == "haschildren" || a == "extensionhaschildren");
    if !has_children {
        return false;
    }
    let base = parent.path.trim_end_matches('/');
    if base.is_empty() {
        return false;
    }
    let slash = format!("{base}/");
    let dot = format!("{base}.");
    !remote.iter().any(|c| c.path.starts_with(&slash) || c.path.starts_with(&dot))
}

/// 可能存放归档邮件的文件夹名（modified UTF-7）：QQ 自带的「已归档」、常见「归档」「Archive」、
/// 以及 100mail 自己创建过的「100mail归档」。
const ARCHIVE_NAME_PATHS: [&str; 4] = [ARCHIVE_FOLDER_PATH, QQ_ARCHIVED_FOLDER_PATH, ARCHIVE_FOLDER_FALLBACK, ARCHIVE_FOLDER_UNIQUE];

/// 从 LIST 结果里挑一个可用的归档文件夹：优先 QQ 的「已归档」、其次「归档」「Archive」，
/// 再不行用任何带 \Archive/\All 的文件夹（如 Gmail 的 All Mail）。
fn pick_archive_folder(remote: &[RemoteFolder]) -> Option<String> {
    let choices: Vec<&RemoteFolder> = remote
        .iter()
        .filter(|f| f.selectable && (f.role == FolderRole::Archive || f.role == FolderRole::All))
        .collect();
    for name in ["已归档", "归档", "archive", "archives", "archived"] {
        if let Some(f) = choices.iter().find(|f| f.name.trim().eq_ignore_ascii_case(name)) {
            return Some(f.path.clone());
        }
    }
    choices.first().map(|f| f.path.clone())
}

/// 探测已有归档文件夹时按顺序尝试的路径：顶部「归档」「已归档」「Archive」→ LIST 里带 \Archive/\All 的
/// → 不可选父文件夹（QQ 的「其他文件夹」）下的同名子文件夹。
///
/// QQ 邮箱关闭「收取我的文件夹」后，用户文件夹不在 LIST 里，顶部同名 CREATE 会 ALREADYEXISTS，
/// 但用完整路径（父文件夹/子文件夹）仍然可能 SELECT 到。
fn archive_probe_paths(remote: &[RemoteFolder]) -> Vec<String> {
    let mut out: Vec<String> = ARCHIVE_NAME_PATHS.iter().map(|s| s.to_string()).collect();
    fn push(out: &mut Vec<String>, p: String) {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    for f in remote.iter().filter(|f| f.role == FolderRole::Archive || f.role == FolderRole::All) {
        push(&mut out, f.path.clone());
    }
    for parent in remote.iter().filter(|f| !f.selectable) {
        let base = parent.path.trim_end_matches('/');
        if base.is_empty() {
            continue;
        }
        for name in ARCHIVE_NAME_PATHS {
            push(&mut out, format!("{base}/{name}"));
        }
    }
    out
}

fn message_id_of(folder_id: &str, uid: u32) -> String {
    format!("{folder_id}|{uid}")
}

fn cache_key(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn participants_key(from: &Address, to: &[Address]) -> String {
    let mut v: Vec<String> = std::iter::once(from.email.to_lowercase())
        .chain(to.iter().map(|a| a.email.to_lowercase()))
        .collect();
    v.sort();
    v.dedup();
    v.join(",")
}

/// 会话 ID：优先用 References 的第一个（根邮件）→ In-Reply-To → 自己的 Message-ID；
/// 没有 Message-ID 时退化为「规范化主题 + 参与人」。
fn thread_key(h: &mime::ParsedHeaders) -> String {
    if let Some(root) = h.references.first().or(h.in_reply_to.as_ref()).or(h.message_id.as_ref()) {
        return format!("mid:{root}");
    }
    format!("subj:{}|{}", mime::normalize_subject(&h.subject).to_lowercase(), participants_key(h.from.first().unwrap_or(&Address::default()), &h.to))
}

/// 授权码不能明文发到外网：非本机服务器必须加密（TLS 或 STARTTLS）。
fn ensure_secure(cfg: &ServerConfig) -> Result<()> {
    let local = matches!(cfg.host.as_str(), "localhost" | "127.0.0.1" | "::1");
    if cfg.security == Security::None && !local {
        return Err(Error::msg("为保护授权码，不允许对非本机服务器使用无加密连接（请选择 SSL/TLS 或 STARTTLS）"));
    }
    Ok(())
}

/// 服务器自己会把 SMTP 发出的邮件存进「已发送」的邮箱：客户端再 APPEND 就会出现两封一样的。
/// Gmail、QQ（含 foxmail、腾讯企业邮）、网易（163/126/yeah/188）都是这样。
fn server_saves_sent(acc: &Account) -> bool {
    let host = acc.imap.host.to_ascii_lowercase();
    let domain = acc.email.rsplit('@').next().unwrap_or_default().to_ascii_lowercase();
    const HOSTS: &[&str] = &[
        "imap.qq.com",
        "smtp.qq.com",
        "imap.exmail.qq.com",
        "smtp.exmail.qq.com",
        "imap.163.com",
        "smtp.163.com",
        "imap.126.com",
        "smtp.126.com",
        "imap.yeah.net",
        "smtp.yeah.net",
        "imap.188.com",
        "smtp.188.com",
    ];
    host.contains("gmail")
        || HOSTS.contains(&host.as_str())
        || matches!(
            domain.as_str(),
            "gmail.com" | "googlemail.com" | "qq.com" | "vip.qq.com" | "foxmail.com" | "163.com" | "126.com" | "yeah.net" | "188.com"
        )
}

/// 本地「已发送占位」的 UID 起点。SMTP 成功后先把邮件写进本地已发送，让列表立刻能看到，
/// 不用等服务器保存副本再同步回来；真实邮件的 UID 从 1 开始增长，远到不了这一段。
/// 服务器副本同步回来（同一 Message-ID）后，占位在 sync_folder 里被真实记录接替。
pub(crate) const LOCAL_SENT_UID_BASE: u32 = 0x8000_0000;

fn is_local_sent_uid(uid: u32) -> bool {
    uid >= LOCAL_SENT_UID_BASE
}

/// 服务器说这封邮件已经不存在（腾讯企业邮 / QQ：`100001 Mails not exist!`）。只认这句话，
/// 不能把「文件夹不存在」之类的错误也当成邮件没了，否则会把没移动的邮件从本地删掉。
fn is_remote_gone(e: &Error) -> bool {
    e.to_string().to_lowercase().contains("mails not exist")
}

/// 同一封邮件占位的 UID：Message-ID 哈希到占位段。同一文件夹里两封不同邮件几乎不会撞；
/// 真撞了也只是占位互相覆盖（占位只活到服务器副本同步回来）。
fn local_sent_uid(message_id: &str) -> u32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    message_id.hash(&mut h);
    LOCAL_SENT_UID_BASE | (h.finish() as u32 & 0x7fff_ffff)
}

impl Engine {
    /// 数据目录下打开数据库（mail.db）与附件缓存（attachments/）。
    pub fn open(data_dir: &Path, secrets: Arc<dyn Secrets>, sink: Arc<dyn EventSink>) -> Result<Arc<Engine>> {
        std::fs::create_dir_all(data_dir)?;
        let store = Store::open(data_dir.join("mail.db"))?;
        let engine = Self::with_store(store, data_dir.join("attachments"), secrets, sink)?;
        engine.set_google_client(oauth::load_client(data_dir));
        Ok(engine)
    }

    /// 设置 Google 应用配置（None 表示未配置）。测试时也用它指向本地假服务器。
    pub fn set_google_client(&self, client: Option<OAuthClient>) {
        *self.google.lock().unwrap() = client;
    }

    fn google_client(&self) -> Option<OAuthClient> {
        self.google.lock().unwrap().clone()
    }

    /// 某服务商是否已配置一键授权所需的 Client ID。
    pub fn oauth_configured(&self, provider: &str) -> bool {
        provider == "gmail" && self.google_client().is_some()
    }

    pub fn with_store(store: Store, cache_dir: PathBuf, secrets: Arc<dyn Secrets>, sink: Arc<dyn EventSink>) -> Result<Arc<Engine>> {
        std::fs::create_dir_all(&cache_dir)?;
        let engine = Arc::new(Engine {
            store,
            secrets,
            sink,
            cache_dir,
            wakers: Mutex::new(HashMap::new()),
            outbox_wake: Arc::new(Notify::new()),
            started: AtomicBool::new(false),
            remote_queues: Mutex::new(HashMap::new()),
            local_flags: Mutex::new(HashMap::new()),
            google: Mutex::new(None),
            oauth_active: AtomicBool::new(false),
            oauth_cancel: Arc::new(Notify::new()),
            access_tokens: Mutex::new(HashMap::new()),
        });
        // 草稿改为本地保存：只做一次迁移，把旧版本草稿里服务器草稿箱还在的那些留下来，
        // 已删除/已发送的本地残留清掉，避免切到本地列表后已删的草稿重新出现。
        // 所有账号至少同步过一次才迁移，避免本地邮件表为空时误删草稿；没同步就下次启动再试。
        let migrated = engine.store.get_kv("mig_local_drafts_v1").ok().flatten().is_some();
        let accounts = engine.store.list_accounts().unwrap_or_default();
        if !migrated && !accounts.is_empty() && accounts.iter().all(|a| a.last_sync_at.is_some()) {
            engine.cleanup_stale_drafts(None);
            let _ = engine.store.set_kv("mig_local_drafts_v1", "1");
        }
        Ok(engine)
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    fn waker(&self, account_id: &str) -> Arc<Notify> {
        self.wakers.lock().unwrap().entry(account_id.to_string()).or_insert_with(|| Arc::new(Notify::new())).clone()
    }

    fn emit_accounts(&self) {
        if let Ok(list) = self.store.list_accounts() {
            self.sink.emit(Event::Accounts(list));
        }
    }

    fn set_status(&self, account_id: &str, status: AccountStatus, err: Option<String>) {
        if let Ok(Some(mut a)) = self.store.get_account(account_id) {
            a.status = status;
            a.last_error = err;
            if status == AccountStatus::Ok {
                a.last_sync_at = Some(now_ms());
            }
            let _ = self.store.put_account(&a);
        }
        self.emit_accounts();
    }

    /// 停用的账号不会再同步：同步途中停用、或同步途中退出软件留下的「同步中」要清掉，否则刷新图标一直转。
    fn clear_stale_syncing(&self, mut acc: Account) {
        if acc.status == AccountStatus::Syncing {
            acc.status = AccountStatus::Ok;
            let _ = self.store.put_account(&acc);
            self.emit_accounts();
        }
    }

    fn password(&self, account_id: &str) -> Result<String> {
        self.secrets.get(account_id)?.ok_or_else(|| Error::msg("找不到该账号的授权码，请重新添加账号"))
    }

    /// 账号的登录凭据：授权码读钥匙串；OAuth2 账号取访问令牌（过期前自动续期）。
    pub async fn credential(&self, acc: &Account) -> Result<Credential> {
        match acc.auth_type {
            AuthType::Password => Ok(Credential::Password(self.password(&acc.id)?)),
            AuthType::OAuth2 => Ok(Credential::XOAuth2(self.access_token(&acc.id).await?)),
        }
    }

    /// 取有效的访问令牌；缓存未过期则直接用，否则用 refresh token 换新。
    /// refresh 返回 invalid_grant 时返回 ERR_INVALID_GRANT（调用方把它写入 lastError）。
    async fn access_token(&self, account_id: &str) -> Result<String> {
        let now = now_ms();
        let cached = self.access_tokens.lock().unwrap().get(account_id).cloned();
        if let Some((tok, exp)) = cached {
            if exp - TOKEN_REFRESH_MARGIN_MS > now {
                return Ok(tok);
            }
        }
        let client = self.google_client().ok_or_else(|| Error::msg(oauth::ERR_NOT_CONFIGURED))?;
        let refresh = self
            .secrets
            .get_refresh_token(account_id)?
            .ok_or_else(|| Error::msg(oauth::ERR_INVALID_GRANT))?;
        let t = oauth::refresh_access_token(&client, &refresh).await?;
        if let Some(rt) = &t.refresh_token {
            self.secrets.set_refresh_token(account_id, rt)?;
        }
        self.access_tokens
            .lock()
            .unwrap()
            .insert(account_id.to_string(), (t.access_token.clone(), now + t.expires_in * 1000));
        Ok(t.access_token)
    }

    /// 测试与诊断用：取账号的当前凭据（OAuth2 会按需续期）。
    pub async fn account_credential(&self, account_id: &str) -> Result<Credential> {
        let acc = self.store.get_account(account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        self.credential(&acc).await
    }

    fn emit_oauth(&self, stage: OAuthStage, message: Option<String>) {
        self.sink.emit(Event::Oauth(OauthEvent { provider: OAuthProvider::Gmail, stage, message }));
    }

    // ================= 启动 =================

    /// 启动后台任务：每个账号的同步循环、发件箱、稍后提醒。需在 tokio 运行时内调用一次。
    pub fn start(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        // 启动清理：删除孤儿数据；上次发送中途退出的邮件标为失败，发送状态未知，由用户决定是否重试
        let _ = self.store.purge_orphans();
        let _ = self.store.purge_undo_moves(now_ms());
        for item in self.store.recover_sending_outbox().unwrap_or_default() {
            self.sink.emit(Event::Outbox(item));
        }
        self.resume_pending();
        for acc in self.store.list_accounts().unwrap_or_default() {
            self.spawn_account_loop(acc.id);
        }
        let me = self.clone();
        tokio::spawn(async move { me.outbox_loop().await });
        let me = self.clone();
        tokio::spawn(async move { me.snooze_loop().await });
        let me = self.clone();
        tokio::spawn(async move { me.wake_watch_loop().await });
    }

    /// 电脑睡眠唤醒检测：每 5 秒看一次墙上时间，比预期多走了 20 秒以上就是刚睡醒过。
    /// 这时各账号挂着的连接早已断开，立刻全部重新收取，不等旧连接慢慢超时。
    async fn wake_watch_loop(self: Arc<Self>) {
        let step = Duration::from_secs(5);
        let mut last = std::time::SystemTime::now();
        loop {
            tokio::time::sleep(step).await;
            let now = std::time::SystemTime::now();
            let gap = now.duration_since(last).unwrap_or_default();
            last = now;
            if gap > step + Duration::from_secs(20) {
                tracing::info!("检测到电脑刚从睡眠中唤醒（停了约 {} 秒），立即收取全部账号", gap.as_secs());
                self.sync_now(None);
            }
        }
    }

    fn spawn_account_loop(self: &Arc<Self>, account_id: String) {
        let me = self.clone();
        tokio::spawn(async move { me.account_loop(account_id).await });
    }

    async fn account_loop(self: Arc<Self>, account_id: String) {
        let wake = self.waker(&account_id);
        loop {
            let Some(acc) = self.store.get_account(&account_id).ok().flatten() else {
                return;
            };
            if !acc.enabled {
                // 第 37 节：已停用，不连服务器也不 IDLE；启用或手动同步时会被唤醒
                self.clear_stale_syncing(acc);
                wake.notified().await;
                continue;
            }
            // 同步期间用户点了「立即收取」：同步已跑了一阵（多半卡在电脑睡眠后断掉的连接上，要等超时），
            // 就放弃这一轮马上重来；刚开始的同步则跑完后立刻再收一轮。
            let started = std::time::Instant::now();
            let mut again = false;
            {
                let sync = self.sync_account(&account_id);
                tokio::pin!(sync);
                loop {
                    tokio::select! {
                        r = &mut sync => {
                            if let Err(e) = r {
                                tracing::warn!("账号 {account_id} 同步出错：{e}");
                                self.set_status(&account_id, AccountStatus::Error, Some(e.to_string()));
                            }
                            break;
                        }
                        _ = wake.notified() => {
                            if started.elapsed() > STUCK_SYNC {
                                tracing::warn!("账号 {account_id} 本轮同步已进行 {} 秒，按立即收取重新开始", started.elapsed().as_secs());
                                again = true;
                                break;
                            }
                            again = true;
                        }
                    }
                }
            }
            if again {
                continue;
            }
            // 归档、已发送、自定义文件夹等的正文没提前下载，正文里的词搜不到：后台慢慢补下（单独一条连接，不耽误收新邮件）
            self.spawn_body_backfill(&account_id);
            // 等待收件箱推送（IDLE）或定时检查，期间用户点刷新会立即唤醒。
            tokio::select! {
                _ = wake.notified() => {}
                _ = self.wait_for_inbox_change(&account_id) => {}
            }
        }
    }

    /// 等收件箱有变化再回去做一轮完整同步。
    ///
    /// 保持一条连接，每 INBOX_CHECK 秒检查一次收件箱：支持 IDLE 的服务器先 IDLE 等推送（推送一到立刻返回），
    /// 到点后重新 SELECT INBOX，比较 UIDNEXT / EXISTS（QQ、网易的 IDLE 常常不推，但重新 SELECT 能看到新邮件）。
    /// 发现变化立即返回；最长 POLL_INTERVAL 也返回一次，顺带同步其它文件夹和已读/星标。
    /// 这样验证码类邮件最迟约 10 秒就能收到（原来要等满 60 秒的整轮同步）。
    async fn wait_for_inbox_change(&self, account_id: &str) {
        let Some(acc) = self.store.get_account(account_id).ok().flatten() else { return };
        let Ok(cred) = self.credential(&acc).await else {
            tokio::time::sleep(POLL_INTERVAL).await;
            return;
        };
        let started = std::time::Instant::now();
        let res = async {
            let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
            let remote = conn.list_folders().await?;
            let base = conn.select("INBOX").await?;
            loop {
                let left = POLL_INTERVAL.saturating_sub(started.elapsed());
                if left.is_zero() {
                    break;
                }
                let step = left.min(INBOX_CHECK);
                let pushed = match conn.idle_wait(step).await? {
                    IdleOutcome::Unsupported => {
                        tokio::time::sleep(step).await;
                        false
                    }
                    IdleOutcome::Timeout => false,
                    IdleOutcome::NewData(d) => {
                        tracing::debug!("[{}] 收件箱推送：{d}", acc.email);
                        true
                    }
                };
                let now = conn.select("INBOX").await?;
                let moved = now.uidnext != base.uidnext || now.exists != base.exists || now.uidvalidity != base.uidvalidity;
                if pushed || moved {
                    tracing::info!(
                        "[{}] 收件箱有变化（推送 {}，UIDNEXT {} → {}，封数 {} → {}），在这条连接上立即收取",
                        acc.email, pushed, base.uidnext, now.uidnext, base.exists, now.exists
                    );
                    // QQ 等服务器：新邮件先推送到这条一直挂着的连接，新开的连接要过一两分钟才看得到。
                    // 所以就在这条连接上把收件箱收下来，不等后面新开连接的整轮同步。
                    self.sync_inbox_on(account_id, &mut conn, &remote).await;
                    break;
                }
            }
            conn.logout().await;
            Ok::<(), Error>(())
        }
        .await;
        if let Err(e) = res {
            tracing::warn!("[{}] 收件箱检查连接出错，稍后重试：{e}", acc.email);
            let left = POLL_INTERVAL.saturating_sub(started.elapsed());
            tokio::time::sleep(left.max(INBOX_CHECK)).await;
        }
    }

    /// 后台补齐各文件夹里服务器有、本地没有的旧邮件。每轮最多花 OLD_MAIL_BUDGET，按文件夹顺序（收件箱在前）、
    /// 每个文件夹从新到旧补，没补完的下一轮同步时重新算出来接着补。
    /// 补进来的是旧邮件：不弹通知、不过黑名单和收件规则（规则只处理新到的邮件）。
    async fn backfill_old(&self, account_id: &str, conn: &mut ImapConn, folders: Vec<(String, Vec<u32>)>) -> Result<()> {
        let t0 = std::time::Instant::now();
        for (path, missing) in folders {
            let fid = folder_id_of(account_id, &path);
            // 本地已有的（包括已在本地删除、还没同步到服务器的）不拉
            let mut todo = Vec::with_capacity(missing.len());
            for u in missing {
                if self.store.get_message_by_uid(&fid, u)?.is_none() {
                    todo.push(u);
                }
            }
            if todo.is_empty() {
                continue;
            }
            if t0.elapsed() > OLD_MAIL_BUDGET {
                return Ok(());
            }
            conn.select(&path).await?;
            tracing::info!("[{path}] 后台补齐较早的邮件：还差 {} 封", todo.len());
            let mut n = 0usize;
            for chunk in todo.chunks(crate::imap::FETCH_BATCH as usize) {
                if t0.elapsed() > OLD_MAIL_BUDGET {
                    tracing::info!("[{path}] 本轮补齐 {n} 封，剩下的下一轮继续");
                    return Ok(());
                }
                let set = chunk.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
                let headers = conn.fetch_headers_set(&set, 0).await?;
                let mut wrote = false;
                for h in &headers {
                    if self.store.get_message_by_uid(&fid, h.uid)?.is_some() {
                        continue;
                    }
                    let stored = self.build_stored(account_id, &fid, h)?;
                    self.store.bump_contact(&stored.summary.from.email, stored.summary.from.name.as_deref())?;
                    self.store.upsert_message(&stored)?;
                    n += 1;
                    wrote = true;
                }
                if wrote {
                    self.sink.emit(Event::Changed(ChangedEvent { account_id: account_id.into(), folder_ids: vec![fid.clone()] }));
                }
            }
            tracing::info!("[{path}] 补齐 {n} 封较早的邮件");
        }
        Ok(())
    }

    /// 预取收件箱里最新几封新邮件的正文（同一条连接），第一次点开时不用再现连服务器下载。
    async fn prefetch_inbox_bodies(&self, account_id: &str, conn: &mut ImapConn, inbox_path: &str) {
        let fid = folder_id_of(account_id, inbox_path);
        let since = now_ms() - 3 * 24 * 3600 * 1000;
        let list = match self.store.recent_without_body(&fid, since, PREFETCH_BODIES) {
            Ok(l) if !l.is_empty() => l,
            _ => return,
        };
        if conn.select(inbox_path).await.is_err() {
            return;
        }
        let t0 = std::time::Instant::now();
        let mut n = 0;
        for (_uid, id) in list {
            let Ok(Some(m)) = self.store.get_message(&id) else { continue };
            if m.body_raw.is_some() {
                continue;
            }
            // 带附件的大邮件只预取正文（约 0.5 秒），附件等打开时在后台下载
            match self.download_body_on(conn, m).await {
                Ok(_) => n += 1,
                Err(_) => break,
            }
        }
        tracing::info!("预取正文 {n} 封（{} ms）", t0.elapsed().as_millis());
    }

    /// 在已登录的连接上只同步收件箱（检查连接发现变化时用），完成后通知界面刷新。
    async fn sync_inbox_on(&self, account_id: &str, conn: &mut ImapConn, remote: &[RemoteFolder]) {
        let selectable: Vec<&RemoteFolder> = remote.iter().filter(|f| f.selectable).collect();
        let Some(inbox) = selectable.iter().find(|f| f.role == FolderRole::Inbox).copied() else { return };
        let known_paths: HashSet<String> = selectable.iter().map(|f| f.path.clone()).collect();
        let mut roles: HashMap<FolderRole, String> = HashMap::new();
        for f in selectable.iter() {
            roles.entry(f.role).or_insert_with(|| f.path.clone());
        }
        let mut changed = Vec::new();
        let t0 = std::time::Instant::now();
        match self.sync_folder(account_id, conn, inbox, &mut changed, &roles, &known_paths, &mut Vec::new()).await {
            Ok(n) => {
                if n > 0 {
                    self.sink.emit(Event::Blocked(BlockedEvent { count: n }));
                }
                tracing::info!("收件箱快速收取完成（{} ms）", t0.elapsed().as_millis());
            }
            Err(e) => tracing::warn!("收件箱快速收取失败：{e}"),
        }
        if !changed.is_empty() {
            self.sink.emit(Event::Changed(ChangedEvent { account_id: account_id.into(), folder_ids: changed }));
        }
        self.prefetch_inbox_bodies(account_id, conn, &inbox.path).await;
    }

    /// 立即同步（None = 全部账号）。异步进行，进度走 mail://accounts 事件。
    pub fn sync_now(&self, account_id: Option<&str>) {
        tracing::info!("立即收取：{}", account_id.unwrap_or("全部账号"));
        match account_id {
            Some(id) => self.waker(id).notify_one(),
            None => {
                for a in self.store.list_accounts().unwrap_or_default() {
                    self.waker(&a.id).notify_one();
                }
            }
        }
    }

    // ================= 账号 =================

    /// 测试 IMAP 登录与 SMTP 认证。
    pub async fn test_account(&self, new: &NewAccount, password: &str) -> Result<()> {
        ensure_secure(&new.imap)?;
        ensure_secure(&new.smtp)?;
        let username = if new.username.trim().is_empty() { new.email.clone() } else { new.username.clone() };
        let conn = ImapConn::connect(&new.imap, &username, password).await?;
        conn.logout().await;
        smtp::test_connection(&new.smtp, &username, password).await
    }

    /// 先测试再保存；密码只进钥匙串。随后后台开始首次同步。
    pub async fn add_account(self: &Arc<Self>, new: NewAccount, password: String) -> Result<Account> {
        self.test_account(&new, &password).await?;
        let id = uuid::Uuid::new_v4().to_string();
        let username = if new.username.trim().is_empty() { new.email.clone() } else { new.username.clone() };
        let account = Account {
            id: id.clone(),
            email: new.email.clone(),
            display_name: if new.display_name.trim().is_empty() { new.email.clone() } else { new.display_name.clone() },
            color: palette_color(&id),
            imap: new.imap,
            smtp: new.smtp,
            username,
            signature: String::new(),
            auth_type: AuthType::Password,
            status: AccountStatus::Syncing,
            last_error: None,
            last_sync_at: None,
            enabled: true,
        };
        self.secrets.set(&id, &password)?;
        self.store.put_account(&account)?;
        self.emit_accounts();
        if self.started.load(Ordering::SeqCst) {
            self.spawn_account_loop(id.clone());
        }
        self.waker(&id).notify_one();
        Ok(account)
    }

    pub async fn update_account(self: &Arc<Self>, account: Account, password: Option<String>) -> Result<Account> {
        let existing = self.store.get_account(&account.id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        // 登录方式不能互相切换：OAuth2 账号没有授权码，授权码账号也不能改成一键授权
        if existing.auth_type != account.auth_type {
            return Err(Error::msg(match existing.auth_type {
                AuthType::OAuth2 => "Gmail 账号不能改为授权码登录，请删除后重新添加",
                AuthType::Password => "这个账号不能改为一键授权，请删除后重新添加",
            }));
        }
        // OAuth2 账号忽略 password（没有授权码可改）
        let password = if account.auth_type == AuthType::OAuth2 { None } else { password };
        if let Some(pw) = &password {
            let new = NewAccount {
                email: account.email.clone(),
                display_name: account.display_name.clone(),
                username: account.username.clone(),
                imap: account.imap.clone(),
                smtp: account.smtp.clone(),
            };
            self.test_account(&new, pw).await?;
            self.secrets.set(&account.id, pw)?;
        }
        self.store.put_account(&account)?;
        self.emit_accounts();
        self.waker(&account.id).notify_one();
        Ok(account)
    }

    /// 启用 / 停用账号（第 37 节）。停用：同步循环与 IDLE 挂起，本地邮件和授权码保留；启用：立即同步。
    pub fn set_account_enabled(self: &Arc<Self>, account_id: &str, enabled: bool) -> Result<Account> {
        let mut acc = self.store.get_account(account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        if acc.enabled == enabled {
            return Ok(acc);
        }
        acc.enabled = enabled;
        self.store.put_account(&acc)?;
        self.emit_accounts();
        // 唤醒账号循环：停用时打断正在进行的 IDLE，启用时立即同步
        self.waker(account_id).notify_one();
        Ok(acc)
    }

    pub fn remove_account(&self, account_id: &str) -> Result<()> {
        // 先记下邮件 id，删库后清理它们的附件缓存（明文文件不能残留在应用目录里）
        let ids = self.store.message_ids_for_account(account_id)?;
        self.store.delete_account(account_id)?;
        for id in ids {
            let _ = std::fs::remove_dir_all(self.cache_dir.join(cache_key(&id)));
        }
        let _ = self.secrets.delete(account_id);
        let _ = self.secrets.delete_refresh_token(account_id);
        self.access_tokens.lock().unwrap().remove(account_id);
        self.emit_accounts();
        Ok(())
    }

    pub fn list_accounts(&self) -> Result<Vec<Account>> {
        self.store.list_accounts()
    }

    pub fn list_folders(&self, account_id: Option<&str>) -> Result<Vec<Folder>> {
        self.store.list_folders(account_id)
    }

    // ================= 同步 =================

    /// 完整同步一个账号：文件夹列表 → 每个文件夹增量拉取 → 删除检测 → 标记刷新。
    /// 单个文件夹失败只记录、不影响其他文件夹（INBOX 优先同步）；所有错误汇总后返回。
    pub async fn sync_account(&self, account_id: &str) -> Result<()> {
        let acc = self.store.get_account(account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        if !acc.enabled {
            // 第 37 节：停用的账号不连服务器
            return Ok(());
        }
        let t0 = std::time::Instant::now();
        tracing::info!("[{}] 开始同步：读取凭据", acc.email);
        let cred = self.credential(&acc).await?;
        self.set_status(account_id, AccountStatus::Syncing, None);
        tracing::info!("[{}] 连接 {}:{}", acc.email, acc.imap.host, acc.imap.port);
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        tracing::info!("[{}] 登录成功（{} ms），列文件夹", acc.email, t0.elapsed().as_millis());
        let remote = conn.list_folders().await?;
        tracing::info!("[{}] 服务器共 {} 个文件夹", acc.email, remote.len());
        let mut selectable: Vec<&RemoteFolder> = remote.iter().filter(|f| f.selectable).collect();
        // INBOX 优先：前面的文件夹出错不应该让收件箱拿不到新邮件
        selectable.sort_by_key(|f| if f.role == FolderRole::Inbox { 0 } else { 1 });
        let paths: Vec<String> = selectable.iter().map(|f| f.path.clone()).collect();
        let known_paths: HashSet<String> = paths.iter().cloned().collect();
        // 归档文件夹可能是探测出来的、服务器 LIST 看不见（QQ 关闭「收取我的文件夹」）：
        // 不能按 LIST 结果删掉，否则刚归档完一次，下一次同步就把它连同本地邮件一起清掉。
        let mut retain_paths = paths.clone();
        for f in self.store.list_folders(Some(account_id))? {
            if f.role == FolderRole::Archive && !retain_paths.contains(&f.path) {
                retain_paths.push(f.path);
            }
        }
        self.store.retain_folders(account_id, &retain_paths)?;
        // 角色 → 服务器路径：黑名单拦截移到废纸篓/垃圾邮件时需要
        let mut roles: HashMap<FolderRole, String> = HashMap::new();
        for f in selectable.iter() {
            roles.entry(f.role).or_insert_with(|| f.path.clone());
        }
        let mut changed = Vec::new();
        let mut emitted = 0usize;
        let mut errors: Vec<String> = Vec::new();
        let mut blocked_total: i64 = 0;
        // 各文件夹里服务器有、本地没有的旧邮件（比游标小的 UID），所有文件夹同步完后在后台慢慢补
        let mut backfill: Vec<(String, Vec<u32>)> = Vec::new();
        for rf in selectable {
            let Some(cur) = self.store.get_account(account_id)? else {
                // 同步途中账号被删除：立即停止写入，避免孤儿数据
                return Err(Error::msg("账号已删除"));
            };
            if !cur.enabled {
                // 同步途中被停用：不再处理后面的文件夹
                break;
            }
            let tf = std::time::Instant::now();
            tracing::info!("[{}] 同步文件夹 {}（{}）", acc.email, rf.name, rf.path);
            match self.sync_folder(account_id, &mut conn, rf, &mut changed, &roles, &known_paths, &mut backfill).await {
                Ok(n) => {
                    blocked_total += n;
                    tracing::info!("[{}] 文件夹 {} 完成（{} ms）", acc.email, rf.name, tf.elapsed().as_millis());
                    // 每个文件夹同步完就通知界面刷新（收件箱排第一个），新邮件不用等全部文件夹都同步完才出现
                    if changed.len() > emitted {
                        self.sink.emit(Event::Changed(ChangedEvent {
                            account_id: account_id.into(),
                            folder_ids: changed[emitted..].to_vec(),
                        }));
                        emitted = changed.len();
                    }
                    if rf.role == FolderRole::Inbox {
                        self.prefetch_inbox_bodies(account_id, &mut conn, &rf.path).await;
                    }
                }
                Err(e) => {
                    tracing::warn!("[{}] 同步文件夹 {}（{}）失败（{} ms）：{e}", acc.email, rf.name, rf.path, tf.elapsed().as_millis());
                    // 超时或断线后这条连接里可能还残留上一条命令的数据，继续用会让后面的文件夹也超时：重连
                    let msg = e.to_string();
                    if msg.contains("超时") || msg.contains("断开") || msg.contains("IMAP 错误") {
                        // 坏连接直接丢弃，不发 LOGOUT（它也会等到超时）
                        drop(conn);
                        match ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await {
                            Ok(c) => {
                                conn = c;
                                tracing::info!("[{}] 已重新连接", acc.email);
                            }
                            Err(e2) => {
                                tracing::warn!("[{}] 重新连接失败：{e2}", acc.email);
                                errors.push(format!("{}：{e}", rf.name));
                                return Err(Error::msg(format!("部分文件夹同步失败：{}", errors.join("；"))));
                            }
                        }
                    }
                    errors.push(format!("{}：{e}", rf.name));
                }
            }
        }
        // 后台补齐旧邮件放在所有文件夹之后（收件箱排第一个）：限时，出错只记日志，不影响本轮结果
        if !backfill.is_empty() {
            if let Err(e) = self.backfill_old(account_id, &mut conn, backfill).await {
                tracing::warn!("[{}] 补齐较早邮件失败，下一轮再试：{e}", acc.email);
            }
        }
        conn.logout().await;
        if blocked_total > 0 {
            self.sink.emit(Event::Blocked(BlockedEvent { count: blocked_total }));
        }
        self.sink.emit(Event::Changed(ChangedEvent { account_id: account_id.into(), folder_ids: changed }));
        tracing::info!("[{}] 本轮同步结束，用时 {} ms，失败 {} 个文件夹", acc.email, t0.elapsed().as_millis(), errors.len());
        if errors.is_empty() {
            self.set_status(account_id, AccountStatus::Ok, None);
            Ok(())
        } else {
            Err(Error::msg(format!("部分文件夹同步失败：{}", errors.join("；"))))
        }
    }

    /// 同步单个文件夹。返回本次被黑名单拦截的邮件数。出错时由调用方记录，不影响其他文件夹。
    async fn sync_folder(
        &self,
        account_id: &str,
        conn: &mut ImapConn,
        rf: &RemoteFolder,
        changed: &mut Vec<String>,
        roles: &HashMap<FolderRole, String>,
        known_paths: &HashSet<String>,
        backfill_out: &mut Vec<(String, Vec<u32>)>,
    ) -> Result<i64> {
        let sync_started = Instant::now();
        let fid = folder_id_of(account_id, &rf.path);
        let prev = self.store.get_folder(&fid)?;
        let folder = Folder {
            id: fid.clone(),
            account_id: account_id.into(),
            name: rf.name.clone(),
            path: rf.path.clone(),
            role: rf.role,
            unread: 0,
            total: 0,
        };
        self.store.put_folder(&FolderRow {
            folder,
            uidvalidity: prev.as_ref().and_then(|p| p.uidvalidity),
            last_uid: prev.as_ref().map(|p| p.last_uid).unwrap_or(0),
        })?;
        let info = conn.select(&rf.path).await?;
        let mut last_uid = prev.as_ref().map(|p| p.last_uid).unwrap_or(0);
        let mut first_sync = prev.as_ref().map(|p| p.last_uid == 0).unwrap_or(true);
        let uv_changed = prev
            .as_ref()
            .map(|p| p.uidvalidity.is_some() && p.uidvalidity != Some(info.uidvalidity))
            .unwrap_or(false);
        // 置顶与稍后提醒是本地状态：UIDVALIDITY 变化时按 Message-ID 迁移到重新拉取的记录
        let mut carry: HashMap<String, (bool, Option<i64>)> = HashMap::new();
        if uv_changed {
            for (_, id) in self.store.folder_uids(&fid)? {
                if let Some(m) = self.store.get_message(&id)? {
                    if m.summary.pinned || m.summary.snooze_until.is_some() {
                        if let Some(mid) = m.extra.message_id_header.clone() {
                            carry.insert(mid, (m.summary.pinned, m.summary.snooze_until));
                        }
                    }
                }
            }
            // 服务器重建了文件夹：本地缓存全部作废，重新拉取，且不当作新邮件通知
            self.store.clear_folder(&fid)?;
            last_uid = 0;
            first_sync = true;
        }
        let mut from = if last_uid == 0 { info.uidnext.saturating_sub(INITIAL_WINDOW).max(1) } else { last_uid + 1 };
        // 每个文件夹都按序号核对最后 30 封。QQ 偶尔 UID FETCH n:* 看不到刚到的新邮件（EXISTS 已经加 1），
        // 别的客户端或收件规则移进来的邮件也一样（规则移到「通知」后这个文件夹一直拉不到，只有收件箱核对过）。
        // 序号能拿到它的 UID，后面按 UID 单独拉。只取比游标大的，避免把本地刚移走、服务器还没移完的邮件拉回来。
        let mut extra_uids: Option<Vec<u32>> = None;
        if info.exists > 0 {
            match conn.recent_uids_by_seq(info.exists, 30).await {
                Ok(uids) => {
                    let mut missing: Vec<u32> = uids.into_iter().filter(|u| *u > last_uid).collect();
                    missing.sort_unstable();
                    if !missing.is_empty() {
                        if last_uid > 0 {
                            tracing::info!("[{}] 按序号发现新邮件 UID {:?}（游标 {last_uid}，服务器报 UIDNEXT {}）", rf.name, missing, info.uidnext);
                        }
                        extra_uids = Some(missing);
                    }
                }
                Err(e) => tracing::warn!("[{}] 按序号核对新邮件失败：{e}", rf.name),
            }
        }
        // 新邮件的黑名单拦截只在收件箱进行：Gmail 的 All Mail / 标签文件夹里是同一封邮件的另一份 UID，
        // 在那里再拦一次会重复写日志、重复计数。已发送、草稿、废纸篓、垃圾邮件里的邮件也不需要再拦。
        let blockable = rf.role == FolderRole::Inbox;
        let block_rules = if blockable { self.store.block_rules_for_account(account_id)? } else { Vec::new() };
        // 第 38 节·收件规则：在黑名单之后判断（先屏蔽后规则），同样只作用于收件箱的新邮件
        let mail_rules = if blockable { self.store.enabled_mail_rules_for_account(account_id)? } else { Vec::new() };
        let mut to_block: Vec<(u32, BlockRule, StoredMessage)> = Vec::new();
        let mut to_rule: Vec<(u32, MailRule, StoredMessage)> = Vec::new();
        // 拦截或规则失败的最小 UID：游标不能越过它，否则这封邮件下次同步不会再被处理
        let mut min_held_uid: Option<u32> = None;
        let mut new_unseen: Vec<StoredMessage> = Vec::new();
        // 163 等服务器 UID 稀疏（相邻两封可能差几万）：
        // ① 初次同步按「UIDNEXT 往前 300 个 UID」取，范围里可能一封都没有（已发送是空的）→ 改按序号取最后 300 封；
        // ② 按 25 个 UID 一批拉，会发出成千上万次空 FETCH，已发送等文件夹很久都同步不全 →
        //    跨度大时先 UID SEARCH 列出真实存在的 UID，按 UID 列表分批拉；QQ 这类 UID 连续的服务器照旧按范围拉。
        // ③ 老版本按 ① 同步过、本地远少于 300 封的文件夹，补拉一次最后 300 封里缺的（每个文件夹只做一次）。
        let mut listed: Option<Vec<u32>> = None;
        let mut backfill: Vec<u32> = Vec::new();
        // 补拉检查做完、邮件也拉完后才记「已补拉」，中途出错下次再来
        let mut backfill_mark: Option<String> = None;
        if info.exists > 0 {
            // 这几步出错（服务器不支持等）都退回原来的按 UID 范围拉，不让整个文件夹同步失败
            if last_uid == 0 {
                match conn.recent_uids_by_seq(info.exists, INITIAL_WINDOW).await {
                    Ok(uids) => {
                        if let Some(&m) = uids.iter().min() {
                            from = m;
                        }
                        if info.uidnext.saturating_sub(from) > SPARSE_UID_SPAN {
                            listed = Some(uids);
                        }
                    }
                    Err(e) => tracing::warn!("[{}] 按序号取最近邮件失败，按 UID 范围拉：{e}", rf.name),
                }
            } else if info.uidnext.saturating_sub(from) > SPARSE_UID_SPAN {
                match conn.search_uids_from(from).await {
                    Ok(uids) => listed = Some(uids),
                    Err(e) => tracing::warn!("[{}] UID SEARCH 失败，按 UID 范围拉：{e}", rf.name),
                }
            }
            let bf_key = format!("backfill_v1:{fid}");
            if last_uid > 0 && self.store.get_kv(&bf_key)?.is_none() {
                let local: HashSet<u32> = self.store.folder_uids(&fid)?.into_iter().map(|(u, _)| u).collect();
                let mut done = true;
                if (local.len() as u32) < info.exists.min(INITIAL_WINDOW) {
                    let pending = self.store.pending_remote_uids(account_id)?;
                    match conn.recent_uids_by_seq(info.exists, INITIAL_WINDOW).await {
                        Ok(recent) => {
                            for u in recent {
                                if u < from && !local.contains(&u) && !pending.contains(&u) && self.store.get_message_by_uid(&fid, u)?.is_none() {
                                    backfill.push(u);
                                }
                            }
                        }
                        Err(e) => {
                            // 下次同步再试
                            tracing::warn!("[{}] 补拉较早邮件：按序号取 UID 失败，下次再试：{e}", rf.name);
                            done = false;
                        }
                    }
                    backfill.sort_unstable();
                    if !backfill.is_empty() {
                        tracing::info!("[{}] 补拉 {} 封较早的邮件（本地 {} 封，服务器 {} 封）", rf.name, backfill.len(), local.len(), info.exists);
                    }
                }
                if done {
                    backfill_mark = Some(bf_key);
                }
            }
            if let Some(l) = &listed {
                tracing::info!("[{}] UID 跨度大（{}–{}），按 UID 列表拉 {} 封", rf.name, from, info.uidnext, l.len());
            }
        }
        if info.exists > 0 {
          // 分批拉取、每批落盘：腾讯企业邮箱这类慢服务器每封头要 0.5–1 秒，
          // 一次拉完会超时且前面拉到的全部作废；分批后用户能边收边看，中断了下次从游标续上。
          // 先拉补拉的旧邮件和列出的 UID（每批 FETCH_BATCH 封），最后再用 `n:*` 拉一次，兜住刚到的新邮件。
          let by_list = listed.is_some();
          let mut queue: std::collections::VecDeque<u32> = backfill.into_iter().chain(listed.unwrap_or_default()).collect();
          let mut start = if by_list { queue.back().map(|u| u + 1).unwrap_or(from).max(from) } else { from };
          loop {
            let (set, last_batch, min_uid) = if !queue.is_empty() {
                let n = queue.len().min(crate::imap::FETCH_BATCH as usize);
                let chunk: Vec<String> = queue.drain(..n).map(|u| u.to_string()).collect();
                (chunk.join(","), false, 0)
            } else if by_list {
                (format!("{start}:*"), true, start)
            } else {
                let (set, last) = crate::imap::header_batch(start, info.uidnext);
                (set, last, from)
            };
            let mut headers = conn.fetch_headers_set(&set, min_uid).await?;
            if last_batch {
                // 范围拉取漏掉的新邮件（见上面按序号核对），按 UID 单独拉，和范围结果合并处理
                if let Some(extra) = extra_uids.take() {
                    // 范围拉取已经拿到的不再重拉：腾讯企业邮箱拉一封带大附件的邮件头要 5 秒以上，重拉一遍新邮件就晚到 5 秒
                    let got: HashSet<u32> = headers.iter().map(|h| h.uid).collect();
                    let need: Vec<String> = extra.iter().filter(|u| !got.contains(u)).map(|u| u.to_string()).collect();
                    if !need.is_empty() {
                        let more = conn.fetch_headers_set(&need.join(","), from).await?;
                        let more: Vec<RemoteHeader> = more.into_iter().filter(|h| !got.contains(&h.uid)).collect();
                        if !more.is_empty() {
                            tracing::info!("按 UID 补拉到 {} 封新邮件", more.len());
                        }
                        headers.extend(more);
                        headers.sort_by_key(|h| h.uid);
                    }
                }
            }
            for h in &headers {
                let mut stored = self.build_stored(account_id, &fid, h)?;
                last_uid = last_uid.max(h.uid);
                let existing = self.store.get_message_by_uid(&fid, h.uid)?;
                // 第二轮·黑名单：新邮件信封在写入库、发通知之前判断，命中则不入库、不计未读、不通知
                if existing.is_none() && !block_rules.is_empty() {
                    if let Some(rule) = self.blocking_rule(&block_rules, &stored)? {
                        min_held_uid = Some(min_held_uid.map_or(h.uid, |m| m.min(h.uid)));
                        to_block.push((h.uid, rule, stored));
                        continue;
                    }
                }
                if existing.is_none() && !mail_rules.is_empty() {
                    // 被屏蔽后恢复并保留的邮件不再被规则处理（与黑名单豁免一致）
                    let allowed = match &stored.extra.message_id_header {
                        Some(mid) => self.store.is_message_allowed(mid)?,
                        None => false,
                    };
                    if !allowed {
                        if let Some(rule) = rules::first_match(&mail_rules, &stored.summary.from, &stored.summary.subject).cloned() {
                            min_held_uid = Some(min_held_uid.map_or(h.uid, |m| m.min(h.uid)));
                            to_rule.push((h.uid, rule, stored));
                            continue;
                        }
                    }
                }
                let merged = match existing {
                    Some(mut old) => {
                        // 保留本地字段：置顶、稍后、已有正文与附件。
                        let s = stored.summary.clone();
                        old.extra.from_all = stored.extra.from_all.clone();
                        old.summary.seen = s.seen;
                        old.summary.flagged = s.flagged;
                        old.summary.answered = s.answered;
                        old.summary.thread_id = s.thread_id;
                        old.summary.date = s.date;
                        old.summary.subject = s.subject;
                        old.summary.from = s.from;
                        old.summary.to = s.to;
                        old.summary.cc = s.cc;
                        keep_local_flags(&self.local_flags.lock().unwrap(), &mut old, sync_started);
                        old
                    }
                    None => {
                        if let Some(mid) = stored.extra.message_id_header.clone() {
                            if let Some((pinned, snooze)) = carry.get(&mid) {
                                stored.summary.pinned = *pinned;
                                stored.summary.snooze_until = *snooze;
                            }
                        }
                        // 通讯录：已发送里记收件人（发件人是自己），其他文件夹记发件人
                        if rf.role == FolderRole::Sent {
                            for a in stored.summary.to.iter().chain(stored.summary.cc.iter()) {
                                self.store.bump_contact(&a.email, a.name.as_deref())?;
                            }
                        } else {
                            self.store.bump_contact(&stored.summary.from.email, stored.summary.from.name.as_deref())?;
                        }
                        // 只提醒最近 6 小时内的：慢服务器首次同步中断后续传的旧邮件不该弹通知
                        if !h.flags.seen && rf.role == FolderRole::Inbox && !first_sync && h.internal_date > now_ms() - 6 * 3_600_000 {
                            new_unseen.push(stored.clone());
                        }
                        stored
                    }
                };
                self.store.upsert_message(&merged)?;
            }
            if min_held_uid.is_none() && !headers.is_empty() {
                self.store.update_folder_sync(&fid, info.uidvalidity, last_uid)?;
                self.sink.emit(Event::Changed(ChangedEvent { account_id: account_id.into(), folder_ids: vec![fid.clone()] }));
            }
            if last_batch {
                break;
            }
            if !by_list && min_uid != 0 {
                start = start.saturating_add(crate::imap::FETCH_BATCH);
            }
          }
        }
        if let Some(k) = backfill_mark {
            self.store.set_kv(&k, "1")?;
        }
        // 已发送：服务器自动保存的副本可能改写了 Message-ID（QQ 会改写），
        // 所以占位不按 Message-ID 对账，而是看文件夹里有没有主题相同、日期相近的真实邮件。
        if rf.role == FolderRole::Sent {
            self.reconcile_sent_placeholders(&fid);
        }
        // 黑名单拦截与收件规则的服务器操作：必须在删除检测之前（此时仍选中该文件夹）
        let mut held_failed: Option<u32> = None;
        let blocked = if to_block.is_empty() {
            0
        } else {
            let min_uid = to_block.iter().map(|(u, _, _)| *u).min();
            match self.block_new_envelopes(conn, account_id, &rf.path, roles, to_block).await {
                Some(n) => n,
                None => {
                    held_failed = min_uid;
                    0
                }
            }
        };
        if !to_rule.is_empty() {
            let failed = self.apply_new_mail_rules(conn, account_id, &rf.path, roles, known_paths, to_rule).await;
            held_failed = min_opt(held_failed, failed);
        }
        if let Some(u) = held_failed {
            // 失败的邮件仍在服务器收件箱：游标退回到它之前，下次同步重新处理
            last_uid = last_uid.min(u.saturating_sub(1));
        }
        // 删除检测 + 标记刷新。exists 为 0 时也要执行：服务器清空文件夹后，本地残留的邮件必须清掉。
        // 本地「已发送占位」不是服务器邮件，不能按 UID 对账（否则发信后第一次同步就把它删掉，
        // 服务器副本还没保存好，列表里刚发出的邮件会消失一下）；占位由同步到的真实副本按 Message-ID 接替。
        let remote_uids = conn.search_all_uids().await?;
        let local = self.store.folder_uids(&fid)?;
        let gone: Vec<String> = local
            .iter()
            .filter(|(u, _)| !is_local_sent_uid(*u) && !remote_uids.contains(u))
            .map(|(_, id)| id.clone())
            .collect();
        self.store.delete_messages(&gone)?;
        // 服务器上有、本地没有的旧邮件（初次同步只拉了最新的一批）：记下来，本轮最后在后台补
        {
            let have: HashSet<u32> = local.iter().map(|(u, _)| *u).collect();
            let pending = self.store.pending_remote_uids(account_id)?;
            let mut missing: Vec<u32> = remote_uids
                .iter()
                .copied()
                .filter(|u| *u <= last_uid && !have.contains(u) && !pending.contains(u))
                .collect();
            // 按设置决定补多少：最近 300 封只靠初次同步，不补；最近 3 个月只补这段时间里的
            if !missing.is_empty() {
                match self.store.get_settings()?.sync_range {
                    SyncRange::Recent => missing.clear(),
                    SyncRange::Months3 => {
                        let since = (chrono::Utc::now() - chrono::Duration::days(SYNC_MONTHS3_DAYS)).format("%d-%b-%Y").to_string();
                        let recent = conn.search_uids_since(&since).await?;
                        missing.retain(|u| recent.contains(u));
                    }
                    SyncRange::All => {}
                }
            }
            if !missing.is_empty() {
                // 从新到旧补
                missing.sort_unstable_by(|a, b| b.cmp(a));
                backfill_out.push((rf.path.clone(), missing));
            }
        }
        let mut recent: Vec<u32> = local.iter().filter(|(u, _)| remote_uids.contains(u)).map(|(u, _)| *u).collect();
        let skip = recent.len().saturating_sub(FLAG_REFRESH_WINDOW);
        recent.drain(..skip);
        for (uid, flags) in conn.fetch_flags(&recent).await? {
            let local = self.local_flags.lock().unwrap();
            if let Some(mut m) = self.store.get_message_by_uid(&fid, uid)? {
                let before = (m.summary.seen, m.summary.flagged, m.summary.answered);
                apply_flags(&mut m, flags);
                keep_local_flags(&local, &mut m, sync_started);
                // 绝大多数邮件的标记没变，不用写库
                if before != (m.summary.seen, m.summary.flagged, m.summary.answered) {
                    self.store.upsert_message(&m)?;
                }
            }
        }
        self.store.update_folder_sync(&fid, info.uidvalidity, last_uid)?;
        changed.push(fid.clone());
        if !new_unseen.is_empty() && self.store_settings_notify() {
            // 逐封通知用的摘要：按日期从新到旧取前 NEW_MAIL_ITEMS 封；latest 仍是其中最新的一封
            let mut newest: Vec<MessageSummary> = new_unseen.iter().map(|m| m.summary.clone()).collect();
            newest.sort_by(|a, b| b.date.cmp(&a.date));
            if let Some(latest) = newest.first().cloned() {
                newest.truncate(NEW_MAIL_ITEMS);
                self.sink.emit(Event::NewMail(NewMailEvent {
                    account_id: account_id.into(),
                    count: new_unseen.len() as i64,
                    latest,
                    items: newest,
                }));
            }
        }
        Ok(blocked)
    }

    /// 命中的黑名单规则。豁免（恢复过且选择保留的）邮件不拦截。
    fn blocking_rule(&self, rules: &[BlockRule], m: &StoredMessage) -> Result<Option<BlockRule>> {
        if let Some(mid) = &m.extra.message_id_header {
            if self.store.is_message_allowed(mid)? {
                return Ok(None);
            }
        }
        let emails = blocklist::addresses_of(&m.summary.from, &m.extra.from_all, &m.extra.sender, &m.extra.reply_to);
        Ok(rules.iter().find(|r| blocklist::any_matches(&r.pattern, &emails)).cloned())
    }

    /// 对新拉到的被拦截邮件执行 blockAction（当前已选中源文件夹），成功后写拦截记录并累加命中次数。
    /// 返回实际拦截的封数；服务器操作失败时返回 None，邮件仍留在服务器上，并发出 op-failed。
    async fn block_new_envelopes(
        &self,
        conn: &mut ImapConn,
        account_id: &str,
        src_path: &str,
        roles: &HashMap<FolderRole, String>,
        items: Vec<(u32, BlockRule, StoredMessage)>,
    ) -> Option<i64> {
        let action = self.store.get_settings().map(|s| s.block_action).unwrap_or(BlockAction::Trash);
        let uids: Vec<u32> = items.iter().map(|(u, _, _)| *u).collect();
        match self.run_block_action(conn, src_path, action, &uids, roles).await {
            Ok(dest) => {
                let n = items.len() as i64;
                self.record_blocks(account_id, action, dest, items.into_iter().map(|(_, r, m)| (r, m)));
                Some(n)
            }
            Err(e) => {
                self.sink.emit(Event::OpFailed(OpFailedEvent {
                    message: format!("屏蔽处理失败，这些邮件仍在服务器收件箱中：{e}"),
                }));
                None
            }
        }
    }

    /// 在服务器上执行拦截动作。返回目标文件夹路径（彻底删除为 None）。
    async fn run_block_action(
        &self,
        conn: &mut ImapConn,
        src_path: &str,
        action: BlockAction,
        uids: &[u32],
        roles: &HashMap<FolderRole, String>,
    ) -> Result<Option<String>> {
        let (role, fallback) = match action {
            BlockAction::Delete => {
                conn.check_expungeable(uids).await?;
                conn.store_flag(uids, "\\Deleted", true).await?;
                conn.expunge_uids(uids).await?;
                return Ok(None);
            }
            BlockAction::Trash => (FolderRole::Trash, "Trash"),
            BlockAction::Junk => (FolderRole::Junk, "Junk"),
        };
        let dest = match roles.get(&role) {
            Some(p) => p.clone(),
            None => {
                // 服务器上没有该角色的文件夹：按默认名创建并订阅
                if let Err(e) = conn.create(fallback).await {
                    tracing::debug!("CREATE {fallback}：{e}");
                }
                let _ = conn.subscribe(fallback).await;
                fallback.to_string()
            }
        };
        if dest != src_path {
            conn.move_uids(uids, &dest).await?;
        }
        Ok(Some(dest))
    }

    /// 写入拦截记录（只保留最近 1000 条在 store 内完成）并累加规则的命中次数。
    fn record_blocks(&self, account_id: &str, action: BlockAction, dest: Option<String>, items: impl Iterator<Item = (BlockRule, StoredMessage)>) {
        let now = now_ms();
        let dest_fid = dest.map(|d| folder_id_of(account_id, &d));
        for (rule, m) in items {
            let entry = BlockLogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                rule_id: rule.id.clone(),
                account_id: account_id.into(),
                from: m.summary.from.email.clone(),
                subject: m.summary.subject.clone(),
                date: m.summary.date,
                action,
                restored: false,
                message_id_header: m.extra.message_id_header.clone(),
                dest_folder_id: dest_fid.clone(),
            };
            let _ = self.store.insert_block_log(&entry, now);
            let _ = self.store.bump_block_rule(&rule.id, now);
        }
    }

    /// 收件规则在新邮件上执行（第 38 节）：按动作分组，每组一次批量 MOVE（标已读则 STORE \Seen）。
    /// 移走的邮件不入本地库；标已读的邮件在服务器成功后按已读入库。返回失败邮件里最小的 UID（None = 全部成功）。
    async fn apply_new_mail_rules(
        &self,
        conn: &mut ImapConn,
        account_id: &str,
        src_path: &str,
        roles: &HashMap<FolderRole, String>,
        known_paths: &HashSet<String>,
        items: Vec<(u32, MailRule, StoredMessage)>,
    ) -> Option<u32> {
        let mut groups: BTreeMap<String, Vec<(u32, MailRule, StoredMessage)>> = BTreeMap::new();
        for item in items {
            groups.entry(rule_group_key(&item.1.action)).or_default().push(item);
        }
        let mut failed: Option<u32> = None;
        for (_, group) in groups {
            let action = group[0].1.action.clone();
            let uids: Vec<u32> = group.iter().map(|(u, _, _)| *u).collect();
            let res: Result<()> = match &action {
                RuleAction::MarkRead => conn.store_flag(&uids, "\\Seen", true).await,
                other => match self.rule_dest(conn, other, roles, known_paths).await {
                    Ok(dest) if dest != src_path => conn.move_uids(&uids, &dest).await,
                    Ok(_) => Ok(()),
                    Err(e) => Err(e),
                },
            };
            match res {
                Ok(()) => {
                    let now = now_ms();
                    for (_, rule, mut m) in group {
                        let _ = self.store.bump_mail_rule(&rule.id, 1, now);
                        if matches!(action, RuleAction::MarkRead) {
                            m.summary.seen = true;
                            let _ = self.store.upsert_message(&m);
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("[{account_id}] 收件规则处理失败：{e}");
                    self.sink.emit(Event::OpFailed(OpFailedEvent {
                        message: format!("收件规则处理失败，这些邮件仍在服务器收件箱中：{e}"),
                    }));
                    failed = min_opt(failed, uids.iter().min().copied());
                }
            }
        }
        failed
    }

    /// 规则动作对应的服务器文件夹路径。用户文件夹不存在时创建；归档/废纸篓按角色找，找不到用默认名创建。
    async fn rule_dest(
        &self,
        conn: &mut ImapConn,
        action: &RuleAction,
        roles: &HashMap<FolderRole, String>,
        known_paths: &HashSet<String>,
    ) -> Result<String> {
        match action {
            RuleAction::Folder { path } => {
                if !known_paths.contains(path) {
                    // 本地还不知道这个文件夹：先在服务器上创建（已存在则失败，忽略）
                    if let Err(e) = conn.create(path).await {
                        tracing::debug!("CREATE {path}：{e}");
                    }
                    let _ = conn.subscribe(path).await;
                }
                Ok(path.clone())
            }
            RuleAction::Archive => {
                if let Some(p) = roles.get(&FolderRole::Archive).or_else(|| roles.get(&FolderRole::All)) {
                    return Ok(p.clone());
                }
                if let Err(e) = conn.create(ARCHIVE_FOLDER_PATH).await {
                    tracing::debug!("CREATE 归档：{e}");
                }
                let _ = conn.subscribe(ARCHIVE_FOLDER_PATH).await;
                Ok(ARCHIVE_FOLDER_PATH.to_string())
            }
            RuleAction::Trash => {
                if let Some(p) = roles.get(&FolderRole::Trash) {
                    return Ok(p.clone());
                }
                if let Err(e) = conn.create("Trash").await {
                    tracing::debug!("CREATE Trash：{e}");
                }
                let _ = conn.subscribe("Trash").await;
                Ok("Trash".to_string())
            }
            RuleAction::MarkRead | RuleAction::NewFolder { .. } => Err(Error::msg("内部错误：这个动作不需要移动邮件")),
        }
    }

    fn store_settings_notify(&self) -> bool {
        self.store.get_settings().map(|s| s.notifications).unwrap_or(true)
    }

    /// 由服务器头部构造一条本地记录（不含正文）。
    fn build_stored(&self, account_id: &str, folder_id: &str, h: &RemoteHeader) -> Result<StoredMessage> {
        let ph = mime::parse_headers(&h.header);
        let from = ph.from.first().cloned().unwrap_or_default();
        let mut snippet_src = h.header.clone();
        snippet_src.extend_from_slice(b"\r\n\r\n");
        snippet_src.extend_from_slice(&h.text_head);
        let body = mime::parse_body(&snippet_src);
        let raw_text = body.text.clone().or_else(|| body.html.as_ref().map(|x| sanitize::html_to_text(x))).unwrap_or_default();
        let snippet = mime::snippet_of(&raw_text);
        let date = if ph.date > 0 { ph.date } else { h.internal_date };
        let summary = MessageSummary {
            id: message_id_of(folder_id, h.uid),
            account_id: account_id.into(),
            folder_id: folder_id.into(),
            thread_id: format!("{account_id}|{}", thread_key(&ph)),
            subject: ph.subject.clone(),
            from,
            to: ph.to.clone(),
            cc: ph.cc.clone(),
            date,
            snippet,
            seen: h.flags.seen,
            flagged: h.flags.flagged,
            pinned: false,
            answered: h.flags.answered,
            has_attachments: looks_multipart_mixed(&h.header),
            snooze_until: None,
            thread_count: 0,
        };
        Ok(StoredMessage {
            summary,
            uid: h.uid,
            extra: DetailExtra {
                from_all: ph.from.clone(),
                sender: ph.sender,
                reply_to: ph.reply_to,
                bcc: ph.bcc,
                message_id_header: ph.message_id,
                in_reply_to: ph.in_reply_to,
                references: ph.references,
                ..Default::default()
            },
            body_raw: None,
        })
    }

    /// 确保正文已下载并清洗存储（打开邮件时按需调用）。
    pub(crate) async fn ensure_body(&self, id: &str) -> Result<StoredMessage> {
        let m = self.store.get_message(id)?.ok_or_else(|| Error::msg("邮件不存在或已删除"))?;
        if m.body_raw.is_some() || m.extra.text.is_some() {
            return Ok(m);
        }
        let folder = self.store.get_folder(&m.summary.folder_id)?.ok_or_else(|| Error::msg("文件夹不存在"))?;
        let acc = self.store.get_account(&m.summary.account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        let cred = self.credential(&acc).await?;
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        conn.select(&folder.folder.path).await?;
        let t0 = std::time::Instant::now();
        let res = self.download_body_on(&mut conn, m).await;
        conn.logout().await;
        if let Ok(m) = &res {
            tracing::info!("下载正文（{}）{} ms", if m.extra.partial { "只下正文，附件稍后" } else { "整封" }, t0.elapsed().as_millis());
        }
        res
    }

    /// 在已 SELECT 好的连接上下载正文。带附件的大邮件只下正文部分和小内嵌图，附件留到后台（见 complete_partial）。
    async fn download_body_on(&self, conn: &mut ImapConn, m: StoredMessage) -> Result<StoredMessage> {
        if m.summary.has_attachments {
            match conn.fetch_structure(m.uid).await {
                Ok((size, tree)) if size > PARTIAL_BODY_MIN && matches!(tree, crate::imap::PartNode::Multipart { .. }) => {
                    let mut secs = Vec::new();
                    let mut skipped = Vec::new();
                    for l in tree.leaves() {
                        secs.push(format!("{}.MIME", l.section));
                        if crate::imap::wanted_leaf(l, PARTIAL_INLINE_MAX) {
                            secs.push(l.section.clone());
                        } else {
                            // base64 编码后约是原文件的 4/3：用来显示附件大小
                            skipped.push(l.octets * 3 / 4);
                        }
                    }
                    let data = conn.fetch_sections(m.uid, &secs).await?;
                    let skel = crate::imap::build_skeleton(&tree, &data);
                    return self.store_body_with(m, &skel, Some(&skipped));
                }
                Ok(_) => {}
                Err(e) => tracing::warn!("读取邮件结构失败，改为整封下载：{e}"),
            }
        }
        let raw = conn.fetch_raw(m.uid).await?;
        self.store_body(m, &raw)
    }

    /// 后台补下还没下载正文的邮件（新的在前，大附件只下正文），下完后正文能被搜索到。
    fn spawn_body_backfill(self: &Arc<Self>, account_id: &str) {
        if self.backfill_list(account_id).is_empty() || !BODY_BACKFILL.lock().unwrap_or_else(|e| e.into_inner()).insert(account_id.to_string()) {
            return;
        }
        let this = Arc::clone(self);
        let account_id = account_id.to_string();
        tokio::spawn(async move {
            let res = this.backfill_bodies(&account_id).await;
            BODY_BACKFILL.lock().unwrap_or_else(|e| e.into_inner()).remove(&account_id);
            if let Err(e) = res {
                tracing::warn!("后台补下正文出错，下一轮再试：{e}");
            }
        });
    }

    fn backfill_list(&self, account_id: &str) -> Vec<(String, u32, String)> {
        let failed = BODY_BACKFILL_FAILED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match self.store.without_body(account_id, BACKFILL_PER_ROUND + failed.len() as i64) {
            Ok(l) => l.into_iter().filter(|(_, _, id)| !failed.contains(id)).take(BACKFILL_PER_ROUND as usize).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// 补下一轮正文（最多 BACKFILL_PER_ROUND 封），返回下载了几封。
    pub async fn backfill_bodies(&self, account_id: &str) -> Result<usize> {
        let list = self.backfill_list(account_id);
        if list.is_empty() {
            return Ok(0);
        }
        let acc = self.store.get_account(account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        if !acc.enabled {
            return Ok(0);
        }
        let cred = self.credential(&acc).await?;
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        let t0 = std::time::Instant::now();
        let (mut n, mut fails) = (0, 0);
        let mut current: Option<String> = None;
        for (fid, _uid, id) in list {
            if t0.elapsed() > BACKFILL_BUDGET || fails >= 3 {
                break;
            }
            let Ok(Some(m)) = self.store.get_message(&id) else { continue };
            if m.body_raw.is_some() {
                continue;
            }
            if current.as_deref() != Some(fid.as_str()) {
                let Some(f) = self.store.get_folder(&fid)? else { continue };
                if let Err(e) = conn.select(&f.folder.path).await {
                    tracing::warn!("[{}] 补下正文：打开文件夹 {} 失败：{e}", acc.email, f.folder.name);
                    BODY_BACKFILL_FAILED.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
                    fails += 1;
                    continue;
                }
                current = Some(fid.clone());
            }
            match self.download_body_on(&mut conn, m).await {
                Ok(_) => {
                    n += 1;
                    fails = 0;
                }
                Err(e) => {
                    tracing::debug!("补下正文失败：{e}");
                    BODY_BACKFILL_FAILED.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
                    fails += 1;
                }
            }
        }
        conn.logout().await;
        if n > 0 {
            tracing::info!("[{}] 后台补下正文 {n} 封（{} ms）", acc.email, t0.elapsed().as_millis());
        }
        Ok(n)
    }

    /// 后台补下载只下了正文的邮件（附件）。同一封同时只下一次。
    pub fn complete_partial(self: &Arc<Self>, id: &str) {
        if !FULL_BODY_JOBS.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string()) {
            return;
        }
        let this = Arc::clone(self);
        let id = id.to_string();
        tokio::spawn(async move {
            let t0 = std::time::Instant::now();
            let res = this.fetch_full_body(&id).await;
            FULL_BODY_JOBS.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            match res {
                Ok(()) => tracing::info!("后台下载附件完成（{} ms）", t0.elapsed().as_millis()),
                Err(e) => tracing::warn!("后台下载附件失败，打开附件时再试：{e}"),
            }
        });
    }

    async fn fetch_full_body(&self, id: &str) -> Result<()> {
        let m = self.store.get_message(id)?.ok_or_else(|| Error::msg("邮件不存在或已删除"))?;
        if !m.extra.partial {
            return Ok(());
        }
        let folder = self.store.get_folder(&m.summary.folder_id)?.ok_or_else(|| Error::msg("文件夹不存在"))?;
        let acc = self.store.get_account(&m.summary.account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        let cred = self.credential(&acc).await?;
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        conn.select(&folder.folder.path).await?;
        let raw = conn.fetch_raw(m.uid).await;
        conn.logout().await;
        // 下载期间邮件可能被改了（已读、置顶）：用最新的记录写回
        let latest = self.store.get_message(id)?.unwrap_or(m);
        self.store_body(latest, &raw?)?;
        Ok(())
    }

    /// 打开 / 保存附件前确保附件已下载：只下了正文的邮件，先等后台下载（或自己下载）完成。
    pub async fn ensure_attachments(self: &Arc<Self>, message_id: &str) -> Result<()> {
        let m = self.store.get_message(message_id)?.ok_or_else(|| Error::msg("邮件不存在"))?;
        if !m.extra.partial {
            return Ok(());
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        loop {
            let running = FULL_BODY_JOBS.lock().unwrap_or_else(|e| e.into_inner()).contains(message_id);
            if !running {
                // 没有后台任务（或刚失败）：自己下载
                return self.fetch_full_body(message_id).await;
            }
            if std::time::Instant::now() > deadline {
                return Err(Error::msg("附件还在下载，请稍后再试"));
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            if !self.store.get_message(message_id)?.map(|m| m.extra.partial).unwrap_or(false) {
                return Ok(());
            }
        }
    }

    /// 把下载到的原文解析后存进本地（正文 HTML、纯文本、附件缓存）。
    fn store_body(&self, m: StoredMessage, raw: &[u8]) -> Result<StoredMessage> {
        self.store_body_with(m, raw, None)
    }

    /// `skipped`：部分下载时没下载的附件（按文档顺序）的估计大小；这些附件在骨架里正文为空，不写缓存文件。
    fn store_body_with(&self, mut m: StoredMessage, raw: &[u8], skipped: Option<&[u64]>) -> Result<StoredMessage> {
        let parsed = mime::parse_body(raw);
        let dir = self.cache_dir.join(cache_key(&m.summary.id));
        std::fs::create_dir_all(&dir)?;
        let mut atts = Vec::new();
        let mut k = 0;
        for a in &parsed.attachments {
            let mut size = a.data.len() as i64;
            let pending = match skipped {
                Some(sk) if a.data.is_empty() && k < sk.len() => {
                    size = sk[k] as i64;
                    k += 1;
                    true
                }
                _ => false,
            };
            if !pending {
                std::fs::write(dir.join(a.index.to_string()), &a.data)?;
            }
            atts.push(Attachment {
                id: a.index.to_string(),
                filename: a.filename.clone(),
                mime_type: a.mime_type.clone(),
                size,
                inline: a.inline,
                content_id: a.content_id.clone(),
            });
        }
        m.extra.partial = k > 0;
        m.extra.attachments = atts;
        m.extra.text = parsed.text.clone();
        m.summary.has_attachments = m.extra.attachments.iter().any(|a| !a.inline);
        // 原始 HTML 保存（未清洗），读取时再清洗；没有 HTML 则由文本生成。
        m.body_raw = parsed.html.clone().or_else(|| parsed.text.as_ref().map(|t| sanitize::text_to_html(t)));
        if m.extra.text.is_none() {
            m.extra.text = m.body_raw.as_ref().map(|h| sanitize::html_to_text(h));
        }
        self.store.upsert_message(&m)?;
        Ok(m)
    }

    fn cid_map(&self, m: &StoredMessage) -> HashMap<String, String> {
        let mut map = HashMap::new();
        let dir = self.cache_dir.join(cache_key(&m.summary.id));
        for a in &m.extra.attachments {
            if let Some(cid) = &a.content_id {
                if let Ok(bytes) = std::fs::read(dir.join(&a.id)) {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                    map.insert(cid.clone(), format!("data:{};base64,{}", a.mime_type, b64));
                }
            }
        }
        map
    }

    pub(crate) fn to_detail(&self, m: StoredMessage, allow_remote: bool) -> MessageDetail {
        let (html, has_remote) = match &m.body_raw {
            Some(raw) => {
                let s = sanitize::sanitize_html(raw, &self.cid_map(&m), allow_remote);
                (Some(s.html), s.has_remote_images)
            }
            None => (None, false),
        };
        MessageDetail {
            summary: m.summary,
            reply_to: m.extra.reply_to,
            bcc: m.extra.bcc,
            message_id_header: m.extra.message_id_header,
            in_reply_to: m.extra.in_reply_to,
            references: m.extra.references,
            html,
            text: m.extra.text,
            has_remote_images: has_remote,
            attachments: m.extra.attachments,
        }
    }

    // ================= 查询 =================

    pub fn list_messages(&self, q: &ListQuery) -> Result<ListResult> {
        // 草稿只存在本地：草稿箱列表直接读 drafts 表，不再依赖服务器 Drafts 文件夹
        let drafts = match &q.mailbox {
            MailboxRef::Role { role: FolderRole::Drafts, .. } => true,
            MailboxRef::Folder { folder_id } => self.folder_role(folder_id)? == FolderRole::Drafts,
            _ => false,
        };
        if drafts {
            return self.list_local_drafts(q);
        }
        self.store.list_messages(q, now_ms())
    }

    fn drafts_folder_id(&self, account_id: &str) -> Option<Id> {
        self.store
            .list_folders(Some(account_id))
            .ok()?
            .into_iter()
            .find(|f| f.role == FolderRole::Drafts)
            .map(|f| f.id)
    }

    /// 本地草稿 → 列表行。id 用 `local:{draft_id}`，打开/删除/发送时据此找到 drafts 表记录。
    fn local_draft_summary(&self, draft_id: &str, row: &DraftRow, updated_at: i64) -> Result<MessageSummary> {
        let acc = self.store.get_account(&row.draft.account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        let text = row.draft.text.clone().unwrap_or_else(|| crate::sanitize::html_to_text(&row.draft.html));
        let folder_id = self.drafts_folder_id(&acc.id).unwrap_or_else(|| format!("{}:Drafts", acc.id));
        Ok(MessageSummary {
            id: format!("local:{draft_id}"),
            account_id: acc.id.clone(),
            folder_id,
            thread_id: format!("local:{draft_id}"),
            subject: row.draft.subject.clone(),
            from: Address { name: Some(acc.display_name.clone()), email: acc.email.clone() },
            to: row.draft.to.clone(),
            cc: row.draft.cc.clone(),
            date: updated_at,
            snippet: mime::snippet_of(&text),
            seen: true,
            flagged: false,
            pinned: false,
            answered: false,
            has_attachments: !row.draft.attachments.is_empty(),
            snooze_until: None,
            thread_count: 1,
        })
    }

    fn local_draft_detail(&self, draft_id: &str, row: &DraftRow) -> Result<MessageDetail> {
        let summary = self.local_draft_summary(draft_id, row, now_ms())?;
        Ok(MessageDetail {
            summary,
            reply_to: vec![],
            bcc: row.draft.bcc.clone(),
            message_id_header: Some(format!("{draft_id}@100mail.draft")),
            in_reply_to: row.draft.in_reply_to.clone(),
            references: row.draft.references.clone(),
            html: Some(row.draft.html.clone()),
            text: row.draft.text.clone(),
            has_remote_images: false,
            attachments: row
                .draft
                .attachments
                .iter()
                .enumerate()
                .map(|(i, a)| Attachment {
                    id: format!("local-att-{i}"),
                    filename: a.filename.clone(),
                    mime_type: "application/octet-stream".into(),
                    size: a.size,
                    inline: false,
                    content_id: None,
                })
                .collect(),
        })
    }

    fn list_local_drafts(&self, q: &ListQuery) -> Result<ListResult> {
        let account_id = match &q.mailbox {
            MailboxRef::Role { account_id, .. } => account_id.clone(),
            MailboxRef::Folder { folder_id } => self.store.get_folder(folder_id)?.map(|f| f.folder.account_id),
            _ => None,
        };
        let needle = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_lowercase());
        let mut items = Vec::new();
        // 只看未读对草稿没有意义：草稿一律算已读，开启时为空
        if !q.unread_only {
            for (id, row, updated) in self.store.list_drafts(account_id.as_deref())? {
                let summary = self.local_draft_summary(&id, &row, updated)?;
                if let Some(n) = &needle {
                    let recipients = row
                        .draft
                        .to
                        .iter()
                        .chain(row.draft.cc.iter())
                        .map(|a| format!("{} {}", a.name.clone().unwrap_or_default(), a.email))
                        .collect::<Vec<_>>()
                        .join(" ");
                    let hay = format!("{} {} {}", summary.subject, recipients, summary.snippet).to_lowercase();
                    if !hay.contains(n) {
                        continue;
                    }
                }
                items.push(summary);
            }
        }
        let total = items.len() as i64;
        let start = q.offset.max(0) as usize;
        let limit = q.limit.max(0) as usize;
        let slice = items.into_iter().skip(start).take(limit).collect();
        Ok(ListResult { items: slice, total })
    }

    /// 一次性迁移：旧版本的草稿都上传过服务器。切到本地草稿后，只保留服务器草稿箱里还在的那些，
    /// 其余（已删除、已发送、旧版本替换掉的残留）删掉，避免切过去后草稿列表冒出已删除的草稿。
    fn cleanup_stale_drafts(&self, account_id: Option<&str>) {
        let folders = match self.store.list_folders(account_id) {
            Ok(f) => f,
            Err(_) => return,
        };
        let draft_folders: HashSet<String> = folders.iter().filter(|f| f.role == FolderRole::Drafts).map(|f| f.id.clone()).collect();
        let rows = match self.store.list_drafts(account_id) {
            Ok(r) => r,
            Err(_) => return,
        };
        for (id, _row, _updated) in rows {
            let mid = format!("{id}@100mail.draft");
            let keep = match self.store.message_folders_by_message_id(&mid) {
                Ok(hits) => hits.iter().any(|(_, fid)| draft_folders.contains(fid)),
                // 查询失败时宁可保留，不能误删用户草稿
                Err(_) => true,
            };
            if !keep {
                tracing::info!("迁移本地草稿：服务器草稿箱已没有，删除本地残留 {id}");
                let _ = self.store.delete_draft(&id);
            }
        }
    }

    /// 打开邮件：下载正文，按设置标为已读（服务器端同步）。
    /// `local:{draft_id}` 是本地草稿：内容直接从 drafts 表取，不连服务器。
    pub async fn get_message(self: &Arc<Self>, id: &str) -> Result<MessageDetail> {
        if let Some(draft_id) = id.strip_prefix("local:") {
            if let Some(row) = self.store.get_draft(draft_id)? {
                return self.local_draft_detail(draft_id, &row);
            }
            return Err(Error::msg("草稿不存在或已删除"));
        }
        let settings = self.store.get_settings()?;
        let mut m = self.ensure_body(id).await?;
        if m.extra.partial {
            self.complete_partial(id);
        }
        if settings.mark_read_on_open && !m.summary.seen {
            self.apply_op(vec![id.to_string()], RemoteOp::Flag { flag: "\\Seen", add: true }, |m| m.summary.seen = true)?;
            m = self.store.get_message(id)?.unwrap_or(m);
        }
        let allow = settings.load_remote_images == RemoteImagePolicy::Always;
        Ok(self.to_detail(m, allow))
    }

    pub async fn get_thread(self: &Arc<Self>, thread_id: &str) -> Result<Vec<MessageDetail>> {
        if let Some(draft_id) = thread_id.strip_prefix("local:") {
            if let Some(row) = self.store.get_draft(draft_id)? {
                return Ok(vec![self.local_draft_detail(draft_id, &row)?]);
            }
            return Ok(vec![]);
        }
        let msgs = self.store.messages_in_thread(thread_id)?;
        // 阅读区也要遵守「始终显示图片」设置
        let allow = self.store.get_settings()?.load_remote_images == RemoteImagePolicy::Always;
        let mut out = Vec::new();
        for m in msgs {
            let id = m.summary.id.clone();
            let full = self.ensure_body(&id).await.unwrap_or(m);
            if full.extra.partial {
                self.complete_partial(&id);
            }
            out.push(self.to_detail(full, allow));
        }
        Ok(out)
    }

    /// 第 15 节：原始 RFC822 邮件（BODY.PEEK[]，不缓存，导出时才取；不改已读状态）。
    pub async fn get_raw_message(self: &Arc<Self>, id: &str) -> Result<Vec<u8>> {
        let m = self.store.get_message(id)?.ok_or_else(|| Error::msg("邮件不存在或已删除"))?;
        let folder = self.store.get_folder(&m.summary.folder_id)?.ok_or_else(|| Error::msg("文件夹不存在"))?;
        let acc = self.store.get_account(&m.summary.account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        let cred = self.credential(&acc).await?;
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        conn.select(&folder.folder.path).await?;
        let raw = conn.fetch_raw(m.uid).await?;
        conn.logout().await;
        Ok(raw)
    }

    /// 第 15 节：导出为字节。format = "eml"（原文）或 "html"（独立 HTML，已清洗、不带远程图片）。
    /// pdf 由前端打印存 PDF，不经过这里。
    pub async fn export_message(self: &Arc<Self>, id: &str, format: &str) -> Result<Vec<u8>> {
        match format {
            "eml" => self.get_raw_message(id).await,
            "html" => {
                let m = self.ensure_body(id).await?;
                let detail = self.to_detail(m, false);
                Ok(crate::export::build_html_document(&detail).into_bytes())
            }
            _ => Err(Error::msg("不支持的导出格式")),
        }
    }

    pub async fn load_remote_images(&self, id: &str) -> Result<String> {
        let m = self.ensure_body(id).await?;
        Ok(self.to_detail(m, true).html.unwrap_or_default())
    }

    /// 通讯录列表（最多 2000 个，按往来次数排序）。
    pub fn list_contacts(&self, query: &str) -> Result<Vec<Contact>> {
        // 自己的账号不算联系人
        let mine: HashSet<String> = self.store.list_accounts()?.into_iter().map(|a| a.email.to_lowercase()).collect();
        Ok(self.store.list_contacts(query, 2000)?.into_iter().filter(|c| !mine.contains(&c.email)).collect())
    }

    pub fn delete_contact(&self, email: &str) -> Result<()> {
        self.store.delete_contact(email)
    }

    pub fn search_contacts(&self, prefix: &str) -> Result<Vec<Address>> {
        self.store.search_contacts(prefix, 8)
    }

    /// 能读服务器通讯录的账号：已启用、用授权码登录、邮箱服务商支持 CardDAV。
    fn address_book_accounts(&self) -> Result<Vec<(Account, &'static str)>> {
        Ok(self
            .store
            .list_accounts()?
            .into_iter()
            .filter(|a| a.enabled && a.auth_type == AuthType::Password)
            .filter_map(|a| crate::carddav::dav_base_for_imap(&a.imap.host).map(|b| (a, b)))
            .collect())
    }

    /// 写信时的通讯录窗口数据（只读本地，不连网；同步用 sync_address_books）。
    pub fn address_book(&self) -> Result<AddressBook> {
        let recent = self.list_contacts("")?;
        let mut sources = vec![];
        for (a, _) in self.address_book_accounts()? {
            sources.push(AddressBookSource {
                contacts: self.store.list_server_contacts(&a.id)?,
                synced_at: self.store.get_kv(&format!("abook_sync_at:{}", a.id))?.and_then(|v| v.parse().ok()),
                error: self.store.get_kv(&format!("abook_err:{}", a.id))?.filter(|e| !e.is_empty()),
                account_id: a.id,
                account_email: a.email,
            });
        }
        Ok(AddressBook { recent, sources })
    }

    /// 从邮箱服务器读通讯录（CardDAV）存到本地。`force` 为 false 时 6 小时内同步过的账号跳过。
    /// 单个账号失败不影响其他账号，失败原因记下来在通讯录窗口里显示。返回实际同步了几个账号。
    pub async fn sync_address_books(&self, force: bool) -> Result<usize> {
        const FRESH_MS: i64 = 6 * 3600 * 1000;
        let mut n = 0;
        for (a, base) in self.address_book_accounts()? {
            let at_key = format!("abook_sync_at:{}", a.id);
            let err_key = format!("abook_err:{}", a.id);
            let last: i64 = self.store.get_kv(&at_key)?.and_then(|v| v.parse().ok()).unwrap_or(0);
            if !force && now_ms() - last < FRESH_MS {
                continue;
            }
            let res = match self.password(&a.id) {
                Ok(pw) => crate::carddav::fetch_contacts(base, &a.username, &pw).await,
                Err(e) => Err(e),
            };
            match res {
                Ok(list) => {
                    self.store.replace_server_contacts(&a.id, &list)?;
                    self.store.set_kv(&at_key, &now_ms().to_string())?;
                    self.store.set_kv(&err_key, "")?;
                    tracing::info!(account = %a.email, count = list.len(), "通讯录同步完成");
                    n += 1;
                }
                Err(e) => {
                    tracing::warn!(account = %a.email, error = %e, "通讯录同步失败");
                    self.store.set_kv(&err_key, &e.to_string())?;
                }
            }
        }
        Ok(n)
    }

    pub fn get_settings(&self) -> Result<Settings> {
        self.store.get_settings()
    }

    pub fn set_settings(&self, s: Settings) -> Result<Settings> {
        self.store.set_settings(&s)?;
        Ok(s)
    }

    /// 是否保存过设置（菜单/界面语言首次启动时用系统语言）。
    pub fn settings_saved(&self) -> Result<bool> {
        self.store.settings_saved()
    }

    /// 附件元数据（文件名、类型、大小），不触发正文下载。
    pub fn attachment_info(&self, message_id: &str, attachment_id: &str) -> Result<Attachment> {
        let m = self.store.get_message(message_id)?.ok_or_else(|| Error::msg("邮件不存在"))?;
        m.extra.attachments.into_iter().find(|a| a.id == attachment_id).ok_or_else(|| Error::msg("附件不存在"))
    }

    /// 附件的本地缓存路径（需先打开过邮件）。
    pub fn attachment_path(&self, message_id: &str, attachment_id: &str) -> Result<PathBuf> {
        let m = self.store.get_message(message_id)?.ok_or_else(|| Error::msg("邮件不存在"))?;
        if !m.extra.attachments.iter().any(|a| a.id == attachment_id) {
            return Err(Error::msg("附件不存在"));
        }
        let p = self.cache_dir.join(cache_key(message_id)).join(attachment_id);
        if !p.exists() {
            return Err(Error::msg("附件缓存缺失，请重新打开邮件后再试"));
        }
        Ok(p)
    }

    pub fn save_attachment(&self, message_id: &str, attachment_id: &str, dest: &Path) -> Result<()> {
        let src = self.attachment_path(message_id, attachment_id)?;
        std::fs::copy(src, dest)?;
        Ok(())
    }

    // ================= 本地操作 + 乐观更新 =================

    /// 先改本地并返回，远程操作在后台执行；失败则只回滚没成功的邮件并发 op-failed。
    fn apply_op(self: &Arc<Self>, ids: Vec<String>, op: RemoteOp, local: impl Fn(&mut StoredMessage)) -> Result<()> {
        self.apply_op_with(ids, op, local, None)
    }

    /// 同 apply_op；on_done 在远程操作结束时收到成功的邮件 id（只对第一个涉及的账号生效，调用方保证每次只涉及一个账号）。
    fn apply_op_with(
        self: &Arc<Self>,
        ids: Vec<String>,
        op: RemoteOp,
        local: impl Fn(&mut StoredMessage),
        on_done: Option<DoneFn>,
    ) -> Result<()> {
        let removes = matches!(op, RemoteOp::Move { .. } | RemoteOp::Expunge);
        // 必须在写本地库之前登记，否则正在进行的同步可能在两者之间写回旧值
        self.track_flags(&ids, &op);
        let mut snapshots: Vec<StoredMessage> = Vec::new();
        let mut changed: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut remove_ids: Vec<String> = Vec::new();
        for id in &ids {
            if let Some(mut m) = self.store.get_message(id)? {
                snapshots.push(m.clone());
                changed.entry(m.summary.account_id.clone()).or_default().push(m.summary.folder_id.clone());
                if removes {
                    remove_ids.push(id.clone());
                } else {
                    local(&mut m);
                    self.store.upsert_message(&m)?;
                }
            }
        }
        // 移动/删除：先把待执行的远程操作写入库（退出或崩溃后启动时重放），再删除本地行
        let pending = if removes { self.persist_pending(&op, &snapshots)? } else { BTreeMap::new() };
        if removes {
            if let Err(e) = self.store.delete_messages(&remove_ids) {
                for job_id in pending.values() {
                    let _ = self.store.delete_pending_job(job_id);
                }
                return Err(e);
            }
        }
        for (acc, mut folders) in changed.clone() {
            folders.sort();
            folders.dedup();
            self.sink.emit(Event::Changed(ChangedEvent { account_id: acc, folder_ids: folders }));
        }
        self.enqueue_by_account(snapshots, op, &changed, on_done, &pending);
        Ok(())
    }

    /// 远程移动/删除的待执行记录：每个账号一条 job，返回 账号 → job_id。
    fn persist_pending(&self, op: &RemoteOp, snaps: &[StoredMessage]) -> Result<BTreeMap<String, String>> {
        let code = encode_op(op).ok_or_else(|| Error::msg("这个远程操作不需要持久化"))?;
        let mut per_acc: BTreeMap<String, Vec<StoredMessage>> = BTreeMap::new();
        for s in snaps {
            per_acc.entry(s.summary.account_id.clone()).or_default().push(s.clone());
        }
        let mut jobs: BTreeMap<String, String> = BTreeMap::new();
        for (acc, rows) in per_acc {
            let job_id = uuid::Uuid::new_v4().to_string();
            if let Err(e) = self.store.put_pending_job(&job_id, &acc, &code, &rows, now_ms()) {
                for j in jobs.values() {
                    let _ = self.store.delete_pending_job(j);
                }
                return Err(e);
            }
            jobs.insert(acc, job_id);
        }
        Ok(jobs)
    }

    /// 启动时重放上次退出前没有完成的远程移动/删除。这些邮件的本地行已经删了，不重放的话服务器上的邮件会从应用里消失。
    fn resume_pending(self: &Arc<Self>) {
        for PendingJob { job_id, account_id, op, rows } in self.store.list_pending_jobs().unwrap_or_default() {
            let account_exists = matches!(self.store.get_account(&account_id), Ok(Some(_)));
            let Some(op) = decode_op(&op).filter(|_| account_exists) else {
                let _ = self.store.delete_pending_job(&job_id);
                continue;
            };
            let mut changed = BTreeMap::new();
            changed.insert(account_id.clone(), rows.iter().map(|r| r.summary.folder_id.clone()).collect());
            self.enqueue_remote(
                &account_id,
                RemoteJob { snaps: rows, op, changed, on_done: None, pending_id: Some(job_id), barrier: None },
            );
        }
    }

    /// 等这个账号队列里已经排队的远程操作全部执行完（撤销前使用）。
    pub(crate) async fn wait_remote_idle(&self, account_id: &str) {
        let tx = self.remote_queues.lock().unwrap().get(account_id).cloned();
        let Some(tx) = tx else { return };
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        let job = RemoteJob {
            snaps: Vec::new(),
            op: RemoteOp::Expunge,
            changed: BTreeMap::new(),
            on_done: None,
            pending_id: None,
            barrier: Some(done_tx),
        };
        if tx.send(job).is_ok() {
            let _ = done_rx.await;
        }
    }

    /// 按账号把操作放进对应的队列（同一账号严格按提交顺序执行）。
    fn track_flags(&self, ids: &[String], op: &RemoteOp) {
        let RemoteOp::Flag { flag, add } = op else { return };
        let mut local = self.local_flags.lock().unwrap();
        local.retain(|_, f| f.done_at.map_or(true, |t| t.elapsed().as_secs() < 600));
        for id in ids {
            // 与 enqueue 的快照一致：库里没有的邮件不会提交，也就不登记
            if !matches!(self.store.get_message(id), Ok(Some(_))) {
                continue;
            }
            let f = local.entry((id.clone(), *flag)).or_insert(LocalFlag { value: *add, inflight: 0, done_at: None });
            f.value = *add;
            f.inflight += 1;
            f.done_at = None;
        }
    }

    /// 远程标记结束：成功的记下完成时间；失败的撤掉登记，让同步以服务器为准。
    fn settle_flags(&self, snaps: &[StoredMessage], op: &RemoteOp, done: &HashSet<String>) {
        let RemoteOp::Flag { flag, .. } = op else { return };
        let mut local = self.local_flags.lock().unwrap();
        for s in snaps {
            let key = (s.summary.id.clone(), *flag);
            let Some(f) = local.get_mut(&key) else { continue };
            f.inflight = f.inflight.saturating_sub(1);
            if f.inflight > 0 {
                continue;
            }
            if done.contains(&s.summary.id) {
                f.done_at = Some(Instant::now());
            } else {
                local.remove(&key);
            }
        }
    }

    fn enqueue_by_account(
        self: &Arc<Self>,
        snapshots: Vec<StoredMessage>,
        op: RemoteOp,
        changed: &BTreeMap<String, Vec<String>>,
        mut on_done: Option<DoneFn>,
        pending: &BTreeMap<String, String>,
    ) {
        let mut per_acc: BTreeMap<String, Vec<StoredMessage>> = BTreeMap::new();
        for s in snapshots {
            per_acc.entry(s.summary.account_id.clone()).or_default().push(s);
        }
        for (acc, snaps) in per_acc {
            let mut sub = BTreeMap::new();
            if let Some(f) = changed.get(&acc) {
                sub.insert(acc.clone(), f.clone());
            }
            let pending_id = pending.get(&acc).cloned();
            self.enqueue_remote(&acc, RemoteJob { snaps, op: op.clone(), changed: sub, on_done: on_done.take(), pending_id, barrier: None });
        }
    }

    fn enqueue_remote(self: &Arc<Self>, account_id: &str, job: RemoteJob) {
        let mut queues = self.remote_queues.lock().unwrap();
        let tx = queues.entry(account_id.to_string()).or_insert_with(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<RemoteJob>();
            let me = self.clone();
            tokio::spawn(async move {
                while let Some(job) = rx.recv().await {
                    me.finish_remote(job).await;
                }
            });
            tx
        });
        let _ = tx.send(job);
    }

    /// 后台执行远程操作。失败时只回滚没有成功、且之后没有新的本地修改的邮件；已经成功的移动/删除保持不变。
    async fn finish_remote(&self, mut job: RemoteJob) {
        if let Some(barrier) = job.barrier.take() {
            let _ = barrier.send(());
            return;
        }
        let (done, gone, res) = self.run_remote(&job.snaps, &job.op).await;
        if let Some(cb) = job.on_done.take() {
            cb(done.clone());
        }
        self.settle_flags(&job.snaps, &job.op, &done);
        if let Err(e) = res {
            for s in &job.snaps {
                // 服务器上已经没有的邮件不回滚：本地行保持删除，同步会把它们从列表里清掉
                if !done.contains(&s.summary.id) && !gone.contains(&s.summary.id) && self.should_roll_back(s, &job.op) {
                    let _ = self.store.upsert_message(s);
                }
            }
            self.sink.emit(Event::OpFailed(OpFailedEvent { message: e.to_string() }));
            for (acc, folders) in job.changed {
                let mut f = folders;
                f.sort();
                f.dedup();
                self.sink.emit(Event::Changed(ChangedEvent { account_id: acc.clone(), folder_ids: f }));
                self.sync_now(Some(&acc));
            }
        }
        // 成功的已经在服务器上完成；失败的上面已经回滚到本地。两种情况都不再需要待执行记录。
        if let Some(id) = job.pending_id.take() {
            let _ = self.store.delete_pending_job(&id);
        }
    }

    /// 回滚前确认本地状态仍是这次操作写入的值：若用户之后又做了新的修改，回滚会覆盖新状态，因此跳过。
    fn should_roll_back(&self, snap: &StoredMessage, op: &RemoteOp) -> bool {
        match self.store.get_message(&snap.summary.id) {
            Ok(Some(cur)) => match op {
                RemoteOp::Flag { flag, add } => {
                    let now = match *flag {
                        "\\Seen" => cur.summary.seen,
                        "\\Flagged" => cur.summary.flagged,
                        "\\Answered" => cur.summary.answered,
                        _ => *add,
                    };
                    now == *add
                }
                _ => false,
            },
            // 移动/删除：本地行已被删除，回滚时才恢复
            Ok(None) => matches!(op, RemoteOp::Move { .. } | RemoteOp::Expunge),
            Err(_) => false,
        }
    }

    /// 返回 (成功的邮件 id 集合, 服务器上已不存在的邮件 id 集合, 第一个错误)。一个账号失败不影响其他账号。
    async fn run_remote(&self, snaps: &[StoredMessage], op: &RemoteOp) -> (HashSet<String>, HashSet<String>, Result<()>) {
        let mut done = HashSet::new();
        let mut gone = HashSet::new();
        let mut by_account: BTreeMap<String, BTreeMap<String, Vec<&StoredMessage>>> = BTreeMap::new();
        for s in snaps {
            by_account
                .entry(s.summary.account_id.clone())
                .or_default()
                .entry(s.summary.folder_id.clone())
                .or_default()
                .push(s);
        }
        let mut first_err: Option<Error> = None;
        for (acc_id, folders) in by_account {
            if let Err(e) = self.run_remote_account(&acc_id, folders, op, &mut done, &mut gone).await {
                first_err.get_or_insert(e);
            }
        }
        (done, gone, match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        })
    }

    async fn run_remote_account(
        &self,
        acc_id: &str,
        folders: BTreeMap<String, Vec<&StoredMessage>>,
        op: &RemoteOp,
        done: &mut HashSet<String>,
        gone: &mut HashSet<String>,
    ) -> Result<()> {
        let acc = self.store.get_account(acc_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        let cred = self.credential(&acc).await?;
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        let res = self.run_remote_folders(&mut conn, acc_id, folders, op, done, gone).await;
        conn.logout().await;
        self.sync_now(Some(acc_id));
        res
    }

    async fn run_remote_folders(
        &self,
        conn: &mut ImapConn,
        acc_id: &str,
        folders: BTreeMap<String, Vec<&StoredMessage>>,
        op: &RemoteOp,
        done: &mut HashSet<String>,
        gone: &mut HashSet<String>,
    ) -> Result<()> {
        for (fid, msgs) in folders {
            // 本地「已发送占位」的 UID 是本地伪造的，服务器上没有这封：不发给服务器（否则整批报 Mails not exist），
            // 本地记录已按操作处理，不回滚；真实副本同步回来后由同步接替
            let (local, msgs): (Vec<&StoredMessage>, Vec<&StoredMessage>) = msgs.into_iter().partition(|m| is_local_sent_uid(m.uid));
            gone.extend(local.iter().map(|m| m.summary.id.clone()));
            if msgs.is_empty() {
                continue;
            }
            let path = self.store.get_folder(&fid)?.map(|f| f.folder.path).unwrap_or_else(|| "INBOX".into());
            let uids: Vec<u32> = msgs.iter().map(|m| m.uid).collect();
            conn.select(&path).await?;
            match op {
                RemoteOp::Flag { flag, add } => {
                    conn.store_flag(&uids, flag, *add).await?;
                    done.extend(msgs.iter().map(|m| m.summary.id.clone()));
                }
                RemoteOp::Move { target } => {
                    let dest = self.resolve_target(conn, acc_id, target).await?;
                    if dest == path {
                        done.extend(msgs.iter().map(|m| m.summary.id.clone()));
                    } else {
                        // 分批移动：每批成功后立即记入 done，失败时只回滚没有成功的那部分
                        for chunk in msgs.chunks(MOVE_BATCH) {
                            let batch: Vec<u32> = chunk.iter().map(|m| m.uid).collect();
                            match conn.move_uids(&batch, &dest).await {
                                Ok(()) => done.extend(chunk.iter().map(|m| m.summary.id.clone())),
                                Err(e) if is_remote_gone(&e) => {
                                    // 批里有服务器上已经没有的邮件（别的客户端删了/移走了，本地还没同步）：整批被拒，
                                    // 逐封移动；没有的记为已经没了，其余照常移走
                                    for m in chunk {
                                        match conn.move_uids(&[m.uid], &dest).await {
                                            Ok(()) => {
                                                done.insert(m.summary.id.clone());
                                            }
                                            Err(e) if is_remote_gone(&e) => {
                                                gone.insert(m.summary.id.clone());
                                            }
                                            Err(e) => return Err(e),
                                        }
                                    }
                                }
                                Err(e) => return Err(e),
                            }
                        }
                    }
                }
                RemoteOp::Expunge => {
                    conn.store_flag(&uids, "\\Deleted", true).await?;
                    conn.expunge_uids(&uids).await?;
                    done.extend(msgs.iter().map(|m| m.summary.id.clone()));
                }
            }
        }
        Ok(())
    }

    /// 解析移动目标：按账号分别解析（不同账号的文件夹名可能不同）。
    /// 角色文件夹不存在时在服务器创建默认名并订阅，使网页端和手机端也能看到。
    async fn resolve_target(&self, conn: &mut ImapConn, acc_id: &str, t: &Target) -> Result<String> {
        match t {
            Target::Path(p) => Ok(p.clone()),
            Target::Role { roles, fallback } => {
                let folders = self.store.list_folders(Some(acc_id))?;
                for r in roles.iter() {
                    if let Some(f) = folders.iter().find(|f| f.role == *r) {
                        return Ok(f.path.clone());
                    }
                }
                if let Err(e) = conn.create(fallback).await {
                    // 已存在时服务器会报错，这是正常情况
                    tracing::debug!("CREATE {fallback}：{e}");
                }
                let _ = conn.subscribe(fallback).await;
                Ok(fallback.to_string())
            }
        }
    }

    /// 按角色找路径：归档优先 Archive，其次 All。
    fn role_folder_path(&self, account_id: &str, roles: &[FolderRole]) -> Result<Option<String>> {
        let folders = self.store.list_folders(Some(account_id))?;
        for r in roles {
            if let Some(f) = folders.iter().find(|f| f.role == *r) {
                return Ok(Some(f.path.clone()));
            }
        }
        Ok(None)
    }

    /// 按账号分组（统一收件箱可能混选多个账号的邮件，各账号的目标文件夹不同）。
    fn group_by_account(&self, ids: &[String]) -> Result<BTreeMap<String, Vec<String>>> {
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for id in ids {
            if let Some(m) = self.store.get_message(id)? {
                out.entry(m.summary.account_id.clone()).or_default().push(id.clone());
            }
        }
        if out.is_empty() {
            return Err(Error::msg("没有选中邮件"));
        }
        Ok(out)
    }

    pub fn set_seen(self: &Arc<Self>, ids: Vec<String>, seen: bool) -> Result<()> {
        self.apply_op(ids, RemoteOp::Flag { flag: "\\Seen", add: seen }, move |m| m.summary.seen = seen)
    }

    /// 「全部设为已读」：当前视图（文件夹 / 统一收件箱 / 归档等，可带搜索）里的未读邮件全部标为已读。
    /// 本地立即生效，不受列表分页限制；服务器按账号、文件夹各发一条 UID STORE。返回标记的数量。
    pub fn mark_all_read(self: &Arc<Self>, mailbox: MailboxRef, search: Option<String>) -> Result<usize> {
        let q = ListQuery { mailbox, search, unread_only: false, offset: 0, limit: i64::MAX, threaded: false };
        let ids = self.store.unseen_message_ids_matching(&q, now_ms())?;
        if ids.is_empty() {
            return Ok(0);
        }
        let n = ids.len();
        self.set_seen(ids, true)?;
        Ok(n)
    }

    pub fn set_flagged(self: &Arc<Self>, ids: Vec<String>, flagged: bool) -> Result<()> {
        self.apply_op(ids, RemoteOp::Flag { flag: "\\Flagged", add: flagged }, move |m| m.summary.flagged = flagged)
    }

    /// 置顶只是本地标记，不同步服务器。
    pub fn set_pinned(self: &Arc<Self>, ids: Vec<String>, pinned: bool) -> Result<()> {
        for id in ids {
            if let Some(mut m) = self.store.get_message(&id)? {
                m.summary.pinned = pinned;
                self.store.upsert_message(&m)?;
                self.sink.emit(Event::Changed(ChangedEvent { account_id: m.summary.account_id.clone(), folder_ids: vec![m.summary.folder_id.clone()] }));
            }
        }
        Ok(())
    }

    pub fn move_messages(self: &Arc<Self>, ids: Vec<String>, folder_id: &str) -> Result<()> {
        let folder = self.store.get_folder(folder_id)?.ok_or_else(|| Error::msg("目标文件夹不存在"))?;
        for acc in self.group_by_account(&ids)?.into_keys() {
            if acc != folder.folder.account_id {
                return Err(Error::msg("不能把其他账号的邮件移动到这个文件夹"));
            }
        }
        self.apply_op(ids, RemoteOp::Move { target: Target::Path(folder.folder.path) }, |_| {})
    }

    /// 按角色移动：每个账号分别解析目标文件夹。
    fn move_by_role(self: &Arc<Self>, ids: Vec<String>, roles: &'static [FolderRole], fallback: &'static str) -> Result<()> {
        for (_acc, group) in self.group_by_account(&ids)? {
            self.apply_op(group, RemoteOp::Move { target: Target::Role { roles, fallback } }, |_| {})?;
        }
        Ok(())
    }

    /// 归档（第二轮）：移出收件箱，表示「处理完了」。目标文件夹按账号查找，找不到则在服务器创建「归档」。
    /// 返回撤销 token（60 秒内可用 `undo_move` 移回）；没有邮件被移动时 undo_token 为 None。
    pub async fn archive(self: &Arc<Self>, ids: Vec<String>) -> Result<MoveResult> {
        let token = uuid::Uuid::new_v4().to_string();
        let mut rows: Vec<UndoRow> = Vec::new();
        let mut plans: Vec<(Vec<String>, String)> = Vec::new();
        let mut accounts: BTreeSet<String> = BTreeSet::new();
        for (acc_id, group) in self.group_by_account(&ids)? {
            let acc = self.store.get_account(&acc_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
            let dest = self.ensure_archive_folder(&acc).await?;
            let dest_fid = folder_id_of(&acc_id, &dest);
            let mut movable = Vec::new();
            for id in group {
                let Some(m) = self.store.get_message(&id)? else { continue };
                if m.summary.folder_id == dest_fid {
                    continue; // 已经在归档里
                }
                if is_local_sent_uid(m.uid) {
                    continue; // 本地「已发送占位」服务器上没有这封，不能移动；等真实副本同步回来再归档
                }
                rows.push(UndoRow {
                    message_id: id.clone(),
                    account_id: acc_id.clone(),
                    from_folder_id: m.summary.folder_id.clone(),
                    dest_folder_id: dest_fid.clone(),
                    message_id_header: m.extra.message_id_header.clone(),
                });
                movable.push(id);
            }
            accounts.insert(acc_id.clone());
            if !movable.is_empty() {
                plans.push((movable, dest));
            }
        }
        if rows.is_empty() {
            return Ok(MoveResult { undo_token: None, moved: 0 });
        }
        self.store.put_undo_moves(&token, &rows, now_ms())?;
        Ok(self.run_archive_moves(&token, rows, plans, &accounts).await)
    }

    /// 把归档的远程移动放进后台队列，等它们做完，只按真正移动成功的邮件数返回。
    /// 后台移动失败时会发 op-failed（前端提示原因），这里不能报成功，否则会出现
    /// 「已归档 N 封」和报错同时显示。失败的邮件从撤销记录里删掉，撤销时不再找它们。
    async fn run_archive_moves(
        self: &Arc<Self>,
        token: &str,
        rows: Vec<UndoRow>,
        plans: Vec<(Vec<String>, String)>,
        accounts: &BTreeSet<String>,
    ) -> MoveResult {
        let done: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        for (ids, dest) in plans {
            let d = done.clone();
            let on_done: DoneFn = Box::new(move |dones| {
                d.lock().unwrap_or_else(|p| p.into_inner()).extend(dones);
            });
            if let Err(e) = self.apply_op_with(ids, RemoteOp::Move { target: Target::Path(dest) }, |_| {}, Some(on_done)) {
                tracing::warn!("归档移动入队失败：{e}");
            }
        }
        for acc in accounts {
            self.wait_remote_idle(acc).await;
        }
        let done = done.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let failed: Vec<String> = rows.iter().map(|r| r.message_id.clone()).filter(|id| !done.contains(id)).collect();
        if !failed.is_empty() {
            if let Err(e) = self.store.delete_undo_rows(token, &failed) {
                tracing::warn!("清理失败的撤销记录出错：{e}");
            }
        }
        let moved = rows.len() as i64 - failed.len() as i64;
        if moved == 0 {
            let _ = self.store.delete_undo_moves(token);
            return MoveResult { undo_token: None, moved: 0 };
        }
        MoveResult { undo_token: Some(token.to_string()), moved }
    }

    /// 按日期批量归档的统计（第三轮）：列表视图 + 日期范围，不分页。
    pub fn count_by_date(&self, mailbox: &MailboxRef, range: &DateRange) -> Result<DateCount> {
        check_date_range(range)?;
        self.store.count_by_date(mailbox, range, &self.local_archive_folder_ids()?)
    }

    /// 每个账号本地已知的归档目标文件夹 id（顺序与 `ensure_archive_folder` 的本地查找一致：\Archive 优先，其次 \All）。
    /// 已经在这些文件夹里的邮件不参与按日期归档，统计和归档都要排除，两边的范围才一致。
    fn local_archive_folder_ids(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for acc in self.store.list_accounts()? {
            let local = self.store.list_folders(Some(&acc.id))?;
            let dest = local
                .iter()
                .find(|f| f.role == FolderRole::Archive)
                .or_else(|| local.iter().find(|f| f.role == FolderRole::All));
            if let Some(f) = dest {
                out.push(f.id.clone());
            }
        }
        Ok(out)
    }

    /// 按日期批量归档（第三轮）：范围与 `count_by_date` 一致，不受分页限制。
    /// 按账号分组；每个账号的目标文件夹解析与 `archive` 相同。一个 token 覆盖全部邮件。
    /// 某账号找不到/创建不了归档文件夹时跳过该账号（发 op-failed），其余账号照常归档；全部失败则返回该错误。
    /// 远程移动按批进行，失败只回滚没有成功的那一批（见 `run_remote_folders`）。
    pub async fn archive_by_date(self: &Arc<Self>, mailbox: &MailboxRef, range: &DateRange) -> Result<MoveResult> {
        check_date_range(range)?;
        let excluded = self.local_archive_folder_ids()?;
        let mut by_acc: BTreeMap<String, Vec<StoredMessage>> = BTreeMap::new();
        for m in self.store.messages_by_date(mailbox, range, &excluded)? {
            by_acc.entry(m.summary.account_id.clone()).or_default().push(m);
        }
        let mut rows: Vec<UndoRow> = Vec::new();
        let mut plans: Vec<(Vec<String>, String)> = Vec::new();
        let mut accounts: BTreeSet<String> = BTreeSet::new();
        let mut first_err: Option<Error> = None;
        for (acc_id, msgs) in by_acc {
            let acc = match self.store.get_account(&acc_id)? {
                Some(a) => a,
                None => continue,
            };
            let dest = match self.ensure_archive_folder(&acc).await {
                Ok(d) => d,
                Err(e) => {
                    self.sink.emit(Event::OpFailed(OpFailedEvent { message: e.to_string() }));
                    first_err.get_or_insert(e);
                    continue;
                }
            };
            let dest_fid = folder_id_of(&acc_id, &dest);
            let mut ids = Vec::new();
            for m in msgs {
                if m.summary.folder_id == dest_fid {
                    continue; // 已经在归档里
                }
                rows.push(UndoRow {
                    message_id: m.summary.id.clone(),
                    account_id: acc_id.clone(),
                    from_folder_id: m.summary.folder_id.clone(),
                    dest_folder_id: dest_fid.clone(),
                    message_id_header: m.extra.message_id_header.clone(),
                });
                ids.push(m.summary.id.clone());
            }
            if !ids.is_empty() {
                accounts.insert(acc_id.clone());
                plans.push((ids, dest));
            }
        }
        if rows.is_empty() {
            return match first_err {
                Some(e) => Err(e),
                None => Ok(MoveResult { undo_token: None, moved: 0 }),
            };
        }
        let token = uuid::Uuid::new_v4().to_string();
        self.store.put_undo_moves(&token, &rows, now_ms())?;
        Ok(self.run_archive_moves(&token, rows, plans, &accounts).await)
    }

    /// 找归档目标文件夹：本地记录的 \Archive/「归档」→ \All（Gmail，归档即移出收件箱）→ 服务器上已有的同类文件夹 → 创建「归档」并订阅。
    ///
    /// 本地记录每次都要拿服务器核对：QQ 关闭「收取我的文件夹」时 CREATE 会假装成功，
    /// 记下的路径在下一条连接上就选不中，不核对会一直拿着一个用不了的路径去移邮件。
    /// 有些服务器上有「归档」，但 LIST 不返回它，直接 CREATE 会被拒绝（ALREADYEXISTS），
    /// 所以先按名字 SELECT 探测：顶部名字不行就试不可选父文件夹下的完整路径（QQ「其他文件夹/已归档」）；
    /// 能选中就说明文件夹在服务器上、邮件移得进去。服务器明确把用户文件夹藏起来时（HasChildren
    /// 但一个子文件夹都不返回）直接报可操作的原因，不再创建。否则再依次创建「归档」「Archive」和备用名。
    async fn ensure_archive_folder(&self, acc: &Account) -> Result<String> {
        let local = self.store.list_folders(Some(&acc.id))?;
        // 本地记录过的归档文件夹（\Archive 优先，其次 \All），下面要拿服务器核对一遍。
        let local_paths: Vec<String> = {
            let mut out: Vec<String> = Vec::new();
            for role in [FolderRole::Archive, FolderRole::All] {
                if let Some(f) = local.iter().find(|f| f.role == role) {
                    if !out.contains(&f.path) {
                        out.push(f.path.clone());
                    }
                }
            }
            out
        };
        // 本地列表可能还没同步过，本地记录也可能过期：先连服务器。
        let cred = self.credential(acc).await?;
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        let remote = match conn.list_folders().await {
            Ok(v) => v,
            Err(e) => {
                conn.logout().await;
                return Err(e);
            }
        };
        for f in &remote {
            tracing::debug!("[{}] 服务器文件夹 {}（{}）：{:?}，可选 {}", acc.email, f.name, f.path, f.role, f.selectable);
        }
        // 本地记录且 LIST 里还在的：直接用（服务器上看得见，移动一定找得到）。
        for path in &local_paths {
            if remote.iter().any(|f| f.path == *path && f.selectable) {
                conn.logout().await;
                return Ok(path.clone());
            }
        }
        // LIST 里的归档文件夹优先：QQ 开启「收取我的文件夹」后，「其他文件夹/已归档」会出现在这里，
        // 用它比用隐藏路径可靠（隐藏路径有的服务器 SELECT 得到、MOVE 却报文件夹不存在）。
        if let Some(path) = pick_archive_folder(&remote) {
            conn.logout().await;
            return Ok(path);
        }
        // 本地记录但 LIST 看不见的（服务器隐藏用户文件夹）：SELECT 一下确认。
        // 选不中就说明记录过期（QQ 关闭「收取我的文件夹」时 CREATE 会假装成功，记下的路径下一条连接就失效），
        // 清掉它重新找，不能拿着一个用不了的路径去移动邮件。
        let mut stale: Vec<String> = Vec::new();
        for path in &local_paths {
            if remote.iter().any(|f| f.path == *path) {
                stale.push(path.clone()); // LIST 里在但不可选：不能用
                continue;
            }
            match conn.select(path).await {
                Ok(_) => {
                    conn.logout().await;
                    return Ok(path.clone());
                }
                Err(e) if is_connection_error(&e) => {
                    conn.logout().await;
                    return Err(e);
                }
                Err(e) => {
                    tracing::warn!("[{}] 本地记录的归档文件夹 {path} 在服务器上已不可用（{e}），重新查找", acc.email);
                    stale.push(path.clone());
                }
            }
        }
        if !stale.is_empty() {
            let keep: Vec<String> = local.iter().filter(|f| !stale.contains(&f.path)).map(|f| f.path.clone()).collect();
            if let Err(e) = self.store.retain_folders(&acc.id, &keep) {
                tracing::warn!("[{}] 清理过期的归档文件夹记录失败：{e}", acc.email);
            }
        }
        // LIST 没给出可用的归档文件夹：先探测服务器上是否已有同名文件夹（对 LIST 不可见或标了 \Noselect）。
        // 除了顶部的「归档」「Archive」，也探测不可选父文件夹下的子文件夹（QQ「其他文件夹/归档」）。
        for path in archive_probe_paths(&remote) {
            match conn.select(&path).await {
                Ok(_) => {
                    conn.logout().await;
                    tracing::info!("[{}] 使用服务器已有文件夹 {path} 归档（LIST 里不可见或不可选）", acc.email);
                    // 探测到的文件夹不在 LIST 里，同步不会自动建；记到本地，下次直接命中，侧栏也能看到。
                    if let Err(e) = self.record_archive_folder(acc, &path, "归档") {
                        tracing::warn!("[{}] 记录归档文件夹 {path} 失败：{e}", acc.email);
                    }
                    return Ok(path);
                }
                Err(e) if is_connection_error(&e) => {
                    conn.logout().await;
                    return Err(e);
                }
                Err(e) => tracing::debug!("[{}] 探测 {path}：{e}", acc.email),
            }
        }
        // 服务器把用户文件夹藏起来了（QQ 关闭「收取我的文件夹」/ 文件夹区域加锁）：
        // 这时的 CREATE 会假装成功，下一条连接就选不中，移动也会报「文件夹不存在」。
        // 不再创建文件夹（会留下一堆没用的空文件夹），直接告诉用户去网页版打开开关。
        if let Some(parent) = remote.iter().find(|f| hides_children(f, &remote)) {
            conn.logout().await;
            return Err(Error::msg(format!(
                "归档失败：{} 的服务器不允许客户端使用自定义文件夹（「{}」下面还有文件夹，但服务器不提供给客户端）。QQ 邮箱请在网页版 设置 → 账号 → 收取选项 里勾选「收取我的文件夹」；如果给文件夹区域加过锁，也要先在网页版解锁，然后重试",
                acc.email, parent.name
            )));
        }
        // 没有可用的已有文件夹：依次创建「归档」「Archive」和更独特的备用名。
        // 创建成功也要确认能选中，才算能用；创建失败时继续试下一个名字。
        let mut create_candidates: Vec<(String, &str)> = vec![
            (ARCHIVE_FOLDER_PATH.into(), "归档"),
            (ARCHIVE_FOLDER_FALLBACK.into(), "归档"),
            // 100mail归档：前两个名字都被隐藏文件夹占用时用
            (ARCHIVE_FOLDER_UNIQUE.into(), "归档"),
            ("100mail-Archive".into(), "归档"),
        ];
        for parent in remote.iter().filter(|f| !f.selectable) {
            let base = parent.path.trim_end_matches('/');
            if base.is_empty() {
                continue;
            }
            for name in [ARCHIVE_FOLDER_PATH, ARCHIVE_FOLDER_FALLBACK] {
                let p = format!("{base}/{name}");
                if !create_candidates.iter().any(|(x, _)| x == &p) {
                    create_candidates.push((p, "归档"));
                }
            }
        }
        let mut last_err: Option<Error> = None;
        let mut collided = false;
        for (path, name) in create_candidates {
            match create_and_select(&mut conn, &path).await {
                Ok(()) => {
                    let _ = conn.subscribe(&path).await;
                    conn.logout().await;
                    self.record_archive_folder(acc, &path, name)?;
                    return Ok(path);
                }
                Err(e) if is_connection_error(&e) => {
                    conn.logout().await;
                    return Err(e);
                }
                Err(e) => {
                    tracing::debug!("[{}] 创建 {path}：{e}", acc.email);
                    collided |= already_exists_error(&e);
                    last_err = Some(e);
                }
            }
        }
        conn.logout().await;
        let e = last_err.map(|e| e.to_string()).unwrap_or_else(|| "没有可用的名字".into());
        let hint = if collided {
            "服务器上可能有一个对 IMAP 不可见的同名「归档」文件夹。QQ 邮箱可在网页版 设置 → 账号 → 收取选项 中勾选「收取我的文件夹」后重试。"
        } else {
            ""
        };
        Err(Error::msg(format!("归档失败：没有找到归档文件夹，在服务器上创建归档文件夹也失败了：{e}{hint}")))
    }

    /// 记下归档文件夹，前端侧栏能立即看到；服务器 LIST 看不见它时同步也会保留（见 `sync_account`）。
    fn record_archive_folder(&self, acc: &Account, path: &str, name: &str) -> Result<()> {
        if self.store.folder_by_path(&acc.id, path)?.is_some() {
            return Ok(());
        }
        let id = folder_id_of(&acc.id, path);
        self.store.put_folder(&FolderRow {
            folder: Folder {
                id: id.clone(),
                account_id: acc.id.clone(),
                name: name.into(),
                path: path.into(),
                role: FolderRole::Archive,
                unread: 0,
                total: 0,
            },
            uidvalidity: None,
            last_uid: 0,
        })?;
        self.sink.emit(Event::Changed(ChangedEvent {
            account_id: acc.id.clone(),
            folder_ids: vec![id],
        }));
        Ok(())
    }

    /// 撤销归档：按 token 把邮件从归档移回原文件夹。超过 60 秒或 token 不存在则报错。
    /// 邮件在归档里的 UID 已变，所以按 Message-ID 在服务器上查找。
    pub async fn undo_move(self: &Arc<Self>, token: &str) -> Result<()> {
        let rows = self.store.get_undo_moves(token, now_ms())?;
        if rows.is_empty() {
            return Err(Error::msg("撤销时间已过，请到「归档」里手动移回"));
        }
        // 账号 → (归档路径, 原路径) → 要移回的 Message-ID
        let mut plan: BTreeMap<String, BTreeMap<(String, String), Vec<String>>> = BTreeMap::new();
        let mut unlocatable = 0usize;
        let mut located = 0usize;
        for r in &rows {
            let Some(mid) = r.message_id_header.clone() else {
                unlocatable += 1;
                continue;
            };
            located += 1;
            let dest = strip_folder_prefix(&r.account_id, &r.dest_folder_id);
            let from = strip_folder_prefix(&r.account_id, &r.from_folder_id);
            plan.entry(r.account_id.clone()).or_default().entry((dest, from)).or_default().push(mid);
        }
        if plan.is_empty() {
            // 所有邮件都没有 Message-ID，无法在服务器上定位：报明确原因，并丢弃 token（否则每次撤销都是同样的错误）
            self.store.delete_undo_moves(token)?;
            return Err(Error::msg(format!(
                "这{unlocatable}封邮件没有 Message-ID，无法在服务器上定位，请到「归档」里手动移回"
            )));
        }
        // 归档的远程移动可能还在队列里分批执行：先等它们做完，否则只会撤销到其中一部分，之后才移入的邮件就撤不回了
        let accounts: Vec<String> = plan.keys().cloned().collect();
        for acc_id in &accounts {
            self.wait_remote_idle(acc_id).await;
        }
        let mut restored = 0usize;
        for (acc_id, groups) in plan {
            let acc = self.store.get_account(&acc_id)?.ok_or_else(|| Error::msg("找不到这个账号，可能已被删除"))?;
            let cred = self.credential(&acc).await?;
            let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
            for ((dest, from), mids) in groups {
                if conn.select(&dest).await.is_err() {
                    continue;
                }
                let mut uids: Vec<u32> = Vec::new();
                for chunk in mids.chunks(SEARCH_BATCH) {
                    uids.extend(conn.search_uids_by_message_ids(chunk).await?.into_iter());
                }
                uids.sort_unstable();
                uids.dedup();
                if !uids.is_empty() {
                    conn.move_uids(&uids, &from).await?;
                    restored += uids.len();
                }
            }
            conn.logout().await;
            self.sync_now(Some(&acc_id));
        }
        if restored == 0 {
            return Err(Error::msg("这些邮件已不在归档中，无法撤销"));
        }
        // 没有移回的邮件（没有 Message-ID，或在归档里已找不到）：撤销 token 会被删除，必须告诉用户，不能静默成功
        let missing = located.saturating_sub(restored);
        if unlocatable > 0 || missing > 0 {
            let mut parts = Vec::new();
            if unlocatable > 0 {
                parts.push(format!("{unlocatable} 封没有 Message-ID，无法在服务器上定位"));
            }
            if missing > 0 {
                parts.push(format!("{missing} 封在归档里已找不到"));
            }
            self.sink.emit(Event::OpFailed(OpFailedEvent {
                message: format!("撤销不完整：{}，请到「归档」里手动移回", parts.join("；")),
            }));
        }
        self.store.delete_undo_moves(token)?;
        Ok(())
    }

    /// 删除：废纸篓里的彻底删除，否则移到废纸篓。
    pub fn trash(self: &Arc<Self>, ids: Vec<String>) -> Result<()> {
        let mut in_trash = Vec::new();
        let mut others = Vec::new();
        for id in ids {
            // 草稿只存在本地：草稿箱列表里的删除动作就是删本地草稿记录
            if let Some(draft_id) = id.strip_prefix("local:") {
                self.delete_draft(draft_id)?;
                continue;
            }
            match self.store.get_message(&id)? {
                Some(m) if self.folder_role(&m.summary.folder_id)? == FolderRole::Trash => in_trash.push(id),
                Some(_) => others.push(id),
                None => {}
            }
        }
        if !others.is_empty() {
            self.move_by_role(others, &[FolderRole::Trash], "Trash")?;
        }
        if !in_trash.is_empty() {
            self.apply_op(in_trash, RemoteOp::Expunge, |_| {})?;
        }
        Ok(())
    }

    pub fn mark_spam(self: &Arc<Self>, ids: Vec<String>) -> Result<()> {
        self.move_by_role(ids, &[FolderRole::Junk], "Junk")
    }

    pub fn snooze(self: &Arc<Self>, ids: Vec<String>, until: i64) -> Result<()> {
        for id in ids {
            if let Some(mut m) = self.store.get_message(&id)? {
                m.summary.snooze_until = Some(until);
                self.store.upsert_message(&m)?;
                self.sink.emit(Event::Changed(ChangedEvent { account_id: m.summary.account_id.clone(), folder_ids: vec![m.summary.folder_id.clone()] }));
            }
        }
        Ok(())
    }

    pub fn unsnooze(self: &Arc<Self>, ids: Vec<String>) -> Result<()> {
        for id in ids {
            if let Some(mut m) = self.store.get_message(&id)? {
                m.summary.snooze_until = None;
                self.store.upsert_message(&m)?;
            }
        }
        Ok(())
    }

    fn folder_role(&self, folder_id: &str) -> Result<FolderRole> {
        Ok(self.store.get_folder(folder_id)?.map(|f| f.folder.role).unwrap_or(FolderRole::Other))
    }

    async fn snooze_loop(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            self.run_snooze_once(now_ms()).await;
        }
    }

    /// 处理到期的稍后提醒：回到收件箱顶部、置为未读（本地 + 服务器）。返回处理条数。
    pub async fn run_snooze_once(self: &Arc<Self>, now: i64) -> usize {
        let due = match self.store.take_due_snoozes(now) {
            Ok(d) => d,
            Err(_) => return 0,
        };
        if due.is_empty() {
            return 0;
        }
        let ids: Vec<String> = due.iter().map(|d| d.0.clone()).collect();
        for id in &ids {
            if let Ok(Some(mut m)) = self.store.get_message(id) {
                m.summary.snooze_until = None;
                m.summary.seen = false;
                m.summary.date = now;
                let _ = self.store.upsert_message(&m);
            }
        }
        let _ = self.apply_op_remote_only(ids.clone(), RemoteOp::Flag { flag: "\\Seen", add: false });
        self.sink.emit(Event::Changed(ChangedEvent { account_id: due[0].3.clone(), folder_ids: due.iter().map(|d| d.1.clone()).collect() }));
        ids.len()
    }

    /// 只做远程操作（本地已经改好）。
    fn apply_op_remote_only(self: &Arc<Self>, ids: Vec<String>, op: RemoteOp) -> Result<()> {
        let mut snaps = Vec::new();
        for id in &ids {
            if let Some(m) = self.store.get_message(id)? {
                snaps.push(m);
            }
        }
        self.track_flags(&ids, &op);
        self.enqueue_by_account(snaps, op, &BTreeMap::new(), None, &BTreeMap::new());
        Ok(())
    }

    // ================= 黑名单（第二轮） =================

    // ================= 收件规则（第 38 节） =================

    pub fn list_rules(&self) -> Result<Vec<MailRule>> {
        self.store.list_mail_rules()
    }

    /// 新建收件规则。apply_existing 时同时处理范围内已收到的收件箱邮件（本地立即生效，服务器后台执行）。
    pub async fn add_rule(
        self: &Arc<Self>,
        conditions: RuleConditions,
        action: RuleAction,
        account_id: Option<Id>,
        apply_existing: bool,
    ) -> Result<RuleSaveResult> {
        self.check_account(account_id.as_deref())?;
        let conditions = rules::normalize_conditions(&conditions)?;
        let action = self.prepare_rule_action(&action, account_id.as_deref()).await?;
        let rule = MailRule {
            id: uuid::Uuid::new_v4().to_string(),
            conditions,
            action,
            account_id,
            enabled: true,
            created_at: now_ms(),
            hits: 0,
            last_hit_at: None,
        };
        self.store.insert_mail_rule(&rule)?;
        let affected = if apply_existing { self.apply_rule_to_existing(&rule).await? as i64 } else { 0 };
        Ok(RuleSaveResult { rule, affected })
    }

    /// 修改收件规则（条件、动作、范围、启用状态）。命中次数保留。
    pub async fn update_rule(self: &Arc<Self>, rule: MailRule, apply_existing: bool) -> Result<RuleSaveResult> {
        let old = self.store.get_mail_rule(&rule.id)?.ok_or_else(|| Error::msg("找不到这条收件规则，可能已被删除"))?;
        self.check_account(rule.account_id.as_deref())?;
        let conditions = rules::normalize_conditions(&rule.conditions)?;
        let action = self.prepare_rule_action(&rule.action, rule.account_id.as_deref()).await?;
        let updated = MailRule { conditions, action, account_id: rule.account_id.clone(), enabled: rule.enabled, ..old };
        if !self.store.update_mail_rule(&updated)? {
            return Err(Error::msg("找不到这条收件规则，可能已被删除"));
        }
        let affected = if apply_existing { self.apply_rule_to_existing(&updated).await? as i64 } else { 0 };
        Ok(RuleSaveResult { rule: updated, affected })
    }

    /// 调整收件规则顺序：ids 从上到下，上面的先执行（一封邮件只执行第一条命中的规则）。
    pub fn reorder_rules(&self, ids: &[String]) -> Result<()> {
        self.store.reorder_mail_rules(ids)
    }

    /// 删除规则。已经移走的邮件不会移回。
    pub fn remove_rule(&self, rule_id: &str) -> Result<()> {
        if self.store.delete_mail_rule(rule_id)? {
            Ok(())
        } else {
            Err(Error::msg("找不到这条收件规则，可能已被删除"))
        }
    }

    /// 「同时处理已收到的 N 封」的 N：收件箱里现有的、符合条件的邮件数（范围同 add_rule）。
    pub fn preview_rule(&self, conditions: &RuleConditions, account_id: Option<&str>) -> Result<i64> {
        self.check_account(account_id)?;
        let c = rules::normalize_conditions(conditions)?;
        Ok(self.matching_inbox_messages(&c, account_id)?.len() as i64)
    }

    /// 收件箱里符合条件的邮件（account_id 为 None = 所有账号）。
    fn matching_inbox_messages(&self, c: &RuleConditions, account_id: Option<&str>) -> Result<Vec<StoredMessage>> {
        Ok(self
            .store
            .live_messages_with_role(account_id)?
            .into_iter()
            .filter(|(_, role)| *role == FolderRole::Inbox)
            .map(|(m, _)| m)
            .filter(|m| rules::matches(c, &m.summary.from, &m.summary.subject))
            .collect())
    }

    /// 「同时处理已收到的」：按规则动作对现有邮件做远程操作。返回符合条件的封数。
    async fn apply_rule_to_existing(self: &Arc<Self>, rule: &MailRule) -> Result<usize> {
        let targets = self.matching_inbox_messages(&rule.conditions, rule.account_id.as_deref())?;
        if targets.is_empty() {
            return Ok(0);
        }
        let mut by_acc: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for m in &targets {
            by_acc.entry(m.summary.account_id.clone()).or_default().push(m.summary.id.clone());
        }
        let total = targets.len();
        for (acc_id, ids) in by_acc {
            let me = self.clone();
            let rid = rule.id.clone();
            // 命中次数只记服务器上真正处理成功的邮件
            let on_done: DoneFn = Box::new(move |done: HashSet<String>| {
                let _ = me.store.bump_mail_rule(&rid, done.len() as i64, now_ms());
            });
            match &rule.action {
                RuleAction::MarkRead => {
                    self.apply_op_with(ids, RemoteOp::Flag { flag: "\\Seen", add: true }, |m| m.summary.seen = true, Some(on_done))?
                }
                RuleAction::Folder { path } => {
                    self.apply_op_with(ids, RemoteOp::Move { target: Target::Path(path.clone()) }, |_| {}, Some(on_done))?
                }
                RuleAction::Archive => {
                    let acc = self.store.get_account(&acc_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
                    let dest = self.ensure_archive_folder(&acc).await?;
                    self.apply_op_with(ids, RemoteOp::Move { target: Target::Path(dest) }, |_| {}, Some(on_done))?
                }
                RuleAction::Trash => self.apply_op_with(
                    ids,
                    RemoteOp::Move { target: Target::Role { roles: &[FolderRole::Trash], fallback: "Trash" } },
                    |_| {},
                    Some(on_done),
                )?,
                RuleAction::NewFolder { .. } => return Err(Error::msg("内部错误：新文件夹应先创建")),
            }
        }
        Ok(total)
    }

    /// 保存前整理动作：新文件夹名编码成 IMAP 路径；Folder 的路径在涉及的每个账号里都要存在（没有就创建）。
    async fn prepare_rule_action(&self, action: &RuleAction, account_id: Option<&str>) -> Result<RuleAction> {
        let action = rules::check_action(action)?;
        let path = match &action {
            RuleAction::NewFolder { name } => encode_mailbox_name(name),
            RuleAction::Folder { path } => path.clone(),
            _ => return Ok(action),
        };
        for acc in self.rule_accounts(account_id)? {
            self.ensure_remote_folder(&acc, &path).await?;
        }
        Ok(RuleAction::Folder { path })
    }

    /// 规则涉及的账号：指定账号，或所有启用的账号。
    fn rule_accounts(&self, account_id: Option<&str>) -> Result<Vec<Account>> {
        match account_id {
            Some(id) => Ok(vec![self.store.get_account(id)?.ok_or_else(|| Error::msg("找不到这个账号，可能已被删除"))?]),
            None => Ok(self.store.list_accounts()?.into_iter().filter(|a| a.enabled).collect()),
        }
    }

    /// 用户新建文件夹（侧栏账号右键 / 「+」）：在服务器上创建（中文名按 IMAP 修改版 UTF-7 编码）并订阅，
    /// 同时先写进本地，侧栏马上能看到；里面的邮件由下一轮同步拉取。返回新文件夹。
    pub async fn create_folder(&self, account_id: &str, name: &str) -> Result<Folder> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::msg("请输入文件夹名称"));
        }
        if name.chars().any(|c| matches!(c, '/' | '\\' | '*' | '%' | '"') || c.is_control()) {
            return Err(Error::msg("文件夹名称不能包含 / \\ * % \" 等字符"));
        }
        let acc = self.store.get_account(account_id)?.ok_or_else(|| Error::msg("找不到这个账号，可能已被删除"))?;
        let path = crate::imap::encode_mailbox_name(name);
        let exists = self
            .store
            .list_folders(Some(account_id))?
            .iter()
            .any(|f| f.path == path || f.name.trim().eq_ignore_ascii_case(name));
        if exists {
            return Err(Error::msg(format!("已经有叫「{name}」的文件夹了")));
        }
        self.ensure_remote_folder(&acc, &path).await?;
        let folder = Folder {
            id: folder_id_of(account_id, &path),
            account_id: account_id.into(),
            name: name.into(),
            path: path.clone(),
            role: FolderRole::Other,
            unread: 0,
            total: 0,
        };
        self.store.put_folder(&FolderRow { folder: folder.clone(), uidvalidity: None, last_uid: 0 })?;
        tracing::info!("[{}] 新建文件夹 {name}（{path}）", acc.email);
        self.sink.emit(Event::Changed(ChangedEvent { account_id: account_id.into(), folder_ids: vec![folder.id.clone()] }));
        Ok(folder)
    }

    /// 删除用户自建的文件夹（侧栏文件夹右键「删除文件夹」）：服务器上删除（里面的邮件一起删），再删本地记录。
    /// 系统文件夹（收件箱、已发送等）不能删；还有规则会把邮件移到这里时不删，先让用户改规则。
    pub async fn delete_folder(&self, folder_id: &str) -> Result<()> {
        let row = self.store.get_folder(folder_id)?.ok_or_else(|| Error::msg("找不到这个文件夹，可能已被删除"))?;
        let folder = row.folder;
        if folder.role != FolderRole::Other {
            return Err(Error::msg("系统文件夹不能删除"));
        }
        let used = self
            .store
            .list_mail_rules()?
            .into_iter()
            .filter(|r| matches!(&r.action, RuleAction::Folder { path } if *path == folder.path))
            .filter(|r| r.account_id.as_deref().is_none_or(|a| a == folder.account_id))
            .count();
        if used > 0 {
            return Err(Error::msg(format!(
                "有 {used} 条规则会把邮件移到「{}」，请先在 设置 → 规则 里删除或修改这些规则",
                folder.name
            )));
        }
        let acc = self.store.get_account(&folder.account_id)?.ok_or_else(|| Error::msg("找不到这个账号，可能已被删除"))?;
        let cred = self.credential(&acc).await?;
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        let remote = conn.list_folders().await?;
        if remote.iter().any(|f| f.path == folder.path) {
            let _ = conn.unsubscribe(&folder.path).await;
            if let Err(e) = conn.delete_mailbox(&folder.path).await {
                conn.logout().await;
                return Err(Error::msg(format!("在 {} 里删除文件夹失败：{e}", acc.email)));
            }
        }
        conn.logout().await;
        self.store.delete_folder(folder_id)?;
        tracing::info!("[{}] 删除文件夹 {}（{}）", acc.email, folder.name, folder.path);
        self.sink.emit(Event::Changed(ChangedEvent { account_id: acc.id.clone(), folder_ids: vec![folder_id.into()] }));
        Ok(())
    }

    /// 确保服务器上有这个文件夹：本地已有则直接返回，否则问服务器，没有就创建并订阅。
    async fn ensure_remote_folder(&self, acc: &Account, path: &str) -> Result<()> {
        if self.store.folder_by_path(&acc.id, path)?.is_some() {
            return Ok(());
        }
        let cred = self.credential(acc).await?;
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        let remote = conn.list_folders().await?;
        if !remote.iter().any(|f| f.path == path) {
            if let Err(e) = conn.create(path).await {
                conn.logout().await;
                return Err(Error::msg(format!("在 {} 里创建文件夹失败：{e}", acc.email)));
            }
            let _ = conn.subscribe(path).await;
        }
        conn.logout().await;
        // 唤醒同步，让新文件夹尽快出现在侧栏
        self.waker(&acc.id).notify_one();
        Ok(())
    }

    pub fn list_blocklist(&self) -> Result<Vec<BlockRule>> {
        self.store.list_block_rules()
    }

    fn check_account(&self, account_id: Option<&str>) -> Result<()> {
        if let Some(id) = account_id {
            if self.store.get_account(id)?.is_none() {
                return Err(Error::msg("找不到这个账号，可能已被删除"));
            }
        }
        Ok(())
    }

    /// 同 pattern + 同 account_id 的规则已存在则返回它（幂等），否则新建。
    fn ensure_block_rule(&self, pattern: &str, account_id: Option<&str>) -> Result<BlockRule> {
        if let Some(r) = self.store.find_block_rule(pattern, account_id)? {
            return Ok(r);
        }
        let rule = BlockRule {
            id: uuid::Uuid::new_v4().to_string(),
            pattern: pattern.to_string(),
            account_id: account_id.map(String::from),
            created_at: now_ms(),
            hits: 0,
            last_hit_at: None,
        };
        self.store.insert_block_rule(&rule)?;
        Ok(rule)
    }

    pub fn add_block_rule(&self, pattern: &str, account_id: Option<&str>) -> Result<BlockRule> {
        let p = blocklist::normalize_pattern(pattern)?;
        self.check_account(account_id)?;
        self.ensure_block_rule(&p, account_id)
    }

    pub fn import_block_rules(&self, lines: &[String], account_id: Option<&str>) -> Result<BlockImportResult> {
        self.check_account(account_id)?;
        let mut res = BlockImportResult { added: 0, existing: 0, invalid: Vec::new() };
        for line in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
            match blocklist::normalize_pattern(line) {
                Ok(p) => {
                    if self.store.find_block_rule(&p, account_id)?.is_some() {
                        res.existing += 1;
                    } else {
                        self.ensure_block_rule(&p, account_id)?;
                        res.added += 1;
                    }
                }
                Err(_) => res.invalid.push(line.to_string()),
            }
        }
        Ok(res)
    }

    pub fn remove_block_rule(&self, rule_id: &str) -> Result<()> {
        if self.store.delete_block_rule(rule_id)? {
            Ok(())
        } else {
            Err(Error::msg("找不到这条屏蔽规则"))
        }
    }

    /// 拉黑依据：选中邮件的发件人。选中的邮件必须来自同一地址（或同一域名）。
    fn pattern_for(&self, ids: &[String], scope: BlockScope) -> Result<String> {
        if ids.is_empty() {
            return Err(Error::msg("请先选择要拉黑的邮件"));
        }
        let mut emails: Vec<String> = Vec::new();
        for id in ids {
            let m = self.store.get_message(id)?.ok_or_else(|| Error::msg("邮件不存在，可能已被删除"))?;
            let e = blocklist::normalize_email(&m.summary.from.email).ok_or_else(|| Error::msg("这封邮件没有可用的发件人地址"))?;
            emails.push(e);
        }
        let key = |e: &str| match scope {
            BlockScope::Address => e.to_string(),
            BlockScope::Domain => blocklist::domain_of(e).unwrap_or("").to_string(),
        };
        let first = key(&emails[0]);
        if emails.iter().any(|e| key(e) != first) {
            return Err(Error::msg("选中的邮件来自不同发件人，请分开拉黑"));
        }
        Ok(match scope {
            BlockScope::Address => emails[0].clone(),
            BlockScope::Domain => format!("@{first}"),
        })
    }

    /// 已有邮件中会被该规则拦截的（排除已发送、草稿、废纸篓、垃圾邮件）。account_id 为 None 表示全部账号。
    fn matching_existing(&self, pattern: &str, account_id: Option<&str>) -> Result<Vec<StoredMessage>> {
        let all = self.store.live_messages_with_role(account_id)?;
        Ok(all
            .into_iter()
            .filter(|(_, role)| !matches!(role, FolderRole::Sent | FolderRole::Drafts | FolderRole::Trash | FolderRole::Junk))
            .map(|(m, _)| m)
            .filter(|m| {
                let emails = blocklist::addresses_of(&m.summary.from, &m.extra.from_all, &m.extra.sender, &m.extra.reply_to);
                blocklist::any_matches(pattern, &emails)
            })
            .collect())
    }

    pub fn preview_block(&self, ids: &[String], scope: BlockScope) -> Result<BlockPreview> {
        let pattern = self.pattern_for(ids, scope)?;
        let existing_count = self.matching_existing(&pattern, None)?.len() as i64;
        Ok(BlockPreview { pattern, scope, existing_count })
    }

    /// 拉黑发件人。applyExisting 时处理规则范围内已收到的邮件（动作同 blockAction）。
    pub fn block_senders(
        self: &Arc<Self>,
        ids: Vec<String>,
        scope: BlockScope,
        apply_existing: bool,
        account_id: Option<String>,
    ) -> Result<BlockSendersResult> {
        self.check_account(account_id.as_deref())?;
        let pattern = self.pattern_for(&ids, scope)?;
        let rule = self.ensure_block_rule(&pattern, account_id.as_deref())?;
        let affected = if apply_existing { self.apply_block_to_existing(&rule)? as i64 } else { 0 };
        Ok(BlockSendersResult { rule, affected })
    }

    /// 对已有邮件执行拦截动作（本地立即生效，服务器后台执行），并写拦截记录。
    fn apply_block_to_existing(self: &Arc<Self>, rule: &BlockRule) -> Result<usize> {
        let targets = self.matching_existing(&rule.pattern, rule.account_id.as_deref())?;
        if targets.is_empty() {
            return Ok(0);
        }
        let action = self.store.get_settings()?.block_action;
        let mut by_acc: BTreeMap<String, Vec<StoredMessage>> = BTreeMap::new();
        for m in targets.iter() {
            by_acc.entry(m.summary.account_id.clone()).or_default().push(m.clone());
        }
        for (acc_id, msgs) in by_acc {
            let ids: Vec<String> = msgs.iter().map(|m| m.summary.id.clone()).collect();
            let (op, role, fallback) = match action {
                BlockAction::Delete => (RemoteOp::Expunge, None, ""),
                BlockAction::Trash => (
                    RemoteOp::Move { target: Target::Role { roles: &[FolderRole::Trash], fallback: "Trash" } },
                    Some(FolderRole::Trash),
                    "Trash",
                ),
                BlockAction::Junk => (
                    RemoteOp::Move { target: Target::Role { roles: &[FolderRole::Junk], fallback: "Junk" } },
                    Some(FolderRole::Junk),
                    "Junk",
                ),
            };
            // 日志里记录目标文件夹（恢复时需要）
            let dest_path = match role {
                Some(r) => self
                    .store
                    .list_folders(Some(&acc_id))?
                    .into_iter()
                    .find(|f| f.role == r)
                    .map(|f| f.path)
                    .unwrap_or_else(|| fallback.to_string()),
                None => String::new(),
            };
            let dest = if role.is_some() { Some(dest_path) } else { None };
            // 日志和命中次数等服务器操作成功后再写（失败时邮件会回滚到列表，不能记为已拦截）
            let items: Vec<(BlockRule, StoredMessage)> = msgs.into_iter().map(|m| (rule.clone(), m)).collect();
            let me = self.clone();
            let log_acc = acc_id.clone();
            let on_done: DoneFn = Box::new(move |done: HashSet<String>| {
                me.record_done_blocks(&log_acc, action, dest, items, &done);
            });
            self.apply_op_with(ids, op, |_| {}, Some(on_done))?;
        }
        Ok(targets.len())
    }

    /// 只为服务器上真正成功处理的邮件写拦截记录；同一 Message-ID 的多份副本（如 Gmail 的 INBOX 与 All Mail）只记一次。
    fn record_done_blocks(
        &self,
        account_id: &str,
        action: BlockAction,
        dest: Option<String>,
        items: Vec<(BlockRule, StoredMessage)>,
        done: &HashSet<String>,
    ) {
        let mut seen: HashSet<String> = HashSet::new();
        let kept: Vec<(BlockRule, StoredMessage)> = items
            .into_iter()
            .filter(|(_, m)| done.contains(&m.summary.id))
            .filter(|(_, m)| match &m.extra.message_id_header {
                Some(mid) => seen.insert(mid.clone()),
                None => true,
            })
            .collect();
        if !kept.is_empty() {
            self.record_blocks(account_id, action, dest, kept.into_iter());
        }
    }

    pub fn list_block_log(&self, limit: i64) -> Result<Vec<BlockLogEntry>> {
        self.store.list_block_log(limit.clamp(1, 100))
    }

    /// 恢复被拦截的邮件：在服务器的拦截目标文件夹里按 Message-ID 找到它，移回 INBOX。
    /// remove_rule 为 true 时同时删除触发它的规则；无论哪种，这封邮件之后都不会再被拦截。
    pub async fn restore_blocked(self: &Arc<Self>, log_id: &str, remove_rule: bool) -> Result<()> {
        const NOT_ON_SERVER: &str = "服务器上找不到这封邮件，可能已被清空";
        let e = self.store.get_block_log(log_id)?.ok_or_else(|| Error::msg("找不到这条拦截记录"))?;
        if e.action == BlockAction::Delete {
            return Err(Error::msg("这封邮件已被彻底删除，无法恢复"));
        }
        let dest = e.dest_folder_id.clone().ok_or_else(|| Error::msg("这封邮件已被彻底删除，无法恢复"))?;
        let mid = e.message_id_header.clone().ok_or_else(|| Error::msg(NOT_ON_SERVER))?;
        let acc = self.store.get_account(&e.account_id)?.ok_or_else(|| Error::msg("找不到这个账号，可能已被删除"))?;
        if !e.restored {
            let cred = self.credential(&acc).await?;
            let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
            let path = strip_folder_prefix(&acc.id, &dest);
            let res = async {
                conn.select(&path).await.map_err(|_| Error::msg(NOT_ON_SERVER))?;
                let mut uids: Vec<u32> = conn.search_uids_by_header("Message-ID", &mid).await?.into_iter().collect();
                uids.sort_unstable();
                if uids.is_empty() {
                    return Err(Error::msg(NOT_ON_SERVER));
                }
                conn.move_uids(&uids, "INBOX").await
            }
            .await;
            conn.logout().await;
            if let Err(err) = res {
                self.sink.emit(Event::OpFailed(OpFailedEvent { message: format!("恢复邮件失败：{err}") }));
                return Err(err);
            }
            self.store.set_block_log_restored(log_id)?;
        }
        self.store.allow_message_header(&mid, now_ms())?;
        if remove_rule {
            self.store.delete_block_rule(&e.rule_id)?;
        }
        self.sync_now(Some(&acc.id));
        Ok(())
    }

    // ================= 一键授权（第二轮） =================

    /// 取消正在等待回调的授权。没有进行中的授权时静默成功。
    pub fn oauth_cancel(&self) {
        if self.oauth_active.load(Ordering::SeqCst) {
            self.oauth_cancel.notify_one();
        }
    }

    /// 一步完成：开浏览器（open_browser 由外壳提供）→ 回环接收授权码 → 换 token → userinfo →
    /// 测试 XOAUTH2 连接 → 保存账号（refresh token 进钥匙串）→ 后台首次同步。返回完整账号。
    pub async fn oauth_start(
        self: &Arc<Self>,
        provider: &str,
        open_browser: impl Fn(&str) -> Result<()> + Send + Sync,
    ) -> Result<Account> {
        if provider != "gmail" {
            return Err(Error::msg("暂不支持该服务商的一键授权"));
        }
        let client = self.google_client().ok_or_else(|| Error::msg(oauth::ERR_NOT_CONFIGURED))?;
        if self.oauth_active.swap(true, Ordering::SeqCst) {
            return Err(Error::msg("已有一个授权正在进行，请先完成或取消"));
        }
        let _guard = OAuthActiveGuard(&self.oauth_active);
        // 清掉上一次遗留的取消信号（取消发生在没有等待者时会留下一个许可）
        let _ = tokio::time::timeout(Duration::ZERO, self.oauth_cancel.notified()).await;
        let res = self.oauth_flow(client, &open_browser).await;
        match &res {
            Ok(_) => self.emit_oauth(OAuthStage::Done, None),
            Err(e) => self.emit_oauth(OAuthStage::Failed, Some(e.to_string())),
        }
        res
    }

    async fn oauth_flow(self: &Arc<Self>, client: OAuthClient, open_browser: &(dyn Fn(&str) -> Result<()> + Send + Sync)) -> Result<Account> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let redirect = format!("http://127.0.0.1:{port}/callback");
        let pkce = oauth::new_pkce();
        let state = uuid::Uuid::new_v4().simple().to_string();
        let url = oauth::auth_url(&client, &redirect, &state, &pkce)?;
        self.emit_oauth(OAuthStage::Waiting, Some("等待浏览器授权…".into()));
        open_browser(&url)?;
        let code = oauth::wait_for_callback(listener, &state, self.oauth_cancel.clone()).await?;
        self.emit_oauth(OAuthStage::Exchanging, None);
        let tokens = oauth::exchange_code(&client, &code, &pkce.verifier, &redirect).await?;
        let (email, name) = oauth::fetch_userinfo(&client, &tokens.access_token).await?;
        if self.store.list_accounts()?.iter().any(|a| a.email.eq_ignore_ascii_case(&email)) {
            return Err(Error::msg("这个邮箱已经添加过了"));
        }
        let refresh = tokens
            .refresh_token
            .clone()
            .ok_or_else(|| Error::msg("Google 没有返回刷新令牌，请撤销百邮的授权后重新授权"))?;
        let preset = providers::gmail_preset();
        let id = uuid::Uuid::new_v4().to_string();
        let account = Account {
            id: id.clone(),
            email: email.clone(),
            display_name: name,
            color: palette_color(&id),
            imap: client.imap_override.clone().unwrap_or(preset.imap),
            smtp: client.smtp_override.clone().unwrap_or(preset.smtp),
            username: email.clone(),
            signature: String::new(),
            auth_type: AuthType::OAuth2,
            status: AccountStatus::Syncing,
            last_error: None,
            last_sync_at: None,
            enabled: true,
        };
        let cred = Credential::XOAuth2(tokens.access_token.clone());
        let conn = ImapConn::connect_auth(&account.imap, &account.username, &cred)
            .await
            .map_err(|e| Error::msg(format!("连接 Gmail 失败：{e}")))?;
        conn.logout().await;
        smtp::test_connection_auth(&account.smtp, &account.username, &cred)
            .await
            .map_err(|e| Error::msg(format!("连接 Gmail 失败：{e}")))?;
        self.secrets.set_refresh_token(&id, &refresh)?;
        self.access_tokens
            .lock()
            .unwrap()
            .insert(id.clone(), (tokens.access_token.clone(), now_ms() + tokens.expires_in * 1000));
        self.store.put_account(&account)?;
        self.emit_accounts();
        if self.started.load(Ordering::SeqCst) {
            self.spawn_account_loop(id.clone());
        }
        self.waker(&id).notify_one();
        Ok(account)
    }

    // ================= 发信 / 发件箱 / 草稿 =================

    /// 把草稿放入发件箱。`send_at` 缺省 = 现在 + 撤回窗口。
    pub fn send(self: &Arc<Self>, draft: Draft, send_at: Option<i64>) -> Result<OutboxItem> {
        let settings = self.store.get_settings()?;
        let send_at = send_at.unwrap_or_else(|| now_ms() + settings.undo_send_seconds * 1000);
        let item = OutboxItem {
            id: uuid::Uuid::new_v4().to_string(),
            draft: draft.clone(),
            send_at,
            status: OutboxStatus::Pending,
            error: None,
        };
        self.store.put_outbox(&item, &draft.account_id)?;
        self.sink.emit(Event::Outbox(item.clone()));
        self.outbox_wake.notify_one();
        Ok(item)
    }

    /// 撤回：只允许尚未发出的项（pending 或 failed），返回草稿供重新编辑。
    /// 撤回用 cancelled 事件通知前端，不算发送失败。
    pub fn cancel_send(&self, outbox_id: &str) -> Result<Draft> {
        let item = self.store.get_outbox(outbox_id)?.ok_or_else(|| Error::msg("发件箱里找不到这封邮件"))?;
        if !self.store.cancel_outbox(outbox_id)? {
            return Err(Error::msg(match item.status {
                OutboxStatus::Sending => "邮件正在发送，无法撤回",
                OutboxStatus::Sent => "邮件已经发出，无法撤回",
                _ => "邮件状态已变化，无法撤回",
            }));
        }
        self.sink.emit(Event::Outbox(OutboxItem { status: OutboxStatus::Cancelled, error: None, ..item.clone() }));
        Ok(item.draft)
    }

    pub fn list_outbox(&self) -> Result<Vec<OutboxItem>> {
        self.store.list_outbox()
    }

    /// 只允许重试发送失败的项（条件更新，避免对正在发送的邮件再发一次）。
    pub fn retry_send(self: &Arc<Self>, outbox_id: &str) -> Result<()> {
        let mut item = self.store.get_outbox(outbox_id)?.ok_or_else(|| Error::msg("发件箱里找不到这封邮件"))?;
        item.status = OutboxStatus::Pending;
        item.error = None;
        item.send_at = now_ms();
        if !self.store.requeue_outbox(&item)? {
            return Err(Error::msg("只有发送失败的邮件可以重试"));
        }
        self.sink.emit(Event::Outbox(item));
        self.outbox_wake.notify_one();
        Ok(())
    }

    async fn outbox_loop(self: Arc<Self>) {
        loop {
            tokio::select! {
                _ = self.outbox_wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
            let now = now_ms();
            let due: Vec<OutboxItem> = self
                .store
                .list_outbox()
                .unwrap_or_default()
                .into_iter()
                .filter(|i| i.status == OutboxStatus::Pending && i.send_at <= now)
                .collect();
            for item in due {
                self.send_item(item).await;
            }
        }
    }

    async fn send_item(self: &Arc<Self>, mut item: OutboxItem) {
        item.status = OutboxStatus::Sending;
        // 先条件抢占 pending → sending。若已被撤回，抢占失败，直接放弃（不写回、不发送）
        match self.store.claim_outbox(&item) {
            Ok(true) => {}
            _ => return,
        }
        self.sink.emit(Event::Outbox(item.clone()));
        match self.deliver(&item.draft).await {
            Ok(()) => {
                let _ = self.store.delete_outbox(&item.id);
                item.status = OutboxStatus::Sent;
                item.error = None;
                self.sink.emit(Event::Outbox(item));
            }
            Err(e) => {
                item.status = OutboxStatus::Failed;
                item.error = Some(e.to_string());
                let _ = self.store.put_outbox(&item, &item.draft.account_id.clone());
                self.sink.emit(Event::Outbox(item));
            }
        }
    }

    /// 真正发送：构建邮件 → SMTP。SMTP 成功后，其余步骤（已发送副本、草稿清理、已回复标记）在后台进行，
    /// 失败只提示，绝不把这封已发出的邮件标为失败（否则用户重试会重复发送）。
    async fn deliver(self: &Arc<Self>, draft: &Draft) -> Result<()> {
        let acc = self.store.get_account(&draft.account_id)?.ok_or_else(|| Error::msg("账号不存在"))?;
        let cred = self.credential(&acc).await?;
        let mut files = read_draft_files(draft)?;
        if let Some(src) = &draft.forward_attachments_from {
            self.ensure_body(src).await?;
            // 原邮件可能只下了正文（大附件还没下）：转发前必须把附件下完，否则会悄悄漏掉附件
            self.ensure_attachments(src).await?;
            let m = self.store.get_message(src)?.ok_or_else(|| Error::msg("原邮件不存在或已删除"))?;
            let dir = self.cache_dir.join(cache_key(src));
            for a in m.extra.attachments.iter().filter(|a| !a.inline) {
                if let Ok(data) = std::fs::read(dir.join(&a.id)) {
                    files.push(OutgoingFile { filename: a.filename.clone(), mime_type: a.mime_type.clone(), data });
                }
            }
        }
        let from = Address { name: Some(acc.display_name.clone()), email: acc.email.clone() };
        let mid = format!("{}@100mail.local", uuid::Uuid::new_v4());
        let msg = mime::build_message(&from, draft, &files, Some(&mid))?;
        let raw = msg.formatted();
        smtp::send(&acc.smtp, &acc.username, &cred, msg).await?;
        let me = self.clone();
        let draft = draft.clone();
        tokio::spawn(async move { me.after_sent(acc, cred, draft, raw).await });
        Ok(())
    }

    /// 已发送文件夹的占位核对：文件夹里已有同主题、日期相近的真实邮件时，占位由它接替。
    /// 不按 Message-ID 匹配：QQ 保存副本时会改写 Message-ID；主题和 Date 头会保留。
    fn reconcile_sent_placeholders(&self, folder_id: &str) {
        let placeholders = match self.store.local_sent_placeholders(folder_id, LOCAL_SENT_UID_BASE) {
            Ok(ps) => ps,
            Err(e) => {
                tracing::warn!("读取已发送占位失败：{e}");
                return;
            }
        };
        for (id, subject, date) in placeholders {
            match self.store.folder_has_real_message_near(folder_id, LOCAL_SENT_UID_BASE, &subject, date, 120_000) {
                Ok(true) => {
                    let _ = self.store.delete_messages(&[id.clone()]);
                    let _ = std::fs::remove_dir_all(self.cache_dir.join(cache_key(&id)));
                    tracing::info!("服务器副本已同步回来，移除已发送本地占位");
                }
                Ok(false) => {}
                Err(e) => tracing::warn!("核对已发送占位失败：{e}"),
            }
        }
    }

    /// SMTP 成功后立刻把这封邮件写进本地「已发送」：列表里马上能看到、能打开，不用等服务器副本同步回来。
    /// 记录用占位 UID（见 LOCAL_SENT_UID_BASE）；服务器保存的真实副本同步回来后接替它。
    fn store_sent_placeholder(&self, acc: &Account, draft: &Draft, raw: &[u8]) {
        let Some(fid) = self
            .store
            .list_folders(Some(&acc.id))
            .ok()
            .and_then(|fs| fs.into_iter().find(|f| f.role == FolderRole::Sent).map(|f| f.id))
        else {
            return; // 还没同步出「已发送」文件夹：等正常同步，邮件照常出现
        };
        let ph = mime::parse_headers(raw);
        let Some(mid) = ph.message_id.clone() else { return };
        let date = if ph.date > 0 { ph.date } else { now_ms() };
        // 后台同步可能恰好先把服务器副本拉回来了：已有真实记录就不再写占位
        match self.store.folder_has_real_message_near(&fid, LOCAL_SENT_UID_BASE, &ph.subject, date, 120_000) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                tracing::warn!("检查已发送副本失败：{e}");
                return;
            }
        }
        let uid = local_sent_uid(&mid);
        let text = draft
            .text
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| sanitize::html_to_text(&draft.html));
        let summary = MessageSummary {
            id: message_id_of(&fid, uid),
            account_id: acc.id.clone(),
            folder_id: fid.clone(),
            // 与服务器副本的会话一致（引用链相同）：发出去的回复落回原会话
            thread_id: format!("{}|{}", acc.id, thread_key(&ph)),
            subject: ph.subject.clone(),
            from: ph
                .from
                .first()
                .cloned()
                .unwrap_or_else(|| Address { name: Some(acc.display_name.clone()), email: acc.email.clone() }),
            to: ph.to.clone(),
            cc: ph.cc.clone(),
            date,
            snippet: mime::snippet_of(&text),
            seen: true,
            flagged: false,
            pinned: false,
            answered: false,
            has_attachments: !draft.attachments.is_empty(),
            snooze_until: None,
            thread_count: 0,
        };
        let m = StoredMessage {
            summary,
            uid,
            extra: DetailExtra {
                from_all: ph.from.clone(),
                sender: ph.sender,
                reply_to: ph.reply_to,
                bcc: ph.bcc,
                message_id_header: Some(mid),
                in_reply_to: ph.in_reply_to,
                references: ph.references,
                ..Default::default()
            },
            body_raw: None,
        };
        // 正文与附件直接存本地：从「已发送」打开不用再连服务器
        match self.store_body(m, raw) {
            Ok(_) => {
                tracing::info!("已写入已发送本地占位，列表即时可见");
                self.sink.emit(Event::Changed(ChangedEvent { account_id: acc.id.clone(), folder_ids: vec![fid] }));
            }
            Err(e) => tracing::warn!("写入已发送本地占位失败：{e}"),
        }
    }

    /// SMTP 成功之后的收尾，全部只记日志或发提示，不影响发送结果。
    pub(crate) async fn after_sent(self: Arc<Self>, acc: Account, cred: Credential, draft: Draft, raw: Vec<u8>) {
        // 已发送副本（Gmail / QQ / 网易 / 腾讯企业邮会自动保存，不重复 APPEND）
        if !server_saves_sent(&acc) {
            match self.append_to_role(&acc, &cred, FolderRole::Sent, "Sent", Some("(\\Seen)"), &raw).await {
                Ok(()) => self.store_sent_placeholder(&acc, &draft, &raw),
                Err(e) => {
                    tracing::warn!("APPEND 到已发送失败：{e}");
                    self.sink.emit(Event::OpFailed(OpFailedEvent {
                        message: format!("邮件已发出，但保存到「已发送」失败：{e}。请到「已发送」确认"),
                    }));
                }
            }
        } else {
            // 服务器保存副本是异步的（QQ 要几秒到十几秒）：先写本地占位，发完立刻能在「已发送」看到
            self.store_sent_placeholder(&acc, &draft, &raw);
        }
        for a in draft.to.iter().chain(draft.cc.iter()) {
            let _ = self.store.bump_contact(&a.email, a.name.as_deref());
        }
        if let Some(rid) = &draft.reply_to_message_id {
            if let Ok(Some(mut m)) = self.store.get_message(rid) {
                m.summary.answered = true;
                let _ = self.store.upsert_message(&m);
                let folder = m.summary.folder_id.clone();
                let uid = m.uid;
                let _ = self.remote_flag_once(&acc, &cred, &folder, uid, "\\Answered").await;
                self.sink.emit(Event::Changed(ChangedEvent { account_id: acc.id.clone(), folder_ids: vec![folder] }));
            }
        }
        // 草稿已经变成发出的邮件：删除本地草稿（草稿只存在本地，服务器上没有副本）
        if let Some(did) = &draft.id {
            let _ = self.store.delete_draft(did);
            if let Some(folder_id) = self.drafts_folder_id(&acc.id) {
                self.sink.emit(Event::Changed(ChangedEvent { account_id: acc.id.clone(), folder_ids: vec![folder_id] }));
            }
        }
        self.sync_now(Some(&acc.id));
        // 服务器自动保存已发送的账号（QQ/网易等）保存是异步的：刚发完这次同步可能还看不到副本。
        // 过几秒再收两次，已发送里通常十几秒内就能出现，不用等下一分钟的定时同步。
        if server_saves_sent(&acc) {
            let acc_id = acc.id.clone();
            tokio::time::sleep(Duration::from_secs(6)).await;
            self.sync_now(Some(&acc_id));
            tokio::time::sleep(Duration::from_secs(14)).await;
            self.sync_now(Some(&acc_id));
        }
    }

    async fn append_to_role(&self, acc: &Account, cred: &Credential, role: FolderRole, default: &str, flags: Option<&str>, data: &[u8]) -> Result<()> {
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, cred).await?;
        let path = match self.role_folder_path(&acc.id, &[role])? {
            Some(p) => p,
            None => {
                conn.create(default).await.ok();
                let _ = conn.subscribe(default).await;
                default.to_string()
            }
        };
        let res = conn.append(&path, flags, data).await;
        conn.logout().await;
        res
    }

    async fn remote_flag_once(&self, acc: &Account, cred: &Credential, folder_id: &str, uid: u32, flag: &str) -> Result<()> {
        let path = self.store.get_folder(folder_id)?.map(|f| f.folder.path).unwrap_or_else(|| "INBOX".into());
        let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, cred).await?;
        conn.select(&path).await?;
        conn.store_flag(&[uid], flag, true).await?;
        conn.logout().await;
        Ok(())
    }

    /// 保存草稿：只写本地 SQLite（不连服务器），草稿箱列表直接从本地读，保存后立即出现。
    pub fn save_draft(&self, mut draft: Draft) -> Result<Id> {
        let id = draft.id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        draft.id = Some(id.clone());
        let row = DraftRow { draft: draft.clone(), server_folder: None, server_uid: None };
        self.store.put_draft(&id, &row, now_ms())?;
        if let Some(folder_id) = self.drafts_folder_id(&draft.account_id) {
            self.sink.emit(Event::Changed(ChangedEvent { account_id: draft.account_id.clone(), folder_ids: vec![folder_id] }));
        }
        Ok(id)
    }

    /// 删除草稿：只删本地记录，不访问服务器。
    pub fn delete_draft(&self, draft_id: &str) -> Result<()> {
        let row = self.store.get_draft(draft_id)?;
        self.store.delete_draft(draft_id)?;
        if let Some(row) = row {
            if let Some(folder_id) = self.drafts_folder_id(&row.draft.account_id) {
                self.sink.emit(Event::Changed(ChangedEvent {
                    account_id: row.draft.account_id.clone(),
                    folder_ids: vec![folder_id],
                }));
            }
        }
        Ok(())
    }
}

/// 授权进行中的标记，离开作用域时清除（成功、失败、取消都会清除）。
struct OAuthActiveGuard<'a>(&'a AtomicBool);

impl Drop for OAuthActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// 把 `账号:路径` 形式的文件夹 id 还原为服务器路径。
fn strip_folder_prefix(account_id: &str, folder_id: &str) -> String {
    let prefix = format!("{account_id}:");
    folder_id.strip_prefix(&prefix).unwrap_or(folder_id).to_string()
}

/// 读取草稿附件（本地路径）。任何一个读不到都报错，避免静默丢附件。
pub(crate) fn read_draft_files(draft: &Draft) -> Result<Vec<OutgoingFile>> {
    let mut files = Vec::new();
    for a in &draft.attachments {
        let data = std::fs::read(&a.path).map_err(|e| Error::msg(format!("读取附件失败 {}：{e}", a.filename)))?;
        files.push(OutgoingFile { filename: a.filename.clone(), mime_type: guess_mime(&a.filename), data });
    }
    Ok(files)
}

/// 服务器头部是否为 multipart/mixed（有附件的常见结构）。用于列表回形针图标的首次判断，正文打开后会精确修正。
fn looks_multipart_mixed(header: &[u8]) -> bool {
    String::from_utf8_lossy(header).to_ascii_lowercase().contains("multipart/mixed")
}

struct LocalFlag {
    value: bool,
    /// 还在排队 / 执行中的远程操作数
    inflight: u32,
    /// 全部成功提交的时间
    done_at: Option<Instant>,
}

/// 同步开始前还没提交完的标记，服务器返回的是旧值，用本地值盖回去。
fn keep_local_flags(local: &HashMap<(String, &'static str), LocalFlag>, m: &mut StoredMessage, since: Instant) {
    for (flag, field) in [
        ("\\Seen", &mut m.summary.seen),
        ("\\Flagged", &mut m.summary.flagged),
        ("\\Answered", &mut m.summary.answered),
    ] {
        if let Some(f) = local.get(&(m.summary.id.clone(), flag)) {
            if f.done_at.map_or(true, |t| t >= since) {
                *field = f.value;
            }
        }
    }
}

fn apply_flags(m: &mut StoredMessage, f: RemoteFlags) {
    m.summary.seen = f.seen;
    m.summary.flagged = f.flagged;
    m.summary.answered = f.answered;
}

fn palette_color(seed: &str) -> String {
    const COLORS: [&str; 8] = ["#0090ff", "#e5484d", "#30a46c", "#f76b15", "#12a594", "#ffb224", "#0053ce", "#ce2c31"];
    let n = seed.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    COLORS[n % COLORS.len()].to_string()
}

fn guess_mime(filename: &str) -> String {
    let ext = filename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "application/octet-stream",
    }
    .to_string()
}

#[allow(dead_code)]
fn _assert_send(_: &HashSet<u8>) {}
