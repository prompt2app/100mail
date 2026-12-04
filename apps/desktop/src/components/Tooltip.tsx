// 全应用统一的自定义提示（替代原生 title，原生要等约 1 秒）。
// 用法：<button {...tipAttrs("置顶", "P")}>；挂载一次 <TooltipLayer />（App 根节点）。
// 规则：悬停 150ms 出现；移开立即消失；在按钮之间移动（刚消失的 350ms 内）不再等待直接切换；
// 深色气泡（浅色主题也一样）；带快捷键；自动避开窗口边缘。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { keysLabel } from "../platform";

const SHOW_DELAY = 150;
const HOT_MS = 350;

/** 给元素加提示文字（同时保留 aria-label，供读屏）；keys 为快捷键提示，如 "⌘⇧L" 或 "P" */
export function tipAttrs(label: string, keys?: string): Record<string, string> {
  return keys ? { "data-tip": label, "data-tip-key": keysLabel(keys), "aria-label": label } : { "data-tip": label, "aria-label": label };
}

interface TipState {
  label: string;
  keys?: string;
  /** 锚点（视口坐标） */
  left: number;
  top: number;
  below: boolean;
}

export function TooltipLayer() {
  const [tip, setTip] = useState<TipState | null>(null);
  const bubbleRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let current: HTMLElement | null = null; // 当前指向的提示元素
    let timer = 0;
    let shown = false;
    let hotUntil = 0;

    const clear = () => window.clearTimeout(timer);
    const hide = () => {
      clear();
      if (shown) {
        shown = false;
        hotUntil = performance.now() + HOT_MS;
        setTip(null);
      }
    };
    const show = (el: HTMLElement) => {
      const label = el.getAttribute("data-tip");
      if (!label || !el.isConnected) return;
      const r = el.getBoundingClientRect();
      const below = r.top < 56; // 顶部工具栏附近的按钮提示放在下方
      shown = true;
      setTip({
        label,
        keys: el.getAttribute("data-tip-key") ?? undefined,
        left: r.left + r.width / 2,
        top: below ? r.bottom + 6 : r.top - 6,
        below,
      });
    };

    const onOver = (e: PointerEvent) => {
      const target = (e.target as Element | null)?.closest?.("[data-tip]") as HTMLElement | null;
      if (target === current) return;
      clear();
      current = target;
      if (!target) {
        hide();
        return;
      }
      if (shown || performance.now() < hotUntil) show(target);
      else timer = window.setTimeout(() => show(target), SHOW_DELAY);
    };
    // 点击、按键、滚动、窗口失焦时立即收起，并忘掉当前元素（避免菜单打开后还挂着提示）
    const reset = () => {
      current = null;
      hide();
    };
    const onOut = (e: PointerEvent) => {
      // 离开窗口
      if (!e.relatedTarget) reset();
    };

    document.addEventListener("pointerover", onOver);
    document.addEventListener("pointerout", onOut);
    document.addEventListener("pointerdown", reset, true);
    document.addEventListener("keydown", reset, true);
    document.addEventListener("scroll", reset, true);
    window.addEventListener("blur", reset);
    return () => {
      clear();
      document.removeEventListener("pointerover", onOver);
      document.removeEventListener("pointerout", onOut);
      document.removeEventListener("pointerdown", reset, true);
      document.removeEventListener("keydown", reset, true);
      document.removeEventListener("scroll", reset, true);
      window.removeEventListener("blur", reset);
    };
  }, []);

  // 测量气泡宽度后做水平夹取，保证不超出窗口边缘
  useLayoutEffect(() => {
    const el = bubbleRef.current;
    if (!el || !tip) return;
    const w = el.offsetWidth;
    const margin = 6;
    const x = Math.min(Math.max(tip.left, margin + w / 2), window.innerWidth - margin - w / 2);
    el.style.left = `${x}px`;
    el.style.top = `${tip.top}px`;
  }, [tip]);

  if (!tip) return null;
  return (
    <div
      ref={bubbleRef}
      className={`r2-tip${tip.below ? " below" : ""}`}
      role="tooltip"
      style={{ left: tip.left, top: tip.top }}
    >
      <span>{tip.label}</span>
      {tip.keys && <kbd>{tip.keys}</kbd>}
    </div>
  );
}
