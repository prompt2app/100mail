// macOS 原生菜单栏的前端订阅与状态同步。后端（src-tauri/src/menu.rs）点击自定义菜单项时发 `menu://<id>` 事件。
// 浏览器（无 __TAURI_INTERNALS__）下没有原生菜单，onMenu / setMenuState 为空操作。
// 注意：handlers 对象按订阅时的引用生效，调用方应保持引用稳定（用 ref 持有最新回调）。
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/**
 * 所有会发事件给前端的自定义菜单项 id（与 src-tauri/src/menu.rs 的 ACTION_IDS 一致，Rust 测试断言）。
 * 检查更新、诊断信息、百邮帮助、反馈问题由后端直接处理，不在这里。
 */
export const MENU_IDS = [
  "settings",
  "accounts",
  "add-account",
  "command-palette",
  "compose",
  "sync",
  "print",
  "export-eml",
  "export-pdf",
  "export-html",
  "find",
  "view-unread",
  "view-threaded",
  "toggle-theme",
  "zoom-in",
  "zoom-out",
  "zoom-reset",
  "toggle-sidebar",
  "go-inbox",
  "go-pinned",
  "go-drafts",
  "go-sent",
  "go-archive",
  "go-snoozed",
  "go-spam",
  "go-trash",
  "archive-by-date",
  "reply",
  "reply-all",
  "forward",
  "archive",
  "delete",
  "mark-unread",
  "pin",
  "star",
  "snooze",
  "block-sender",
  "block-domain",
  "mark-spam",
  "move-to",
  "shortcuts",
  "feedback-sdk",
] as const;

export type MenuId = (typeof MENU_IDS)[number];
export type MenuHandlers = Partial<Record<MenuId, () => void>>;

const inTauri = (): boolean => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/**
 * 订阅原生菜单点击。返回取消订阅函数。
 * 例：onMenu({ compose: () => openCompose(), sync: () => syncNow() })
 */
export function onMenu(handlers: MenuHandlers): () => void {
  if (!inTauri()) return () => {};
  let disposed = false;
  const pending: Promise<UnlistenFn>[] = [];
  for (const id of MENU_IDS) {
    if (!handlers[id]) continue;
    pending.push(
      listen(`menu://${id}`, () => {
        if (disposed) return;
        handlers[id]?.();
      }),
    );
  }
  return () => {
    disposed = true;
    for (const p of pending) void p.then((unlisten) => unlisten());
  };
}

/**
 * 同步「信息」菜单的可用状态：有选中邮件传 true，没有传 false（菜单项置灰）。
 * 调用 set_menu_state 命令，选中邮件变化时调用即可。
 */
export function setMenuState(hasMessage: boolean): Promise<void> {
  if (!inTauri()) return Promise.resolve();
  return invoke<void>("set_menu_state", { hasMessage }).catch(() => {});
}
