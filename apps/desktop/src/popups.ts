// 弹层互斥（第三轮验收问题 2）：同一时间只保留一个菜单或弹层。
// 任一菜单 / 确认框打开时广播 `popup:open`，其余打开中的菜单收到后自行关闭。
import { useEffect, useRef } from "react";

const EVENT = "100mail:popup-open";
let seq = 0;

/** open 变为 true 时关闭所有其它弹层；onDismiss 在别的弹层打开时被调用 */
export function useExclusivePopup(open: boolean, onDismiss: () => void) {
  const dismissRef = useRef(onDismiss);
  dismissRef.current = onDismiss;
  useEffect(() => {
    if (!open) return;
    const token = ++seq;
    const onOther = (e: Event) => {
      if ((e as CustomEvent<number>).detail !== token) dismissRef.current();
    };
    window.addEventListener(EVENT, onOther);
    window.dispatchEvent(new CustomEvent(EVENT, { detail: token }));
    return () => window.removeEventListener(EVENT, onOther);
  }, [open]);
}
