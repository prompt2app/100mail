// 唯一的后端入口。每个 DESIGN.md 命令一个函数；事件订阅也在这里。
// 运行在 Tauri 里走 invoke/listen；浏览器（无 __TAURI_INTERNALS__）走 mock.ts。
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { openUrl as openExternalUrl } from "@tauri-apps/plugin-opener";
import { mockInvoke, mockListen } from "./mock";
import type { Lang } from "./i18n";
import type {
  AccountStepPayload,
  AddressBook,
  AuthCodePayload,
  AuthProviderId,
  DateCount,
  DateRange,
  MailboxRef,
  BlockImportResult,
  BlockLogEntry,
  BlockPreview,
  BlockRule,
  BlockScope,
  BlockedPayload,
  MailRule,
  RuleAction,
  RuleConditions,
  RuleSaveResult,
  MoveResult,
  OAuthPayload,
  Account,
  AddAccountInput,
  Address,
  ChangedPayload,
  Draft,
  Folder,
  Id,
  ListQuery,
  ListResult,
  MessageDetail,
  NewMailPayload,
  OpenMessagePayload,
  OpFailedPayload,
  OutboxItem,
  ProviderPreset,
  Settings,
  ServerConfig,
  CliAccess,
  CliStatus, Contact, UpdateInfo } from "./types";

export const isTauri = (): boolean => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) return (await mockInvoke(cmd, args)) as T;
  return invoke<T>(cmd, args);
}

// ---------------------------------------------------------------------------
// 账号
// ---------------------------------------------------------------------------
export const listProviders = () => call<ProviderPreset[]>("list_providers");
export const detectProvider = (email: string) => call<ProviderPreset | null>("detect_provider", { email });
export const testAccount = (input: {
  email: string;
  username: string;
  password: string;
  imap: ServerConfig;
  smtp: ServerConfig;
}) => call<void>("test_account", { ...input });
export const addAccount = (input: AddAccountInput) => call<Account>("add_account", { ...input });
export const updateAccount = (account: Account, password?: string) =>
  call<Account>("update_account", { account, password });
export const removeAccount = (accountId: Id) => call<void>("remove_account", { accountId });
export const listAccounts = () => call<Account[]>("list_accounts");
export const listFolders = (accountId?: Id) => call<Folder[]>("list_folders", { accountId });
export const createFolder = (accountId: Id, name: string) => call<Folder>("create_folder", { accountId, name });
export const deleteFolder = (folderId: Id) => call<void>("delete_folder", { folderId });
export const syncNow = (accountId?: Id) => call<void>("sync_now", { accountId });

// ---------------------------------------------------------------------------
// 邮件
// ---------------------------------------------------------------------------
export const listMessages = (query: ListQuery) => call<ListResult>("list_messages", { query });
export const getThread = (threadId: Id) => call<MessageDetail[]>("get_thread", { threadId });
export const getMessage = (messageId: Id) => call<MessageDetail>("get_message", { messageId });
export const loadRemoteImages = (messageId: Id) => call<string>("load_remote_images", { messageId });
export const setSeen = (messageIds: Id[], seen: boolean) => call<void>("set_seen", { messageIds, seen });
/** 当前视图里的未读邮件全部标为已读（不受分页限制），返回标记数量 */
export const markAllRead = (mailbox: MailboxRef, search?: string) => call<number>("mark_all_read", { mailbox, search });
export const setFlagged = (messageIds: Id[], flagged: boolean) => call<void>("set_flagged", { messageIds, flagged });
export const setPinned = (messageIds: Id[], pinned: boolean) => call<void>("set_pinned", { messageIds, pinned });
export const archive = (messageIds: Id[]) => call<MoveResult>("archive", { messageIds });
export const undoMove = (undoToken: Id) => call<void>("undo_move", { undoToken });
/** 第三轮：按日期统计 / 归档（范围 = 当前视图，不受分页限制；见 DESIGN.md「按日期批量归档」） */
export const countByDate = (mailbox: MailboxRef, range: DateRange, skipPinned: boolean) =>
  call<DateCount>("count_by_date", { mailbox, before: range.before, after: range.after, skipPinned });
export const archiveByDate = (mailbox: MailboxRef, range: DateRange, skipPinned: boolean) =>
  call<MoveResult>("archive_by_date", { mailbox, before: range.before, after: range.after, skipPinned });
export const trash = (messageIds: Id[]) => call<void>("trash", { messageIds });
export const moveMessages = (messageIds: Id[], folderId: Id) => call<void>("move_messages", { messageIds, folderId });
export const markSpam = (messageIds: Id[]) => call<void>("mark_spam", { messageIds });
export const snooze = (messageIds: Id[], until: number) => call<void>("snooze", { messageIds, until });
export const unsnooze = (messageIds: Id[]) => call<void>("unsnooze", { messageIds });
export const saveAttachment = (messageId: Id, attachmentId: Id, destPath: string) =>
  call<void>("save_attachment", { messageId, attachmentId, destPath });
export const openAttachment = (messageId: Id, attachmentId: Id) =>
  call<void>("open_attachment", { messageId, attachmentId });

// 第 15 节：原文与导出（见 DESIGN.md「阅读区「更多」菜单与导出」）
export const getRawMessage = (messageId: Id) => call<string>("get_raw_message", { messageId });
/** 导出 .eml / .html 到 destPath（用 pickSavePath 选路径）；PDF 走打印，不经这里。 */
export const exportMessage = (messageId: Id, format: "eml" | "html", destPath: string) =>
  call<void>("export_message", { messageId, format, destPath });

// ---------------------------------------------------------------------------
// 草稿 / 发送
// ---------------------------------------------------------------------------
export const saveDraft = (draft: Draft) => call<Id>("save_draft", { draft });
export const getDraft = (draftId: Id) => call<Draft | null>("get_draft", { draftId });
export const deleteDraft = (draftId: Id) => call<void>("delete_draft", { draftId });
export const sendMail = (draft: Draft, sendAt?: number) => call<OutboxItem>("send", { draft, sendAt });
export const cancelSend = (outboxId: Id) => call<Draft>("cancel_send", { outboxId });
export const listOutbox = () => call<OutboxItem[]>("list_outbox");
export const retrySend = (outboxId: Id) => call<void>("retry_send", { outboxId });
export const checkUpdate = () => call<UpdateInfo>("check_update");
/** 菜单「检查更新」 */
export const onCheckUpdate = (cb: () => void) => subscribe<null>("update://check", () => cb());
export const listContacts = (query: string) => call<Contact[]>("list_contacts", { query });
export const deleteContact = (email: string) => call<void>("delete_contact", { email });
export const searchContacts = (prefix: string) => call<Address[]>("search_contacts", { prefix });
/** 写信时的通讯录窗口数据（只读本地） */
export const getAddressBook = () => call<AddressBook>("address_book");
/** 从邮箱服务器同步通讯录；force=false 时最近 6 小时同步过的跳过。返回同步了几个账号 */
export const syncAddressBooks = (force: boolean) => call<number>("sync_address_books", { force });

// ---------------------------------------------------------------------------
// 设置
// ---------------------------------------------------------------------------
export const getSettings = () => call<Settings>("get_settings");
export const setSettings = (settings: Settings) => call<Settings>("set_settings", { settings });
/** 开机启动：状态以系统为准，不存在设置里 */
export const getAutostart = () => call<boolean>("get_autostart");
export const setAutostart = (enabled: boolean) => call<boolean>("set_autostart", { enabled });

// ---------------------------------------------------------------------------
// 命令行（第 36 节，设置 → AI 智能体）
// ---------------------------------------------------------------------------
export const getCliAccess = () => call<CliAccess>("get_cli_access");
export const setCliAccess = (access: CliAccess) => call<CliAccess>("set_cli_access", { access });
export const getCliStatus = () => call<CliStatus>("get_cli_status");
export const installCli = () => call<CliStatus>("install_cli");

// ---------------------------------------------------------------------------
// 黑名单（第二轮）
// ---------------------------------------------------------------------------
// 第 37 节：启用 / 停用账号
export const setAccountEnabled = (accountId: Id, enabled: boolean) => call<Account>("set_account_enabled", { accountId, enabled });

export const listBlocklist = () => call<BlockRule[]>("list_blocklist");
export const addBlockRule = (pattern: string, accountId?: Id) => call<BlockRule>("add_block_rule", { pattern, accountId });
export const importBlockRules = (lines: string[], accountId?: Id) =>
  call<BlockImportResult>("import_block_rules", { lines, accountId });
export const removeBlockRule = (ruleId: Id) => call<void>("remove_block_rule", { ruleId });

// 第 38 节：收件规则
export const listRules = () => call<MailRule[]>("list_rules");
export const addRule = (input: { conditions: RuleConditions; action: RuleAction; accountId?: Id; applyExisting: boolean }) =>
  call<RuleSaveResult>("add_rule", input);
export const updateRule = (rule: MailRule, applyExisting: boolean) => call<RuleSaveResult>("update_rule", { rule, applyExisting });
export const removeRule = (ruleId: Id) => call<void>("remove_rule", { ruleId });
/** 调整收件规则顺序：ruleIds 从上到下，上面的先执行 */
export const reorderRules = (ruleIds: Id[]) => call<void>("reorder_rules", { ruleIds });
export const previewRule = (conditions: RuleConditions, accountId?: Id) => call<number>("preview_rule", { conditions, accountId });
export const previewBlock = (messageIds: Id[], scope: BlockScope) =>
  call<BlockPreview>("preview_block", { messageIds, scope });
export const blockSenders = (messageIds: Id[], scope: BlockScope, applyExisting: boolean, accountId?: Id) =>
  call<{ rule: BlockRule; affected: number }>("block_senders", { messageIds, scope, applyExisting, accountId });
export const listBlockLog = (limit: number) => call<BlockLogEntry[]>("list_block_log", { limit });
export const restoreBlocked = (logId: Id, removeRule = true) => call<void>("restore_blocked", { logId, removeRule });

// ---------------------------------------------------------------------------
// 一键授权（第二轮）
// ---------------------------------------------------------------------------
export const oauthConfigured = (provider: "gmail") => call<boolean>("oauth_configured", { provider });
export const oauthStart = (provider: "gmail") => call<Account>("oauth_start", { provider });
export const oauthCancel = () => call<void>("oauth_cancel");
export const readClipboardAuthCode = () => call<string | null>("read_clipboard_auth_code");
// 发件人图标（第三轮 §15）：按域名取 data URL，失败/公共域名返回 null
export const getSenderIcon = (domain: string) => call<string | null>("get_sender_icon", { domain });
// 授权码向导（第二轮 §13）：内嵌登录窗口 + 分步连接检测
export const openAuthWindow = (provider: AuthProviderId, lang: Lang) =>
  call<void>("open_auth_window", { provider, lang });
export const closeAuthWindow = () => call<void>("close_auth_window");
export const testAccountSteps = (input: AddAccountInput) => call<Account>("test_account_steps", { ...input });

// ---------------------------------------------------------------------------
// 事件（后端 → 前端）。返回取消订阅函数。
// ---------------------------------------------------------------------------
function subscribe<T>(event: string, cb: (payload: T) => void): () => void {
  if (!isTauri()) return mockListen<T>(event, cb);
  let unlisten: (() => void) | undefined;
  let disposed = false;
  listen<T>(event, (e) => cb(e.payload)).then((fn) => {
    if (disposed) fn();
    else unlisten = fn;
  });
  return () => {
    disposed = true;
    unlisten?.();
  };
}

export const onAccounts = (cb: (accounts: Account[]) => void) => subscribe<Account[]>("mail://accounts", cb);
export const onChanged = (cb: (p: ChangedPayload) => void) => subscribe<ChangedPayload>("mail://changed", cb);
export const onOutbox = (cb: (item: OutboxItem) => void) => subscribe<OutboxItem>("mail://outbox", cb);
export const onNewMail = (cb: (p: NewMailPayload) => void) => subscribe<NewMailPayload>("mail://new-mail", cb);
export const onOpenMessage = (cb: (p: OpenMessagePayload) => void) => subscribe<OpenMessagePayload>("mail://open-message", cb);
export const onOpFailed = (cb: (p: OpFailedPayload) => void) => subscribe<OpFailedPayload>("mail://op-failed", cb);
export const onBlocked = (cb: (p: BlockedPayload) => void) => subscribe<BlockedPayload>("mail://blocked", cb);
export const onOAuth = (cb: (p: OAuthPayload) => void) => subscribe<OAuthPayload>("mail://oauth", cb);
export const onAuthCode = (cb: (p: AuthCodePayload) => void) => subscribe<AuthCodePayload>("mail://auth-code", cb);
export const onAuthWindow = (cb: (p: { state: "opened" | "closed" }) => void) =>
  subscribe<{ state: "opened" | "closed" }>("mail://auth-window", cb);
export const onAccountStep = (cb: (p: AccountStepPayload) => void) => subscribe<AccountStepPayload>("mail://account-step", cb);

// ---------------------------------------------------------------------------
// 系统能力（对话框 / 外部链接 / 拖放 / 通知）。浏览器里给出可用的替代实现。
// ---------------------------------------------------------------------------
export interface PickedFile {
  path: string;
  filename: string;
  size: number;
}

function basename(p: string) {
  return p.split(/[\\/]/).pop() || p;
}

/** 选择要添加为附件的本地文件 */
export async function pickFiles(): Promise<PickedFile[]> {
  if (!isTauri()) {
    return [
      { path: "/mock/附件/项目说明.pdf", filename: "项目说明.pdf", size: 248_000 },
      { path: "/mock/附件/预算表.xlsx", filename: "预算表.xlsx", size: 36_500 },
    ];
  }
  const picked = await openDialog({ multiple: true, directory: false });
  if (!picked) return [];
  const paths = Array.isArray(picked) ? picked : [picked];
  return paths.map((path) => ({ path, filename: basename(path), size: 0 }));
}

/**
 * 编辑器里粘贴了文件：转成附件。
 * 先读系统剪贴板里的真实路径（访达里复制的文件，全部当附件，`native` 为 true）；
 * 拿不到路径时（截图、Windows 等）：图片留给调用方插进正文，其余文件把内容存到数据目录再当附件。
 */
export async function pastedAttachments(files: File[]): Promise<{ picked: PickedFile[]; native: boolean }> {
  const rest = files.filter((f) => !f.type.startsWith("image/"));
  if (!isTauri()) return { picked: rest.map((f) => ({ path: `mock://${f.name}`, filename: f.name, size: f.size })), native: false };
  const paths = await invoke<string[]>("clipboard_file_paths");
  if (paths.length) return { picked: paths.map((path) => ({ path, filename: basename(path), size: 0 })), native: true };
  const picked: PickedFile[] = [];
  for (const f of rest) {
    const data = new Uint8Array(await f.arrayBuffer());
    const path = await invoke<string>("save_pasted_file", data, { headers: { "x-filename": encodeURIComponent(f.name || "file") } });
    picked.push({ path, filename: basename(path), size: f.size });
  }
  return { picked, native: false };
}

/** 选择另存位置 */
export async function pickSavePath(filename: string): Promise<string | null> {
  if (!isTauri()) return `/mock/下载/${filename}`;
  return saveDialog({ defaultPath: filename });
}

/** 把前端错误写进日志文件（仅 Tauri） */
export function frontendLog(message: string): void {
  if (!isTauri()) return;
  invoke("frontend_log", { message }).catch(() => {});
}

/** 程序坞未读角标（仅 Tauri；0 = 清除） */
export async function setDockBadge(count: number): Promise<void> {
  if (!isTauri()) return;
  await invoke("set_dock_badge", { count: count > 0 ? count : null });
}

/** 用系统浏览器打开链接 */
export async function openLink(url: string): Promise<void> {
  if (!isTauri()) {
    window.open(url, "_blank", "noopener");
    return;
  }
  await openExternalUrl(url);
}

/** 订阅窗口文件拖放（仅 Tauri 能拿到真实路径） */
export function onFileDrop(cb: (paths: string[]) => void): () => void {
  if (!isTauri()) return () => {};
  let unlisten: (() => void) | undefined;
  let disposed = false;
  getCurrentWebview()
    .onDragDropEvent((e) => {
      const p = e.payload as { type: string; paths?: string[] };
      if (p.type === "drop" && p.paths?.length) cb(p.paths);
    })
    .then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
  return () => {
    disposed = true;
    unlisten?.();
  };
}

/**
 * 开启「新邮件通知」时申请系统通知权限。
 * 原来用插件的 requestPermission，但桌面端它永远返回 granted、不会弹系统授权窗口，
 * 所以 macOS 上 UNUserNotificationCenter 一直没有授权、通知发不出来。现在交给后端请求真正的授权。
 */
export async function ensureNotificationPermission(): Promise<boolean> {
  if (!isTauri()) return true;
  return invoke<boolean>("request_notification_permission");
}
