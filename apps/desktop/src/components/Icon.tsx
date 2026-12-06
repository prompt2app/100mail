// 自绘的线性图标（24×24，描边 1.8），风格接近 SF Symbols 的细线条。
import type { CSSProperties } from "react";

const PATHS = {
  inbox: "M3 13l2.4-7.1A1.5 1.5 0 0 1 6.8 5h10.4a1.5 1.5 0 0 1 1.4 1L21 13v5.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z M3 13h4.6l1 2h6.8l1-2H21",
  star: "M12 3.8l2.5 5.1 5.6.8-4 3.9.9 5.6L12 16.7l-5 2.6.9-5.6-4-3.9 5.6-.8z",
  pin: "M9 4h6l-1 5 3 3v1.5H7V12l3-3z M12 13.5V20",
  clock: "M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17z M12 7.5V12l3 2",
  send: "M21 3L10 14 M21 3l-7 18-4-7-7-4z",
  draft: "M4 20h4.5L19 9.5 14.5 5 4 15.5z M13 6.5l4.5 4.5",
  save: "M5 3.5h11l3.5 3.5v13.5h-15z M8 3.5v5h7v-5 M8 20.5v-6h8v6",
  archive: "M3.5 4.5h17v4h-17z M5 8.5V19a1.5 1.5 0 0 0 1.5 1.5h11A1.5 1.5 0 0 0 19 19V8.5 M10 12.5h4",
  trash: "M4 6.5h16 M9.5 6.5V4.6a1.1 1.1 0 0 1 1.1-1.1h2.8a1.1 1.1 0 0 1 1.1 1.1v1.9 M6 6.5l.9 12.6a1.5 1.5 0 0 0 1.5 1.4h7.2a1.5 1.5 0 0 0 1.5-1.4L18 6.5 M10 10.5v6 M14 10.5v6",
  junk: "M8 3.5h8l4.5 4.5v8L16 20.5H8L3.5 16V8z M12 8v4.8 M12 15.4v.1",
  folder: "M3 7a1.5 1.5 0 0 1 1.5-1.5h4l2 2h8A1.5 1.5 0 0 1 20 9v8.5a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 17.5z",
  search: "M11 4.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13z M20 20l-4.3-4.3",
  compose: "M4 20h4L19 9l-4-4L4 16z M14 6l4 4",
  settings: "M4 7h9 M17 7h3 M4 17h3 M11 17h9 M13.5 4.5v5 M6.5 14.5v5",
  plus: "M12 5v14 M5 12h14",
  check: "M5 12.5l4.5 4.5L19 7",
  chevronDown: "M6 9.5l6 6 6-6",
  chevronsUpDown: "M12 4.5v15 M8.5 8L12 4.5 15.5 8 M8.5 16L12 19.5 15.5 16",
  chevronRight: "M9.5 6l6 6-6 6",
  reply: "M9.5 7.5L4.5 12.5l5 5 M4.5 12.5H14a6 6 0 0 1 6 6",
  replyAll: "M8 7.5L3.5 12l4.5 4.5 M13 7.5L8.5 12l4.5 4.5 M8.5 12.5H15a5 5 0 0 1 5 5",
  forward: "M14.5 7.5l5 5-5 5 M19.5 12.5H10a6 6 0 0 0-6 6",
  paperclip: "M19 11.5l-7.6 7.6a4.5 4.5 0 0 1-6.4-6.4l8.2-8.2a3 3 0 0 1 4.3 4.3l-7.7 7.7a1.5 1.5 0 0 1-2.1-2.1l6.9-6.9",
  link: "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1 M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
  bold: "M7 5h6a3.5 3.5 0 0 1 0 7H7z M7 12h7a3.5 3.5 0 0 1 0 7H7z",
  italic: "M10 5h8 M6 19h8 M14.5 5l-5 14",
  underline: "M7 4v7a5 5 0 0 0 10 0V4 M5 20h14",
  ul: "M9 6.5h11 M9 12h11 M9 17.5h11 M4.5 6.5h.01 M4.5 12h.01 M4.5 17.5h.01",
  ol: "M10 6.5h10 M10 12h10 M10 17.5h10 M3.8 5.2l1.2-.9v5 M3.5 13.8a1.6 1.6 0 0 1 3.1.5c0 1.1-3.1 2.2-3.1 4h3.3",
  quote: "M6 7h4v4.6c0 2.6-1.3 4.2-3.6 4.8 M14 7h4v4.6c0 2.6-1.3 4.2-3.6 4.8",
  eraser: "M4 20h16 M7 16.5L14.5 6.5l4 3.2-6.5 8.8H7.5z",
  x: "M6 6l12 12 M18 6L6 18",
  mail: "M3.5 6.5A1.5 1.5 0 0 1 5 5h14a1.5 1.5 0 0 1 1.5 1.5v11A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z M3.8 6.8l8.2 6.4 8.2-6.4",
  calendar: "M3.5 5.5h17v15h-17z M3.5 10h17 M8 3.5v4 M16 3.5v4",
  user: "M12 12.2a3.6 3.6 0 1 0 0-7.2 3.6 3.6 0 0 0 0 7.2z M5 20.5c1-3.6 3.8-5.6 7-5.6s6 2 7 5.6",
  sync: "M19.5 11a7.5 7.5 0 0 0-13.3-4.6L4.5 8.5 M4.5 4.5v4h4 M4.5 13a7.5 7.5 0 0 0 13.3 4.6l1.7-2.1 M19.5 19.5v-4h-4",
  undo: "M9 14.5L4.5 10 9 5.5 M4.5 10h10.5a5 5 0 0 1 0 10H11",
  alert: "M12 3.5l9 16H3z M12 10v4.5 M12 17.3v.1",
  image: "M3.5 5.5h17v13h-17z M3.5 15.5l5-5 4 4 2.5-2.5 5.5 5.5 M15 9.5h.01",
  eye: "M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z M12 14.8a2.8 2.8 0 1 0 0-5.6 2.8 2.8 0 0 0 0 5.6z",
  keyboard: "M2.5 6.5h19v11h-19z M6 10h.01 M9 10h.01 M12 10h.01 M15 10h.01 M18 10h.01 M7 14h10",
  terminal: "M3.5 5.5h17v13h-17z M6.5 9.5l3 2.5-3 2.5 M11.5 14.5h5",
  dot: "M12 12h.01",
  maximize: "M4.5 9.5v-5h5 M19.5 14.5v5h-5 M4.5 4.5l6 6 M19.5 19.5l-6-6",
  popout: "M14 4.5h5.5V10 M19.5 4.5L11 13 M17.5 13.5v5a1.5 1.5 0 0 1-1.5 1.5H6a1.5 1.5 0 0 1-1.5-1.5V8A1.5 1.5 0 0 1 6 6.5h5",
  minimize: "M5 19l5-5 M5 19v-4 M5 19h4 M19 5l-5 5 M19 5v4 M19 5h-4",
  globe: "M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17z M3.5 12h17 M12 3.5c2.5 2.6 2.5 14.4 0 17 M12 3.5c-2.5 2.6-2.5 14.4 0 17",
  bell: "M6.5 16.5V11a5.5 5.5 0 0 1 11 0v5.5l1.5 2h-14z M10 21h4",
  // 三个小圆点画成半径 1.3 的圆（原来是长度近 0 的线段，靠圆头显示，比其他图标淡）
  more: "M3.7 12a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0 -2.6 0z M10.7 12a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0 -2.6 0z M17.7 12a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0 -2.6 0z",
  circle: "M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17z",
  sun: "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z M12 2.5v2 M12 19.5v2 M2.5 12h2 M19.5 12h2 M5.3 5.3l1.4 1.4 M17.3 17.3l1.4 1.4 M5.3 18.7l1.4-1.4 M17.3 6.7l1.4-1.4",
  sidebar: "M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z M9 5v14",
  moon: "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z",
  // 第三轮新增：加入黑名单（禁止符号）、垃圾邮件（感叹号盾牌）
  block: "M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17z M6.2 6.2l11.6 11.6",
  shieldAlert: "M12 3.2l7.5 2.9v5.4c0 4.6-3.1 8.4-7.5 9.8-4.4-1.4-7.5-5.2-7.5-9.8V6.1z M12 8.2v4.6 M12 15.2v.1",
  // 第 15 节新增：打印、复制、导出、全部操作（列表）
  print: "M6.5 9V3.8h11V9 M6.5 17.5h-2.2A1.3 1.3 0 0 1 3 16.2v-5.4A1.3 1.3 0 0 1 4.3 9.5h15.4a1.3 1.3 0 0 1 1.3 1.3v5.4a1.3 1.3 0 0 1-1.3 1.3h-2.2 M6.5 14.5h11v6h-11z",
  copy: "M8.5 8.5h10v11h-10z M5.5 15.5h-1v-11h11v1",
  upload: "M12 15V3.8 M7.8 8L12 3.8 16.2 8 M4.5 13.5v5.2a1.3 1.3 0 0 0 1.3 1.3h12.4a1.3 1.3 0 0 0 1.3-1.3v-5.2",
  list: "M9 6.5h11 M9 12h11 M9 17.5h11 M4.5 6.5h.01 M4.5 12h.01 M4.5 17.5h.01",
  // round2 第 28/30 节新增：屏蔽发件人（人像加斜杠）、垃圾邮件（信封加 ✕）、快速回复（闪电）
  userBlock: "M12 12.2a3.6 3.6 0 1 0 0-7.2 3.6 3.6 0 0 0 0 7.2z M5 20.5c1-3.6 3.8-5.6 7-5.6s6 2 7 5.6 M4 4l16 16",
  // 垃圾邮件：带 ✕ 的收纳箱（类似 SF Symbols xmark.bin），和「删除」的垃圾桶区分开
  spam: "M3.5 9.5h17v9a1.5 1.5 0 0 1-1.5 1.5H5a1.5 1.5 0 0 1-1.5-1.5z M3.5 9.5l1.8-4.6a1.5 1.5 0 0 1 1.4-.9h10.6a1.5 1.5 0 0 1 1.4.9l1.8 4.6 M10 12.6l4 4 M14 12.6l-4 4",
  bolt: "M13.5 3L5.5 13.5h6L10.5 21l8-10.5h-6z",
  // 第 38 节新增：收件规则（漏斗）
  funnel: "M4 5h16l-6.2 7.6v5.1l-3.6 1.9v-7z",
} as const;

export type IconName = keyof typeof PATHS;

interface Props {
  name: IconName;
  size?: number;
  strokeWidth?: number;
  className?: string;
  style?: CSSProperties;
}

/**
 * 界面图标的统一档位（round2 §9 / §17）：尺寸只用 14 / 16 / 20，线宽统一 1.6。
 * 12–14 归到 14，15–19 归到 16；10、11 这类角标小勾和 20 以上的插画保持原值。
 */
function uiIconSize(n: number): number {
  if (n < 12 || n > 19) return n;
  return n >= 15 ? 16 : 14;
}
const UI_STROKE = 1.6;

export function Icon({ name, size: rawSize = 20, strokeWidth: rawStroke = 1.6, className, style }: Props) {
  const size = uiIconSize(rawSize);
  const strokeWidth = size !== rawSize || (rawSize >= 12 && rawSize <= 19) ? UI_STROKE : rawStroke;
  // 尺寸随界面大小缩放：基准 size 是标准档（15px 基准）下的像素值，由 global.css 的 --ui-scale 决定实际大小
  const scaled = `calc(${size}px * var(--ui-scale, 1))`;
  return (
    <svg
      width={size}
      height={size}
      style={{ width: scaled, height: scaled, flexShrink: 0, ...style }}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
