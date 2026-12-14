import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { frontendLog, isTauri } from "./api";
import { IS_WIN, installWindowsShortcuts } from "./platform";
import "./styles/global.css";
import "./styles/round2-ui.css";
import "./styles/unified.css";
import "./styles/r4-polish.css";
import "./styles/r5-sidebar-select.css";
import "./styles/r17-rows.css";
import "./styles/r6-coherence.css";
import "./styles/r7-search.css";
import "./styles/r7-toolbar-dialog.css";
import "./styles/r36-cli.css";
import "./styles/r8-drag.css";
import "./styles/r8-sidebar.css";
import "./styles/r9-quick-reply.css";
import "./styles/r10-rules.css";
import "./styles/r11-fixes.css";
import "./styles/r12-list.css";
import "./styles/r13-windows.css";
import "./styles/r38-blocklist.css";
import "./styles/r39-drafts.css";
import "./styles/r40-spark-row.css";
import "./styles/r41-settings-groups.css";

// Windows：样式微调（字体、无红绿灯留白）和 Ctrl 快捷键
if (IS_WIN) document.documentElement.classList.add("platform-win");
installWindowsShortcuts();

// 排查「点击不灵敏」用：P2A_CLICK_DEBUG=1 启动时把每次按下的落点写进日志。
// 只有落点（pointerdown）没有 click ＝ 元素在按下和松开之间被换掉；两条都没有 ＝ 事件没到 WebView。
if (isTauri()) {
  const describe = (e: Event) => {
    const el = e.target instanceof Element ? e.target : null;
    const tag = el ? `${el.tagName.toLowerCase()}.${String((el as HTMLElement).className ?? "").slice(0, 48)}` : "?";
    const m = e as MouseEvent;
    return `${tag} @${Math.round(m.clientX)},${Math.round(m.clientY)}`;
  };
  // 记 mousedown 而不是 pointerdown：松开被扣住时，下一次按下只有 mousedown
  window.addEventListener("mousedown", (e) => frontendLog(`click:down ${describe(e)}`), true);
  window.addEventListener("click", (e) => frontendLog(`click:up ${describe(e)}`), true);
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
