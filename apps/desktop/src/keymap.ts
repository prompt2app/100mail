// 可自定义的单键快捷键（设置 → 快捷键）。只管不带 ⌘/⌃/⌥ 的单键动作；⌘ 组合键、Esc、g i 固定不可改。
// 用户改过的动作存 localStorage（KEY），值为该动作的唯一按键；没改过的用 DEFAULTS。
import type { TranslationKey } from "./i18n";

export type KeyAction =
  | "next" | "prev" | "open" | "archive" | "block" | "delete" | "star" | "pin" | "unread"
  | "snooze" | "reply" | "replyAll" | "forward" | "compose" | "search" | "help";

export const KEY_ACTIONS: { id: KeyAction; label: TranslationKey }[] = [
  { id: "next", label: "shortcutNextOne" },
  { id: "prev", label: "shortcutPrevOne" },
  { id: "open", label: "shortcutOpen" },
  { id: "archive", label: "shortcutArchive" },
  { id: "delete", label: "shortcutDelete" },
  { id: "block", label: "shortcutBlock" },
  { id: "star", label: "shortcutStar" },
  { id: "pin", label: "shortcutPin" },
  { id: "unread", label: "shortcutUnread" },
  { id: "snooze", label: "shortcutSnooze" },
  { id: "reply", label: "shortcutReply" },
  { id: "replyAll", label: "shortcutReplyAll" },
  { id: "forward", label: "shortcutForward" },
  { id: "compose", label: "shortcutCompose" },
  { id: "search", label: "shortcutSearch" },
  { id: "help", label: "shortcutHelp" },
];

export const DEFAULTS: Record<KeyAction, string[]> = {
  next: ["j"], prev: ["k"], open: ["Enter", "o"], archive: ["e"], block: ["!"], delete: ["#", "Delete"],
  star: ["s"], pin: ["p"], unread: ["u"], snooze: ["h"], reply: ["r"], replyAll: ["a"], forward: ["f"],
  compose: ["c"], search: ["/"], help: ["?"],
};

/** 不能分配的键：被固定快捷键占用或没有意义 */
const RESERVED = new Set(["Escape", "g", "ArrowUp", "ArrowDown", "Tab", "Shift", "Meta", "Control", "Alt", "CapsLock"]);

const KEY = "100mail.keymap";
export const KEYMAP_EVENT = "mail:keymap";

let cache: Partial<Record<KeyAction, string>> | null = null;

export function loadCustom(): Partial<Record<KeyAction, string>> {
  if (cache) return cache;
  try {
    cache = JSON.parse(localStorage.getItem(KEY) || "{}") ?? {};
  } catch {
    cache = {};
  }
  return cache!;
}

function save(c: Partial<Record<KeyAction, string>>) {
  cache = c;
  localStorage.setItem(KEY, JSON.stringify(c));
  window.dispatchEvent(new Event(KEYMAP_EVENT));
}

/** 统一按键写法：字母一律小写 */
export function normKey(k: string): string {
  return k.length === 1 ? k.toLowerCase() : k;
}

export function keysFor(a: KeyAction): string[] {
  const c = loadCustom()[a];
  return c ? [c] : DEFAULTS[a];
}

export function actionForKey(key: string): KeyAction | null {
  const k = normKey(key);
  for (const { id } of KEY_ACTIONS) if (keysFor(id).includes(k)) return id;
  return null;
}

/** 设定某动作的按键；返回冲突的动作（有冲突时不保存） */
export function setKey(a: KeyAction, key: string): { ok: true } | { ok: false; reason: "reserved" } | { ok: false; reason: "conflict"; other: KeyAction } {
  const k = normKey(key);
  if (RESERVED.has(k)) return { ok: false, reason: "reserved" };
  const other = actionForKey(k);
  if (other && other !== a) return { ok: false, reason: "conflict", other };
  const c = { ...loadCustom() };
  if (DEFAULTS[a].length === 1 && DEFAULTS[a][0] === k) delete c[a];
  else c[a] = k;
  save(c);
  return { ok: true };
}

export function resetKey(a: KeyAction) {
  const c = { ...loadCustom() };
  delete c[a];
  save(c);
}

export function resetAll() {
  save({});
}

export function isCustom(a: KeyAction): boolean {
  return !!loadCustom()[a];
}

/** 显示用：Enter / Del / ⌫ / Space，字母大写 */
export function keyLabel(k: string): string {
  if (k === "Delete") return "Del";
  if (k === "Backspace") return "⌫";
  if (k === " ") return "Space";
  if (k === "ArrowUp") return "↑";
  if (k === "ArrowDown") return "↓";
  if (k === "ArrowLeft") return "←";
  if (k === "ArrowRight") return "→";
  return k.length === 1 ? k.toUpperCase() : k;
}
