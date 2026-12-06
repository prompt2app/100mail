// 写信、快速回复里的按钮：按下就触发，不等松开。
//
// 背景（2026-12-05 排查「发送 / 关闭要点两次」）：P2A_CLICK_DEBUG 日志显示，失败的点击都是
// 「按下立刻到了，松开却迟迟不到」——要等下一次按下，WebKit 才补一个松开（相隔 1～30 秒），
// 所以第一下没反应，第二下才生效。全部发生在正文 / 收件人 / 回复框有焦点的时候。
// 原因：输入框有焦点时，macOS 的 WKWebView 会先把鼠标事件交给输入法（NSTextInputContext）处理，
// 第三方输入法（这里是搜狗）会把松开事件扣住不及时放回来。按下事件不受影响。
// 所以这些按钮在按下（mousedown）时就执行；键盘（Enter / 空格）触发的 click（detail 为 0）照常执行，
// 鼠标产生的 click 一律忽略，避免和按下时的那次重复。
//
// 注意要用 mousedown，不能用 pointerdown：上一次的松开被扣住时，网页认为鼠标还按着，
// 下一次按下就不再触发 pointerdown（指针事件只在「从没按到按下」时触发），只触发 mousedown。
// 日志里「来回切换十次卡几次」就是这么漏掉的。
import type { MouseEvent as ReactMouseEvent } from "react";

export interface PressClickProps {
  onMouseDown: (e: ReactMouseEvent<HTMLButtonElement>) => void;
  onClick: (e: ReactMouseEvent<HTMLButtonElement>) => void;
}

/** 返回可以直接展开到 <button> 上的处理：鼠标左键按下即触发，键盘触发照旧。 */
export function pressClick(fire: () => void): PressClickProps {
  return {
    onMouseDown: (e) => {
      if (e.button !== 0 || e.currentTarget.disabled) return;
      fire();
    },
    onClick: (e) => {
      if (e.detail === 0) fire();
    },
  };
}
