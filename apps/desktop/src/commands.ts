// 命令面板（⌘K / 「全部操作」）的动作表。id 与执行方式：
// - 应用级动作（不需要选中邮件或与菜单栏共用）：App.tsx 的 menuActions 里同名 id 执行；
// - 阅读区动作（print、copy-*、export-*、resend、block-*、spam、quick-reply 等）：派发 `mail:reader-cmd` 事件，由 Reader.tsx 的 runCommand 执行。
// 「移动到…」由 CommandPalette 按当前账号的文件夹动态生成（id = move:<folderId>）。
import type { TranslationKey } from "./i18n";
import type { IconName } from "./components/Icon";

export interface CommandDef {
  id: string;
  label: TranslationKey;
  icon: IconName;
  /** 快捷键提示（仅显示） */
  keys?: string;
  /** 需要有当前邮件才显示 */
  needsMessage?: boolean;
}

export const COMMANDS: CommandDef[] = [
  { id: "reply", label: "toolReply", icon: "reply", keys: "R", needsMessage: true },
  { id: "reply-all", label: "toolReplyAll", icon: "replyAll", keys: "A", needsMessage: true },
  { id: "forward", label: "toolForward", icon: "forward", keys: "F", needsMessage: true },
  { id: "resend", label: "rmResend", icon: "send", needsMessage: true },
  { id: "quick-reply", label: "toolQuickReply", icon: "reply", needsMessage: true },
  { id: "archive", label: "toolArchive", icon: "check", keys: "E", needsMessage: true },
  { id: "delete", label: "toolTrash", icon: "trash", keys: "⌫", needsMessage: true },
  { id: "mark-unread", label: "toolMarkUnread", icon: "circle", keys: "U", needsMessage: true },
  { id: "pin", label: "toolPin", icon: "pin", keys: "P", needsMessage: true },
  { id: "star", label: "toolStar", icon: "star", keys: "S", needsMessage: true },
  { id: "snooze", label: "toolSnooze", icon: "clock", keys: "H", needsMessage: true },
  { id: "spam", label: "rmSpam", icon: "shieldAlert", needsMessage: true },
  { id: "block-address", label: "cmdBlockAddress", icon: "block", needsMessage: true },
  { id: "block-domain", label: "cmdBlockDomain", icon: "block", needsMessage: true },
  { id: "print", label: "rmPrintDo", icon: "print", keys: "⌘P", needsMessage: true },
  { id: "export-pdf", label: "rmPrintPdf", icon: "upload", needsMessage: true },
  { id: "copy-markdown", label: "cmdCopyMarkdown", icon: "copy", needsMessage: true },
  { id: "copy-text", label: "cmdCopyText", icon: "copy", needsMessage: true },
  { id: "copy-link", label: "rmCopyLink", icon: "link", needsMessage: true },
  { id: "export-eml", label: "rmExportEml", icon: "upload", needsMessage: true },
  { id: "export-html", label: "rmExportHtml", icon: "upload", needsMessage: true },
  { id: "compose", label: "cmdCompose", icon: "compose", keys: "⌘N" },
  { id: "sync", label: "syncNow", icon: "sync", keys: "⌘R" },
  { id: "add-account", label: "addAccount", icon: "user" },
  { id: "find", label: "search", icon: "search", keys: "/" },
  { id: "toggle-theme", label: "toggleTheme", icon: "sun", keys: "⇧⌘L" },
  { id: "zoom-in", label: "cmdZoomIn", icon: "maximize", keys: "⌘+" },
  { id: "zoom-out", label: "cmdZoomOut", icon: "minimize", keys: "⌘-" },
  { id: "zoom-reset", label: "cmdZoomReset", icon: "dot", keys: "⌘0" },
  { id: "toggle-sidebar", label: "cmdToggleSidebar", icon: "sidebar", keys: "⌥⌘S" },
  { id: "settings", label: "settings", icon: "settings", keys: "⌘," },
  { id: "shortcuts", label: "shortcutsTitle", icon: "keyboard", keys: "?" },
];

/** 阅读区命令的事件名（detail 为命令 id） */
export const READER_CMD_EVENT = "mail:reader-cmd";
/** 打开命令面板的事件 */
export const PALETTE_EVENT = "mail:palette";
