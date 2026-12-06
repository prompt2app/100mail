import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";
import { translate, type Lang, type TranslationKey } from "./i18n";

// ---------------------------------------------------------------------------
// i18n
// ---------------------------------------------------------------------------
export type TFn = (key: TranslationKey, vars?: Record<string, string | number>) => string;

const I18nContext = createContext<{ lang: Lang; t: TFn }>({
  lang: "zh",
  t: (k, v) => translate("zh", k, v),
});

export function I18nProvider({ lang, children }: { lang: Lang; children: ReactNode }) {
  const value = useMemo(
    () => ({ lang, t: ((key, vars) => translate(lang, key, vars)) as TFn }),
    [lang],
  );
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useT() {
  return useContext(I18nContext);
}

// ---------------------------------------------------------------------------
// Toast：错误提示 / 普通提示。可带一个操作按钮（如「重试」）。
// ---------------------------------------------------------------------------
export type ToastKind = "info" | "error" | "success";

export interface ToastItem {
  id: number;
  message: string;
  kind: ToastKind;
  action?: { label: string; run: () => void };
  /** 不会自动消失的提示（如发送失败、带重试按钮的）才显示关闭叉号；自动消失的不显示 */
  sticky: boolean;
}

interface ToastApi {
  toasts: ToastItem[];
  push: (message: string, kind?: ToastKind, action?: ToastItem["action"], ttl?: number) => number;
  dismiss: (id: number) => void;
}

const ToastContext = createContext<ToastApi>({
  toasts: [],
  push: () => 0,
  dismiss: () => {},
});

/** 去重用的归一化键：数字统一替换，空白去掉 */
function toastKey(message: string): string {
  return message.replace(/\d+/g, "#").replace(/\s+/g, "");
}

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const seq = useRef(1);

  const dismiss = useCallback((id: number) => {
    setToasts((list) => list.filter((t) => t.id !== id));
  }, []);

  const push = useCallback<ToastApi["push"]>(
    (message, kind = "info", action, ttl = 4200) => {
      const id = seq.current++;
      // 同一句话只保留一条：忽略数字后文案相同即视为重复（如「已归档 3 封」与「已归档 5 封」），旧的换成新的（重新计时），不叠加；最多同时 3 条
      const key = toastKey(message);
      setToasts((list) => [...list.filter((t) => toastKey(t.message) !== key).slice(-2), { id, message, kind, action, sticky: ttl <= 0 }]);
      if (ttl > 0) window.setTimeout(() => dismiss(id), ttl);
      return id;
    },
    [dismiss],
  );

  const value = useMemo(() => ({ toasts, push, dismiss }), [toasts, push, dismiss]);
  return <ToastContext.Provider value={value}>{children}</ToastContext.Provider>;
}

export function useToast() {
  return useContext(ToastContext);
}
