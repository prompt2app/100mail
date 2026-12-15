// 与 DESIGN.md「数据类型」一一对应（Rust 端 serde camelCase）。改这里必须同步 DESIGN.md。

export type Id = string;

export interface ServerConfig {
  host: string;
  port: number;
  security: "tls" | "starttls" | "none";
}

export type AuthType = "password" | "oauth2";

export interface Account {
  id: Id;
  email: string;
  displayName: string;
  color: string;
  imap: ServerConfig;
  smtp: ServerConfig;
  username: string;
  signature: string; // HTML
  authType: AuthType; // 旧数据默认 password
  status: "ok" | "syncing" | "error";
  lastError?: string;
  lastSyncAt?: number;
  /** 第 37 节：是否启用（停用后不同步，聚合视图/搜索/角标/写信/命令行都不含它） */
  enabled: boolean;
}

export interface ProviderPreset {
  id: string;
  name: string;
  domains: string[];
  imap: ServerConfig;
  smtp: ServerConfig;
  helpUrl?: string;
  authHint: string;
  oauthProvider?: "gmail";
}

export type FolderRole = "inbox" | "sent" | "drafts" | "trash" | "junk" | "archive" | "all" | "other";

export interface Folder {
  id: Id;
  accountId: Id;
  name: string;
  path: string;
  role: FolderRole;
  unread: number;
  total: number;
}

export interface Address {
  name?: string;
  email: string;
}

/** 通讯录里的人：收发邮件时自动记下，count = 往来次数 */
export interface Contact {
  email: string;
  name?: string;
  count: number;
}

/** 通讯录窗口里的一个来源：某个邮箱账号在服务器上的通讯录（LHZP-3542） */
export interface AddressBookSource {
  accountId: Id;
  accountEmail: string;
  contacts: Address[];
  /** 上次成功同步的时间（毫秒） */
  syncedAt: number | null;
  /** 上次同步失败的原因 */
  error: string | null;
}

/** 写信时的通讯录窗口：最近联系人 + 各邮箱服务器上的通讯录 */
export interface AddressBook {
  recent: Contact[];
  sources: AddressBookSource[];
}

export interface MessageSummary {
  id: Id;
  accountId: Id;
  folderId: Id;
  threadId: Id;
  subject: string;
  from: Address;
  to: Address[];
  cc: Address[];
  date: number;
  snippet: string;
  seen: boolean;
  flagged: boolean;
  pinned: boolean;
  answered: boolean;
  hasAttachments: boolean;
  snoozeUntil?: number;
  threadCount: number;
}

export interface Attachment {
  id: Id;
  filename: string;
  mimeType: string;
  size: number;
  inline: boolean;
  contentId?: string;
}

export interface MessageDetail extends MessageSummary {
  replyTo: Address[];
  bcc: Address[];
  messageIdHeader?: string;
  inReplyTo?: string;
  references: string[];
  html?: string;
  text?: string;
  hasRemoteImages: boolean;
  attachments: Attachment[];
}

export type MailboxRef =
  | { kind: "role"; role: FolderRole; accountId?: Id } // 无 accountId = 统一视图
  | { kind: "folder"; folderId: Id }
  | { kind: "pinned"; accountId?: Id }
  | { kind: "snoozed" }
  | { kind: "flagged" }
  | { kind: "everything"; accountId?: Id } // 搜索用：全部邮件（第三轮 §29）
  | { kind: "scheduled" };

export interface ListQuery {
  mailbox: MailboxRef;
  search?: string;
  unreadOnly?: boolean;
  offset: number;
  limit: number;
  threaded: boolean;
}

export interface ListResult {
  items: MessageSummary[];
  total: number;
}

export interface Draft {
  id?: Id;
  accountId: Id;
  to: Address[];
  cc: Address[];
  bcc: Address[];
  subject: string;
  html: string;
  text?: string;
  attachments: { path: string; filename: string; size: number }[];
  inReplyTo?: string;
  references: string[];
  replyToMessageId?: Id;
  forwardAttachmentsFrom?: Id;
}

export interface OutboxItem {
  id: Id;
  draft: Draft;
  sendAt: number;
  status: "pending" | "sending" | "failed" | "sent" | "cancelled";
  error?: string;
}

// 第二轮：归档撤销 / 黑名单
export interface MoveResult {
  undoToken: Id | null;
  moved: number;
}

// 第三轮：按日期归档。count 不含被跳过的置顶；skippedPinned 为范围内被跳过的置顶数
export interface DateCount {
  count: number;
  skippedPinned: number;
}

/** 按日期归档的范围（毫秒时间戳，本地时区边界由前端算好）：after 含、before 不含 */
export interface DateRange {
  after?: number;
  before?: number;
}

export type BlockScope = "address" | "domain";
export type BlockAction = "trash" | "junk" | "delete";

export interface BlockRule {
  id: Id;
  pattern: string;
  accountId?: Id;
  createdAt: number;
  hits: number;
  lastHitAt?: number;
}

// 第 38 节：收件规则。条件之间是「且」，至少填一个。
export interface RuleConditions {
  /** 发件人地址 a@x.com */
  fromAddress?: string;
  /** 发件人域名 x.com（不带 @），命中子域名 */
  fromDomain?: string;
  /** 主题包含（不区分大小写） */
  subjectContains?: string;
}

/** newFolder 只用于保存请求：后端编码名字、在涉及的账号里创建后存成 folder */
export type RuleAction =
  | { kind: "folder"; path: string }
  | { kind: "newFolder"; name: string }
  | { kind: "archive" }
  | { kind: "markRead" }
  | { kind: "trash" };

export interface MailRule {
  id: Id;
  conditions: RuleConditions;
  action: RuleAction;
  /** 空 = 所有账号 */
  accountId?: Id;
  enabled: boolean;
  createdAt: number;
  hits: number;
  lastHitAt?: number;
}

export interface RuleSaveResult {
  rule: MailRule;
  /** 「同时处理已收到的」实际处理的封数 */
  affected: number;
}

export interface BlockLogEntry {
  id: Id;
  ruleId: Id;
  accountId: Id;
  from: string;
  subject: string;
  date: number;
  action: BlockAction;
  restored: boolean;
  messageIdHeader?: string;
  destFolderId?: Id;
}

export interface BlockPreview {
  pattern: string;
  scope: BlockScope;
  existingCount: number;
}

export interface BlockImportResult {
  added: number;
  existing: number;
  invalid: string[];
}

/** 检查新版本的结果（后端 mail_core::update::UpdateInfo） */
export interface UpdateInfo {
  current: string;
  latest: string;
  newer: boolean;
  notes: string[];
  publishedAt: string;
  downloadUrl: string;
  pageUrl: string;
}

export interface Settings {
  undoSendSeconds: number; // 0/5/10/20/30，默认 0（直接发送）
  threaded: boolean;
  loadRemoteImages: "never" | "ask" | "always";
  theme: "system" | "light" | "dark";
  language: import("./i18n").Lang;
  markReadOnOpen: boolean;
  notifications: boolean;
  uiScale: "small" | "standard" | "large";
  blockAction: BlockAction;
  /** 显示发件人图标（第三轮 §15，默认 true） */
  showSenderIcons: boolean;
  /** 回复 / 回复全部 / 转发 默认打开方式：小窗 / 小窗放大 / 写信窗口（默认小窗） */
  replyView: "quick" | "expanded" | "window";
  /** 隐藏程序坞图标（仅 macOS）：改用菜单栏图标，关窗口后在后台继续收信 */
  hideDockIcon?: boolean;
  /** 自动检查新版本（默认开） */
  autoCheckUpdate?: boolean;
  /** 同步多少邮件：最近 300 封 / 最近 3 个月 / 全部（默认全部，超出 300 封的在后台慢慢补） */
  syncRange?: "recent" | "months3" | "all";
  /** 侧栏里隐藏的固定项（右键隐藏、设置 → 通用 → 侧栏 里再打开） */
  /** 值是 NavItemKey，或 `folder:<文件夹 id>`（隐藏同步下来的文件夹） */
  hiddenNav?: string[];
}

/** 侧栏「更多」里可以隐藏的固定项 */
export type NavItemKey = "snoozed" | "flagged" | "scheduled" | "trash" | "junk" | "contacts";
export const hiddenFolderKey = (folderId: string) => `folder:${folderId}`;
export const NAV_ITEM_KEYS: NavItemKey[] = ["snoozed", "flagged", "scheduled", "trash", "junk", "contacts"];

// ---- 事件载荷 ----
export interface ChangedPayload {
  accountId: Id;
  folderIds: Id[];
}

export interface NewMailPayload {
  accountId: Id;
  count: number;
  latest: MessageSummary;
  /** 最多 3 封的摘要（按日期从新到旧），用于逐封系统通知；旧版本后端不发，缺省视为只有 latest */
  items?: MessageSummary[];
}

/** 点系统通知后由后端发来：打开这封邮件（前端切到能看到它的视图再打开正文） */
export interface OpenMessagePayload {
  accountId: Id;
  messageId: Id;
}

export interface OpFailedPayload {
  message: string;
}

export interface BlockedPayload {
  count: number;
}

export interface OAuthPayload {
  provider: "gmail";
  stage: "waiting" | "exchanging" | "done" | "failed";
  message?: string;
}

/** 授权码向导支持的服务商（第二轮 §13）。 */
export type AuthProviderId = "qq" | "163" | "126";

/** 连接检查清单的一步（后端 mail://account-step）。 */
export interface AccountStepPayload {
  step: "imap" | "smtp" | "folders";
  status: "running" | "ok" | "failed";
  hint?: "auth" | "imapOff" | "network" | "other";
  message?: string;
}

/** 内嵌登录窗口回传的授权码（后端 mail://auth-code）。 */
export interface AuthCodePayload {
  code: string;
  provider: AuthProviderId;
}

export interface AddAccountInput {
  email: string;
  displayName: string;
  username: string;
  password: string;
  imap: ServerConfig;
  smtp: ServerConfig;
}

// ---- 命令行授权（第 36 节，设置 → AI 智能体）----
/** 只读：accounts/list/search/show；可整理：+archive/mark-read/mark-unread/sync；可发送：+send/reply */
export type CliLevel = "read" | "organize" | "send";
/** 存数据库 kv 表 cli_access；命令行每次执行先读它。 */
export interface CliAccess {
  enabled: boolean;
  accounts: Id[];
  level: CliLevel;
}
export interface CliStatus {
  /** 包里是否带了命令行可执行文件 */
  bundled: boolean;
  binaryPath: string | null;
  /** ~/.local/bin/100mail */
  linkPath: string;
  installed: boolean;
  inPath: boolean;
  example: string;
}
