//! 数据类型，与 DESIGN.md「数据类型」一一对应（serde camelCase）。

use serde::{Deserialize, Serialize};

pub type Id = String;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    Tls,
    Starttls,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountStatus {
    Ok,
    Syncing,
    Error,
}

/// 账号登录方式（第二轮）。旧数据没有该字段时默认 password。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthType {
    #[default]
    Password,
    #[serde(rename = "oauth2")]
    OAuth2,
}

/// 支持一键授权（OAuth2）的服务商（第二轮）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OAuthProvider {
    Gmail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: Id,
    pub email: String,
    pub display_name: String,
    pub color: String,
    pub imap: ServerConfig,
    pub smtp: ServerConfig,
    pub username: String,
    pub signature: String,
    #[serde(default)]
    pub auth_type: AuthType,
    pub status: AccountStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<i64>,
    /// 第 37 节：是否启用。停用后不同步、不出现在聚合视图/搜索/归档/写信发件人/角标/命令行中；数据与授权码保留。
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPreset {
    pub id: String,
    pub name: String,
    pub domains: Vec<String>,
    pub imap: ServerConfig,
    pub smtp: ServerConfig,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help_url: Option<String>,
    pub auth_hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_provider: Option<OAuthProvider>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderRole {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Junk,
    Archive,
    All,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: Id,
    pub account_id: Id,
    pub name: String,
    pub path: String,
    pub role: FolderRole,
    pub unread: i64,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub id: Id,
    pub account_id: Id,
    pub folder_id: Id,
    pub thread_id: Id,
    pub subject: String,
    pub from: Address,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub date: i64,
    pub snippet: String,
    pub seen: bool,
    pub flagged: bool,
    pub pinned: bool,
    pub answered: bool,
    pub has_attachments: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snooze_until: Option<i64>,
    pub thread_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: Id,
    pub filename: String,
    pub mime_type: String,
    pub size: i64,
    pub inline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetail {
    #[serde(flatten)]
    pub summary: MessageSummary,
    pub reply_to: Vec<Address>,
    pub bcc: Vec<Address>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id_header: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub has_remote_images: bool,
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MailboxRef {
    /// 角色视图：无 account_id 为统一视图；有则只看该账号的该角色文件夹（没有则为空）。
    Role {
        role: FolderRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<Id>,
    },
    Folder { folder_id: Id },
    Pinned {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<Id>,
    },
    /// 全部邮件（搜索用，不限文件夹）；account_id 有值时只限该账号。
    Everything {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<Id>,
    },
    Snoozed,
    Flagged,
    Scheduled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub mailbox: MailboxRef,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub unread_only: bool,
    pub offset: i64,
    pub limit: i64,
    pub threaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListResult {
    pub items: Vec<MessageSummary>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftAttachment {
    pub path: String,
    pub filename: String,
    pub size: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Id>,
    pub account_id: Id,
    #[serde(default)]
    pub to: Vec<Address>,
    #[serde(default)]
    pub cc: Vec<Address>,
    #[serde(default)]
    pub bcc: Vec<Address>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub attachments: Vec<DraftAttachment>,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub reply_to_message_id: Option<Id>,
    #[serde(default)]
    pub forward_attachments_from: Option<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutboxStatus {
    Pending,
    Sending,
    Failed,
    Sent,
    /// 已撤回（前端据此从发件箱列表移除，不当作发送失败）。
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxItem {
    pub id: Id,
    pub draft: Draft,
    pub send_at: i64,
    pub status: OutboxStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteImagePolicy {
    Never,
    Ask,
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiScale {
    Small,
    Standard,
    Large,
}

/// 同步多少邮件：最近 300 封 / 最近 3 个月 / 全部。超出初次同步那 300 封的部分在后台慢慢补；
/// 「全部」也受邮箱服务器自己的设置限制（如腾讯企业邮箱「收取最近 1 年的邮件」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SyncRange {
    #[serde(rename = "recent")]
    Recent,
    #[serde(rename = "months3")]
    Months3,
    #[default]
    #[serde(rename = "all")]
    All,
}

/// 回复 / 回复全部 / 转发 默认打开方式（用户 12-05）：小窗 / 小窗放大 / 独立写信窗口。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplyView {
    #[default]
    Quick,
    Expanded,
    Window,
}

/// 黑名单拦截动作（第二轮）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockAction {
    /// 移到废纸篓（服务器也移，可恢复）。
    Trash,
    /// 移到垃圾邮件。
    Junk,
    /// 彻底删除（\Deleted + EXPUNGE，不可恢复）。
    Delete,
}

/// 黑名单规则的范围：地址或整个域名（第二轮）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockScope {
    Address,
    Domain,
}

/// 黑名单规则（第二轮）。pattern 已归一化：`spam@xx.com` 或 `@xx.com`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockRule {
    pub id: Id,
    pub pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Id>,
    pub created_at: i64,
    pub hits: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_hit_at: Option<i64>,
}

/// 拦截记录（第二轮）。message_id_header / dest_folder_id 用于恢复。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockLogEntry {
    pub id: Id,
    pub rule_id: Id,
    pub account_id: Id,
    pub from: String,
    pub subject: String,
    pub date: i64,
    pub action: BlockAction,
    pub restored: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id_header: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest_folder_id: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockPreview {
    pub pattern: String,
    pub scope: BlockScope,
    /// applyExisting 会影响的已有邮件数。
    pub existing_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockImportResult {
    pub added: i64,
    pub existing: i64,
    /// 无法识别的原始行。
    pub invalid: Vec<String>,
}

/// block_senders 的返回值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockSendersResult {
    pub rule: BlockRule,
    pub affected: i64,
}

/// 收件规则的条件（第 38 节）。填了的条件全部满足才命中；至少填一个。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleConditions {
    /// 发件人地址，归一化后的 `a@x.com`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_address: Option<String>,
    /// 发件人域名，归一化后的 `x.com`（不带 @），命中该域名及其子域名。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_domain: Option<String>,
    /// 主题包含的关键词（不区分大小写）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject_contains: Option<String>,
}

/// 收件规则的动作（第 38 节）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RuleAction {
    /// 移到指定文件夹（IMAP 路径，按账号解析；账号里没有时在服务器上创建）。
    Folder { path: String },
    /// 只用于保存请求：「新建文件夹…」，名字由后端编码、在涉及的账号里创建后转成 Folder。存进库的不会是它。
    NewFolder { name: String },
    /// 归档（与 archive 命令同一目标文件夹解析）。
    Archive,
    /// 标为已读（留在收件箱）。
    MarkRead,
    /// 移到废纸篓。
    Trash,
}

/// 收件规则（第 38 节）。accountId 为空 = 所有账号。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailRule {
    pub id: Id,
    pub conditions: RuleConditions,
    pub action: RuleAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Id>,
    pub enabled: bool,
    pub created_at: i64,
    /// 已处理的邮件数（新邮件命中 + 「同时处理已收到的」）。
    pub hits: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_hit_at: Option<i64>,
}

/// add_rule / update_rule 的结果：affected 为「同时处理已收到的」实际处理的封数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSaveResult {
    pub rule: MailRule,
    pub affected: i64,
}

/// 归档结果（第二轮）。moved = 0 时 undo_token 为 None。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveResult {
    pub undo_token: Option<Id>,
    pub moved: i64,
}

/// 按日期批量归档的范围（毫秒时间戳）：`after` 含边界（date >= after），`before` 不含（date < before）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DateRange {
    pub before: Option<i64>,
    pub after: Option<i64>,
    pub skip_pinned: bool,
}

/// 按日期统计的结果：`count` 不含被跳过的置顶，`skipped_pinned` 为范围内被跳过的置顶数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DateCount {
    pub count: i64,
    pub skipped_pinned: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub undo_send_seconds: i64,
    pub threaded: bool,
    pub load_remote_images: RemoteImagePolicy,
    pub theme: ThemeMode,
    pub language: String,
    pub mark_read_on_open: bool,
    pub notifications: bool,
    /// 界面大小（第二轮）：基准字号 13 / 15 / 17px。
    pub ui_scale: UiScale,
    /// 黑名单拦截动作（第二轮）。
    pub block_action: BlockAction,
    /// 显示发件人图标（round2 §15，默认开；关闭后界面不请求任何发件人网站）。
    pub show_sender_icons: bool,
    /// 回复邮件默认打开方式（默认小窗）。
    pub reply_view: ReplyView,
    /// 隐藏程序坞图标（仅 macOS）：开启后只在菜单栏显示图标，关窗口后在后台继续收信。
    pub hide_dock_icon: bool,
    /// 自动检查新版本（启动后和每 12 小时查一次 Gitee / GitHub 的最新发行版，有新版在侧栏提示）。
    pub auto_check_update: bool,
    /// 同步多少邮件（默认全部，在后台补齐）。
    pub sync_range: SyncRange,
    /// 侧栏里隐藏的固定项（右键隐藏、设置里再打开）：snoozed / flagged / scheduled / trash / junk / contacts。
    pub hidden_nav: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            // 用户要求「直接发送」：默认不再有撤回等待（可在 设置 → 通用 里改回 5/10/20/30 秒）
            undo_send_seconds: 0,
            threaded: true,
            load_remote_images: RemoteImagePolicy::Ask,
            theme: ThemeMode::System,
            language: "zh".into(),
            mark_read_on_open: true,
            notifications: true,
            ui_scale: UiScale::Standard,
            block_action: BlockAction::Trash,
            show_sender_icons: true,
            reply_view: ReplyView::Quick,
            hide_dock_icon: false,
            auto_check_update: true,
            sync_range: SyncRange::All,
            hidden_nav: Vec::new(),
        }
    }
}

/// 通讯录里的一个人：收发邮件时自动记下，count 是往来次数（排序用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub email: String,
    pub name: Option<String>,
    pub count: i64,
}

/// 通讯录窗口里的一个来源：某个邮箱账号在服务器上的通讯录（LHZP-3542）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressBookSource {
    pub account_id: Id,
    pub account_email: String,
    pub contacts: Vec<Address>,
    /// 上次成功同步的时间（毫秒）；从没同步过为 None
    pub synced_at: Option<i64>,
    /// 上次同步失败的原因（成功后清空）
    pub error: Option<String>,
}

/// 写信时的通讯录窗口：最近联系人（本机自动记的）+ 各邮箱服务器上的通讯录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressBook {
    pub recent: Vec<Contact>,
    pub sources: Vec<AddressBookSource>,
}

/// 添加账号时的输入（不含密码，密码单独传入并只存钥匙串）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    pub email: String,
    pub display_name: String,
    pub username: String,
    pub imap: ServerConfig,
    pub smtp: ServerConfig,
}

/// 事件载荷（DESIGN.md「事件」）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedEvent {
    pub account_id: Id,
    pub folder_ids: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMailEvent {
    pub account_id: Id,
    /// 本轮同步拉到的新邮件总数（未读、收件箱、6 小时内、未被拦截）。
    pub count: i64,
    /// 最新的一封（兼容旧前端，保持不变）。
    pub latest: MessageSummary,
    /// 最多 `NEW_MAIL_ITEMS` 封的摘要，按日期从新到旧，用于逐封系统通知。
    /// 旧版本发来的事件没有此字段，反序列化为空，接收方应退回到只用 latest + count。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<MessageSummary>,
}

/// 一次同步里最多逐封发系统通知的封数，超出部分合并成一条「另外 N 封新邮件」。
pub const NEW_MAIL_ITEMS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpFailedEvent {
    pub message: String,
}


/// 黑名单拦截事件（第二轮）：一次同步中被拦截的邮件数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedEvent {
    pub count: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OAuthStage {
    Waiting,
    Exchanging,
    Done,
    Failed,
}

/// 一键授权进度事件（第二轮）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OauthEvent {
    pub provider: OAuthProvider,
    pub stage: OAuthStage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
