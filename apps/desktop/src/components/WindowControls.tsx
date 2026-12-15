import { useEffect, useState } from "react";
import { getCurrentWindow, type Window } from "@tauri-apps/api/window";
import { isTauri } from "../api";
import { useT } from "../context";
import { IS_WIN } from "../platform";
import { tipAttrs } from "./Tooltip";

// Windows 主窗口不用系统标题栏（LHZP-3613，见 src-tauri/src/lib.rs），顶栏兼作标题栏：
// 右上角自己画最小化 / 最大化（还原）/ 关闭，尺寸和字形照 Windows 11（46×32，Segoe Fluent Icons）。
// 关闭和以前点系统的 × 一样：触发 CloseRequested，主窗口隐藏，后台继续收信。
// 浏览器（mock）模式下在 Windows 上也画出来，方便看界面，但点了不做事。

/** Segoe Fluent Icons / Segoe MDL2 Assets 里的标题栏按钮字形 */
const GLYPH = { minimize: "\uE921", maximize: "\uE922", restore: "\uE923", close: "\uE8BB" };

export function WindowControls() {
  const { t } = useT();
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!IS_WIN || !isTauri()) return;
    const win = getCurrentWindow();
    let alive = true;
    const sync = () => void win.isMaximized().then((m) => alive && setMaximized(m)).catch(() => {});
    sync();
    // 双击顶栏、Win+↑/↓、拖到屏幕边缘都会改最大化状态：窗口尺寸一变就重新读一次
    const unlisten = win.onResized(sync);
    return () => {
      alive = false;
      void unlisten.then((off) => off());
    };
  }, []);

  if (!IS_WIN) return null;
  const run = (fn: (w: Window) => Promise<void>) => () => {
    if (isTauri()) void fn(getCurrentWindow()).catch(() => {});
  };
  return (
    <div className="win-controls">
      <button tabIndex={-1} onClick={run((w) => w.minimize())} {...tipAttrs(t("minimize"))}>
        {GLYPH.minimize}
      </button>
      <button tabIndex={-1} onClick={run((w) => w.toggleMaximize())} {...tipAttrs(maximized ? t("restore") : t("maximize"))}>
        {maximized ? GLYPH.restore : GLYPH.maximize}
      </button>
      <button className="close" tabIndex={-1} onClick={run((w) => w.close())} {...tipAttrs(t("close"))}>
        {GLYPH.close}
      </button>
    </div>
  );
}
