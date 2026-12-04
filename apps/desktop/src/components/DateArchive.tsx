// 按日期批量归档（第三轮 §11）：范围计算（本地时区）+ 确认框。
// 后端只收毫秒时间戳：after 含、before 不含。
import { useEffect } from "react";
import { useT } from "../context";
import { useExclusivePopup } from "../popups";
import type { DateRange } from "../types";
import { Icon } from "./Icon";

/** 某一天 0 点（本地时区，offset 为相对今天的天数；用日历构造，避开夏令时误差） */
export function dayStart(offset: number, now = new Date()): number {
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() + offset).getTime();
}

/** 列表日期分组对应的范围，与 utils.dateGroupOf 的分组边界一致 */
export function groupRange(key: string, now = new Date()): DateRange | null {
  const today = dayStart(0, now);
  const yesterday = dayStart(-1, now);
  const dow = (now.getDay() + 6) % 7; // 周一为一周起点
  const monday = dayStart(-dow, now);
  switch (key) {
    case "today":
      return { after: today };
    case "yesterday":
      return { after: yesterday, before: today };
    case "week":
      return { after: monday, before: yesterday };
    case "earlier":
      return { before: monday };
    default:
      return null; // 置顶分组不提供整组归档
  }
}

/** 「1 天前的 / 1 周前的 / 1 个月前的」：早于 现在 - 对应时长 */
export function relativeBefore(unit: "day" | "week" | "month", now = new Date()): number {
  switch (unit) {
    case "day":
      return now.getTime() - 24 * 60 * 60 * 1000;
    case "week":
      return now.getTime() - 7 * 24 * 60 * 60 * 1000;
    case "month": {
      const d = new Date(now);
      d.setMonth(d.getMonth() - 1);
      return d.getTime();
    }
  }
}

/** 「指定日期之前」：yyyy-mm-dd（本地）当天 0 点，不含当天 */
export function beforeDateInput(value: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!m) return null;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime();
}

export interface DateArchiveReq {
  range: DateRange;
  /** 描述语（已本地化，如「昨天」「1 天前」「2026-11-01 之前」），用于确认框文案 */
  desc: string;
  count: number;
  skippedPinned: number;
}

interface Props {
  req: DateArchiveReq;
  onCancel: () => void;
  onConfirm: () => void;
}

export function DateArchiveDialog({ req, onCancel, onConfirm }: Props) {
  const { t } = useT();
  useExclusivePopup(true, onCancel);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onCancel();
      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) onConfirm();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel, onConfirm]);

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onCancel()}>
      <div className="r2-dialog" role="dialog" aria-modal="true" aria-label={t("dateArchiveHead")}>
        <h3>{t("dateArchiveHead")}</h3>
        <p>{t("dateArchiveTitle", { desc: req.desc, n: req.count })}</p>
        {req.skippedPinned > 0 && <p className="note">{t("dateArchiveSkipped", { n: req.skippedPinned })}</p>}
        <div className="r2-dialog-actions">
          <button className="btn" onClick={onCancel}>
            {t("cancel")}
          </button>
          <button className="btn primary" onClick={onConfirm} autoFocus>
            <Icon name="check" size={13} strokeWidth={2.4} />
            {t("dateArchiveConfirm")}
          </button>
        </div>
      </div>
    </div>
  );
}
