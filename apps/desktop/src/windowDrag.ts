// 窗口拖动兜底（第 8 轮 §41 (4)(5)）。
//
// 背景：窗口是 macOS 隐藏标题栏（titleBarStyle Overlay），顶部拖动靠 data-tauri-drag-region。
// Tauri 自带的拖动脚本挂在 document 的 mousedown（冒泡阶段）上，并且只在 e.detail 为 1 或 2、
// e.button 为 0 时才调用 plugin:window|start_dragging。点过邮件正文（sandbox iframe）后，
// 焦点留在 iframe 里，主文档的拖动就会失灵，所以这里在 window 的捕获阶段自己接管「单击拖动」：
//   - 判定规则与 Tauri 内置 drag.js 的 isDragRegion 保持一致（按钮、输入框等可点元素不拖）；
//   - 命中拖动区时 preventDefault + stopPropagation，Tauri 自己的那段监听就不会再触发，不会重复拖动；
//   - 双击（detail === 2）不接管，仍交给 Tauri：macOS 上它在 mouseup 里切换最大化，和系统习惯一致。
// 只在 Tauri 环境下生效；浏览器（mock）模式下 enabled 为 false，不做任何事。

import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauri } from "./api";

const DRAG_ATTR = "data-tauri-drag-region";
const CLICKABLE_TAGS = new Set(["A", "BUTTON", "INPUT", "SELECT", "TEXTAREA", "LABEL", "SUMMARY"]);
const INTERACTIVE_ROLES = new Set(["button", "link", "menuitem", "tab", "checkbox", "radio", "switch", "option"]);

function isClickable(el: HTMLElement): boolean {
  return (
    CLICKABLE_TAGS.has(el.tagName) ||
    (el.hasAttribute("contenteditable") && el.getAttribute("contenteditable") !== "false") ||
    (el.hasAttribute("tabindex") && el.getAttribute("tabindex") !== "-1") ||
    INTERACTIVE_ROLES.has(el.getAttribute("role") ?? "")
  );
}

/**
 * 判断一次 mousedown 是否落在拖动区上（与 Tauri drag.js 的 isDragRegion 同样的规则）：
 * 从目标向上走；遇到可点元素（且自身没有 data-tauri-drag-region）就不拖；
 * 裸属性（bare / "true"）只对直接点中的元素生效；"deep" 对子树生效；"false" 禁用。
 */
export function isDragTarget(path: readonly EventTarget[]): boolean {
  for (const node of path) {
    if (!(node instanceof HTMLElement)) continue;
    const attr = node.getAttribute(DRAG_ATTR);
    if (isClickable(node) && attr === null) return false;
    if (attr === null) continue;
    if (attr === "false") return false;
    if (attr === "deep") return true;
    if (attr === "" || attr === "true") return node === path[0];
  }
  return false;
}

export interface WindowDragOptions {
  /** 是否启用；默认只在 Tauri 环境下启用 */
  enabled?: boolean;
  /** 真正开始拖动的函数；默认调用 Tauri 的 startDragging。测试时可替换成计数器 */
  start?: () => void;
}

/** 安装窗口拖动兜底监听，返回卸载函数（React StrictMode 会重复挂载，所以必须能卸载） */
export function installWindowDrag(opts: WindowDragOptions = {}): () => void {
  const enabled = opts.enabled ?? isTauri();
  if (!enabled) return () => {};
  const start = opts.start ?? (() => void getCurrentWindow().startDragging().catch(() => {}));
  const onDown = (e: MouseEvent) => {
    if (e.button !== 0 || e.detail !== 1) return;
    if (!isDragTarget(e.composedPath())) return;
    e.preventDefault();
    e.stopPropagation();
    // 同步调用：拖动要在这次 mousedown 的事件里发起，不能放到异步之后
    start();
  };
  // 捕获阶段挂在 window 上：早于任何 document 冒泡监听，也不受应用内 stopPropagation 影响
  window.addEventListener("mousedown", onDown, true);
  return () => window.removeEventListener("mousedown", onDown, true);
}
