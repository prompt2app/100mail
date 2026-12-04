// 平台差异（Windows / macOS）。界面原本按 macOS 写：⌘ 快捷键、钥匙串、程序坞。
// Windows 上：快捷键用 Ctrl，文案里的系统名词换成 Windows 的叫法，菜单栏快捷键由 installWindowsShortcuts 处理。
import { emit } from "@tauri-apps/api/event";
import type { MenuId } from "./menu";
import type { Lang } from "./i18n";

export const IS_WIN = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);

/** 「主修饰键」是否按下：macOS 是 ⌘，Windows 是 Ctrl。 */
export function modKey(e: { metaKey: boolean; ctrlKey: boolean }): boolean {
  return IS_WIN ? e.ctrlKey : e.metaKey;
}

const KEY_NAMES: Record<string, string> = { "↵": "Enter", "⌫": "Backspace", "⎋": "Esc" };

/** 快捷键提示：macOS 原样（⇧⌘L）；Windows 转成 Ctrl+Shift+L。单键（如 "P"）不变。 */
export function keysLabel(keys: string): string {
  if (!IS_WIN || !/[⌘⌥⇧⌃]/.test(keys)) return keys;
  const mods: string[] = [];
  let rest = keys;
  while (rest && /^[⌘⌥⇧⌃]/.test(rest)) {
    mods.push(rest[0]);
    rest = rest.slice(1);
  }
  const out: string[] = [];
  if (mods.includes("⌘") || mods.includes("⌃")) out.push("Ctrl");
  if (mods.includes("⌥")) out.push("Alt");
  if (mods.includes("⇧")) out.push("Shift");
  out.push(KEY_NAMES[rest] ?? rest);
  return out.join("+");
}

/** 单个按键符号（设置 → 快捷键 列表里一格一个键）。 */
export function keyCap(k: string): string {
  if (!IS_WIN) return k;
  return ({ "⌘": "Ctrl", "⌃": "Ctrl", "⌥": "Alt", "⇧": "Shift", "↵": "Enter" } as Record<string, string>)[k] ?? k;
}

/** 个别文案在 Windows 上整句替换。 */
const WIN_OVERRIDES: Record<string, Partial<Record<Lang, string>>> = {
  cliPathHint: {
    zh: "命令行装在 %LOCALAPPDATA%\\Microsoft\\WindowsApps，这个目录通常已在 PATH 里；如果终端提示找不到 100mail，请把它加入用户环境变量 PATH 后重新打开终端",
    en: "The command is installed in %LOCALAPPDATA%\\Microsoft\\WindowsApps, which is normally on PATH. If your terminal can't find 100mail, add that folder to your user PATH and reopen the terminal.",

    ja: "コマンドラインは %LOCALAPPDATA%\\Microsoft\\WindowsApps にインストールされ、通常このフォルダは PATH に含まれています。ターミナルで 100mail が見つからない場合は、このフォルダをユーザー環境変数 PATH に追加してから、ターミナルを開き直してください",
    ko: "명령줄은 %LOCALAPPDATA%\\Microsoft\\WindowsApps에 설치되며, 이 폴더는 보통 PATH에 이미 포함되어 있습니다. 터미널에서 100mail을 찾지 못하면 이 폴더를 사용자 환경 변수 PATH에 추가한 뒤 터미널을 다시 여세요.",
  },
  keyNoModifier: { zh: "只支持单键，不能带 Ctrl / Alt / Shift 以外的组合", en: "Single keys only — no Ctrl / Alt combinations", ja: "単独キーのみ対応しています。Ctrl / Alt などの組み合わせは使えません", ko: "단일 키만 지원하며 Ctrl / Alt / Shift 외의 조합은 사용할 수 없습니다" },
};

/** 把一条文案换成 Windows 叫法（非 Windows 原样返回）。 */
export function winText(key: string, lang: Lang, text: string): string {
  if (!IS_WIN) return text;
  const o = WIN_OVERRIDES[key]?.[lang] ?? (lang === "zh" ? undefined : WIN_OVERRIDES[key]?.en);
  if (o) return o;
  return text
    .replace(/⌘(?=\S)/g, "Ctrl+")
    .replace(/⌘/g, "Ctrl")
    .replace(/钥匙串/g, "Windows 凭据管理器")
    .replace(/local keychain/g, "Windows Credential Manager")
    .replace(/[Kk]eychain/g, "Credential Manager")
    .replace(/程序坞/g, "任务栏")
    .replace(/this Mac/g, "this PC")
    // 日语：キーチェーン → 資格情報マネージャー，Dock → タスクバー，この Mac → この PC
    .replace(/キーチェーン/g, "Windows 資格情報マネージャー")
    .replace(/Dock/g, lang === "ja" ? "タスクバー" : lang === "ko" ? "작업 표시줄" : "Dock")
    .replace(/この Mac/g, "この PC")
    // 韩语：키체인 → 자격 증명 관리자，이 Mac → 이 PC
    .replace(/키체인/g, "Windows 자격 증명 관리자")
    .replace(/이 Mac/g, "이 PC");
}

/** Windows 快捷键 → 菜单动作（macOS 上由原生菜单栏的快捷键触发同样的 menu://<id> 事件）。 */
const WIN_SHORTCUTS: { ctrl?: boolean; shift?: boolean; alt?: boolean; key: string; id: MenuId }[] = [
  { ctrl: true, key: ",", id: "settings" },
  { ctrl: true, key: "n", id: "compose" },
  { ctrl: true, key: "r", id: "sync" },
  { key: "F5", id: "sync" },
  { ctrl: true, key: "p", id: "print" },
  { ctrl: true, key: "f", id: "find" },
  { ctrl: true, shift: true, key: "l", id: "toggle-theme" },
  { ctrl: true, key: "=", id: "zoom-in" },
  { ctrl: true, key: "+", id: "zoom-in" },
  { ctrl: true, key: "-", id: "zoom-out" },
  { ctrl: true, key: "0", id: "zoom-reset" },
  { ctrl: true, alt: true, key: "s", id: "toggle-sidebar" },
  { ctrl: true, key: "1", id: "go-inbox" },
  { ctrl: true, key: "2", id: "go-pinned" },
  { ctrl: true, key: "3", id: "go-drafts" },
  { ctrl: true, key: "4", id: "go-sent" },
  { ctrl: true, key: "5", id: "go-archive" },
  { ctrl: true, shift: true, key: "u", id: "mark-unread" },
];

/**
 * Windows：没有原生菜单栏，这里把 Ctrl 组合键转成和 macOS 菜单一样的 menu://<id> 事件；
 * 同时拦下 WebView2 自带的 F5 / Ctrl+R 刷新页面、Ctrl+P 打印网页等默认行为。返回取消函数。
 */
export function installWindowsShortcuts(): () => void {
  if (!IS_WIN || !("__TAURI_INTERNALS__" in window)) return () => {};
  const onKey = (e: KeyboardEvent) => {
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const hit = WIN_SHORTCUTS.find(
      (s) => s.key === key && !!s.ctrl === e.ctrlKey && !!s.shift === e.shiftKey && !!s.alt === e.altKey && !e.metaKey,
    );
    if (!hit) return;
    // 输入框里的 Ctrl+F / Ctrl+P 等也拦下：否则会触发网页的查找栏 / 打印
    e.preventDefault();
    e.stopPropagation();
    void emit(`menu://${hit.id}`);
  };
  // 捕获阶段：比应用里其它 keydown 监听先处理
  window.addEventListener("keydown", onKey, true);
  return () => window.removeEventListener("keydown", onKey, true);
}
