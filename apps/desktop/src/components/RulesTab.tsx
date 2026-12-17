// 设置 → 收件规则（第 38 节）：列表（条件 → 动作，已处理 N 封）、启用/暂停、编辑、删除。
// 样式与「屏蔽列表」页统一（复用 bl- 系列类名）。
import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import * as api from "../api";
import type { Account, Folder, MailRule } from "../types";
import { useT } from "../context";
import { describeRule } from "../rules";
import { RuleDialog } from "./RuleDialog";
import { Icon } from "./Icon";
import { tipAttrs } from "./Tooltip";

interface Props {
  accounts: Account[];
  /** 侧栏里隐藏的项目：隐藏的文件夹不出现在规则的「移到文件夹」里 */
  hiddenNav?: string[];
  onError: (msg: string) => void;
  onSuccess: (msg: string) => void;
}

export function RulesTab({ accounts, hiddenNav, onError, onSuccess }: Props) {
  const { t } = useT();
  const [rules, setRules] = useState<MailRule[]>([]);
  const [folders, setFolders] = useState<Folder[]>([]);
  const [editing, setEditing] = useState<MailRule | null>(null);

  const reload = useCallback(async () => {
    try {
      setRules(await api.listRules());
    } catch (e) {
      onError(String(e));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    void reload();
    api
      .listFolders()
      .then(setFolders)
      .catch(() => {});
  }, [reload]);

  const scopeText = (r: MailRule) => {
    if (!r.accountId) return t("ruleScopeAll");
    const a = accounts.find((x) => x.id === r.accountId);
    return a ? a.displayName : t("accountGone");
  };

  const toggle = async (r: MailRule) => {
    try {
      await api.updateRule({ ...r, enabled: !r.enabled }, false);
      await reload();
    } catch (e) {
      onError(String(e));
    }
  };

  // 拖动排序：按住一行上下拖，松手后保存（上面的先执行）。用指针事件而不是 HTML5 拖放，Tauri 窗口里更可靠。
  const listRef = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<{ from: number; to: number; dy: number; h: number } | null>(null);
  const startDrag = (e: ReactPointerEvent<HTMLDivElement>, from: number) => {
    if (e.button !== 0 || rules.length < 2 || (e.target as HTMLElement).closest("button")) return;
    const rows = [...(listRef.current?.querySelectorAll<HTMLElement>(".rule-row") ?? [])];
    const rects = rows.map((el) => el.getBoundingClientRect());
    if (!rects[from]) return;
    const startY = e.clientY;
    const h = rects[from].height;
    let started = false;
    let to = from;
    const onMove = (ev: PointerEvent) => {
      const dy = ev.clientY - startY;
      if (!started && Math.abs(dy) < 4) return;
      started = true;
      ev.preventDefault();
      const center = rects[from].top + h / 2 + dy;
      to = rects.filter((r, j) => j !== from && r.top + r.height / 2 < center).length;
      setDrag({ from, to, dy, h });
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      setDrag(null);
      if (!started || to === from) return;
      const next = rules.slice();
      const [moved] = next.splice(from, 1);
      next.splice(to, 0, moved);
      setRules(next);
      api
        .reorderRules(next.map((r) => r.id))
        .catch((err) => onError(String(err)))
        .finally(() => void reload());
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };
  /** 拖动中各行的位移：被拖的跟着指针，其余给它让位 */
  const shiftOf = (j: number) => {
    if (!drag) return 0;
    const { from, to, dy, h } = drag;
    if (j === from) return dy;
    if (from < to && j > from && j <= to) return -h;
    if (to < from && j >= to && j < from) return h;
    return 0;
  };

  const remove = async (r: MailRule) => {
    try {
      await api.removeRule(r.id);
      onSuccess(t("ruleRemoved"));
      await reload();
    } catch (e) {
      onError(String(e));
    }
  };

  return (
    <div className="rules-tab">
      <div className="bl-section">
        <div className="bl-head">
          <div className="bl-title">{t("tabRules")}</div>
          <span className="bl-count">{rules.length || ""}</span>
        </div>
        <div className="bl-list" ref={listRef}>
          {rules.length === 0 && <div className="bl-empty">{t("ruleEmptyList")}</div>}
          {rules.map((r, i) => (
            <div
              className={`bl-rule rule-row${r.enabled ? "" : " paused"}${rules.length > 1 ? " sortable" : ""}${drag?.from === i ? " dragging" : ""}${drag ? " drag-active" : ""}`}
              key={r.id}
              style={drag ? { transform: `translateY(${shiftOf(i)}px)` } : undefined}
              onPointerDown={(e) => startDrag(e, i)}
              title={rules.length > 1 && !drag ? t("ruleDragHint") : undefined}
            >
              {rules.length > 1 && (
                <span className="rule-grip" aria-hidden="true">
                  <Icon name="grip" size={14} />
                </span>
              )}
              <div className="bl-grow">
                <div className="rule-sum">{describeRule(r, t, folders)}</div>
                <div className="bl-meta">
                  {scopeText(r)} · {r.hits > 0 ? t("ruleHits", { n: r.hits }) : t("ruleNoHits")}
                  {!r.enabled && <span className="rule-paused-tag">{t("rulePausedLabel")}</span>}
                </div>
              </div>
              <button
                className={`rule-switch${r.enabled ? " on" : ""}`}
                role="switch"
                aria-checked={r.enabled}
                aria-label={r.enabled ? t("ruleEnabledLabel") : t("rulePausedLabel")}
                title={r.enabled ? t("ruleEnabledLabel") : t("rulePausedLabel")}
                onClick={() => void toggle(r)}
              >
                <span className="rule-switch-knob" />
              </button>
              <button className="icon-btn bl-edit" aria-label={t("ruleEdit")} {...tipAttrs(t("ruleEdit"))} onClick={() => setEditing(r)}>
                <Icon name="compose" size={15} />
              </button>
              <button className="icon-btn bl-del" aria-label={t("ruleDelete")} {...tipAttrs(t("ruleDelete"))} onClick={() => void remove(r)}>
                <Icon name="trash" size={15} />
              </button>
            </div>
          ))}
        </div>
        <p className="bl-footnote">{t("ruleFooterNote")}</p>
      </div>
      {editing && (
        <RuleDialog
          req={{ rule: editing }}
          accounts={accounts.filter((a) => a.enabled)}
          folders={folders}
          hiddenNav={hiddenNav}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            void reload();
          }}
          onError={onError}
          onSuccess={onSuccess}
        />
      )}
    </div>
  );
}
