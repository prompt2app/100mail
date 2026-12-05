import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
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

// Windows：样式微调（字体、无红绿灯留白）和 Ctrl 快捷键
if (IS_WIN) document.documentElement.classList.add("platform-win");
installWindowsShortcuts();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
