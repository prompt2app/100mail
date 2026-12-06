import { useEffect, useState, type ReactNode } from "react";
import type { OutboxItem } from "../types";
import { useT, useToast } from "../context";
import { formatDateTime } from "../utils";
import { Icon } from "./Icon";

/** 发送后的撤回提示条（倒计时）；定时发送时显示「将于…发送」 */
export function UndoBar(props: {
  item: OutboxItem;
  scheduled: boolean;
  totalMs: number;
  onUndo: () => void;
  onRetry: () => void;
  onDismiss: () => void;
  /** 同时存在多封可撤回邮件时，按序号错开显示 */
  offset?: number;
}) {
  const { t, lang } = useT();
  const { item } = props;
  const [now, setNow] = useState(Date.now());

  useEffect(() => {
    if (item.status !== "pending") return;
    const timer = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, [item.status]);

  let body: ReactNode;
  if (item.status === "failed") {
    body = (
      <>
        <Icon name="alert" size={15} />
        <span className="undo-text">{t("sendFailed", { e: item.error ?? "" })}</span>
        <button className="undo-btn" onClick={props.onRetry}>
          {t("retrySend")}
        </button>
      </>
    );
  } else if (item.status === "sending") {
    body = (
      <>
        <span className="spin-dot" />
        <span className="undo-text">{t("sendingNow")}</span>
      </>
    );
  } else if (props.scheduled) {
    body = (
      <>
        <Icon name="clock" size={15} />
        <span className="undo-text">{t("scheduledFor", { t: formatDateTime(item.sendAt, lang) })}</span>
        <button className="undo-btn" onClick={props.onUndo}>
          {t("cancelSchedule")}
        </button>
      </>
    );
  } else {
    const secs = Math.max(0, Math.ceil((item.sendAt - now) / 1000));
    body = (
      <>
        <Icon name="send" size={15} />
        <span className="undo-text">{t("sendingIn", { s: secs })}</span>
        <span className="undo-progress" aria-hidden="true">
          <span style={{ width: `${Math.max(0, Math.min(100, ((item.sendAt - now) / Math.max(1, props.totalMs)) * 100))}%` }} />
        </span>
        <button className="undo-btn strong" onClick={props.onUndo}>
          {t("undo")}
        </button>
      </>
    );
  }

  return (
    <div
      className={`undo-bar${item.status === "failed" ? " failed" : ""}`}
      role="status"
      aria-live="polite"
      style={props.offset ? { bottom: 22 + props.offset * 60 } : undefined}
    >
      {body}
      <button className="undo-close" onClick={props.onDismiss} aria-label={t("dismiss")}>
        <Icon name="x" size={12} />
      </button>
    </div>
  );
}

/** 归档后底部提示条「已归档 · 撤销」，5 秒（由 App 控制消失时间）。offset 与发送撤回条共用同一个底部提示栈 */
export function ArchiveBar(props: { count: number; onUndo: () => void; onDismiss: () => void; offset?: number }) {
  const { t } = useT();
  return (
    <div
      className="undo-bar archive-bar"
      role="status"
      aria-live="polite"
      style={props.offset ? { bottom: 22 + props.offset * 60 } : undefined}
    >
      <Icon name="check" size={15} />
      <span className="undo-text">{t("archivedLabel", { n: props.count })}</span>
      <button className="undo-btn strong" onClick={props.onUndo}>
        {t("archiveUndo")}
      </button>
      <button className="undo-close" onClick={props.onDismiss} aria-label={t("dismiss")}>
        <Icon name="x" size={12} />
      </button>
    </div>
  );
}

/** 右下角 toast 容器 */
export function Toasts() {
  const { toasts, dismiss } = useToast();
  const { t } = useT();
  return (
    <div className="toasts" aria-live="polite">
      {toasts.map((x) => (
        <div key={x.id} className={`toast ${x.kind}`} role={x.kind === "error" ? "alert" : "status"}>
          <Icon name={x.kind === "error" ? "alert" : x.kind === "success" ? "check" : "bell"} size={15} />
          <span className="toast-msg">{x.message}</span>
          {x.action && (
            <button
              className="toast-action"
              onClick={() => {
                x.action?.run();
                dismiss(x.id);
              }}
            >
              {x.action.label}
            </button>
          )}
          {x.sticky && (
            <button className="toast-x" onClick={() => dismiss(x.id)} aria-label={t("dismiss")}>
              <Icon name="x" size={11} />
            </button>
          )}
        </div>
      ))}
    </div>
  );
}
