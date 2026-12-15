import { useCallback, useEffect, useMemo, useState } from "react";
import * as api from "../api";
import type { Account, BlockAction, BlockImportResult, BlockLogEntry, BlockRule, Settings } from "../types";
import { useT } from "../context";
import { formatDateTime } from "../utils";
import { Icon } from "./Icon";
import { tipAttrs } from "./Tooltip";

interface Props {
  accounts: Account[];
  settings: Settings;
  onSettings: (s: Settings) => void;
  onRefreshLists: () => void;
  onError: (msg: string) => void;
  onSuccess: (msg: string) => void;
}

/** 设置 → 黑名单：规则列表 / 添加 / 批量导入 / 删除 / 搜索 / 拦截记录与恢复 / 处理方式 */
export function BlocklistTab({ accounts, settings, onSettings, onRefreshLists, onError, onSuccess }: Props) {
  const { t, lang } = useT();
  const [rules, setRules] = useState<BlockRule[]>([]);
  const [log, setLog] = useState<BlockLogEntry[]>([]);
  const [query, setQuery] = useState("");
  const [newPattern, setNewPattern] = useState("");
  const [newScope, setNewScope] = useState<string>("");
  const [importOpen, setImportOpen] = useState(false);
  const [importText, setImportText] = useState("");
  const [importResult, setImportResult] = useState<BlockImportResult | null>(null);
  const [pendingAction, setPendingAction] = useState<BlockAction | null>(null);
  // 「已拦截」默认收起，屏蔽列表能多显示几条；点标题再展开
  const [logOpen, setLogOpen] = useState(false);

  const accName = (id?: string) => (id ? accounts.find((a) => a.id === id)?.displayName ?? t("accountGone") : t("allAccounts"));

  const reload = useCallback(async () => {
    try {
      const [r, l] = await Promise.all([api.listBlocklist(), api.listBlockLog(100)]);
      setRules(r);
      setLog(l);
    } catch (e) {
      onError(String(e));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    void reload();
    return api.onBlocked(() => void reload());
  }, [reload]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return rules;
    return rules.filter((r) => r.pattern.includes(q) || accName(r.accountId).toLowerCase().includes(q));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rules, query, accounts]);

  const add = async () => {
    try {
      await api.addBlockRule(newPattern, newScope || undefined);
      setNewPattern("");
      onSuccess(t("blockRuleAdded"));
      await reload();
    } catch (e) {
      onError(String(e));
    }
  };

  const remove = async (id: string) => {
    try {
      await api.removeBlockRule(id);
      await reload();
    } catch (e) {
      onError(String(e));
    }
  };

  const runImport = async () => {
    const lines = importText.split(/\r?\n/);
    try {
      const res = await api.importBlockRules(lines, newScope || undefined);
      setImportResult(res);
      if (res.added > 0) onSuccess(t("importedCount", { n: res.added }));
      await reload();
    } catch (e) {
      onError(String(e));
    }
  };

  const restore = async (entry: BlockLogEntry) => {
    try {
      await api.restoreBlocked(entry.id, true);
      onSuccess(t("restoredToast"));
      onRefreshLists();
      await reload();
    } catch (e) {
      onError(String(e));
    }
  };

  const actionLabel = (a: BlockAction) => (a === "trash" ? t("blockActTrash") : a === "junk" ? t("blockActJunk") : t("blockActDelete"));

  return (
    <div className="blocklist-tab">
      <div className="bl-section">
        <div className="bl-row">
          <div className="bl-grow">
            <div className="bl-title">{t("blockActionLabel")}</div>
            <div className="bl-hint">{t("blockActionHint")}</div>
          </div>
          <div className="segmented" role="tablist">
            {(["trash", "junk", "delete"] as BlockAction[]).map((a) => (
              <button
                key={a}
                role="tab"
                aria-selected={settings.blockAction === a}
                className={settings.blockAction === a ? "on" : ""}
                onClick={() => {
                  if (a === "delete") setPendingAction(a);
                  else {
                    setPendingAction(null);
                    onSettings({ ...settings, blockAction: a });
                  }
                }}
              >
                {actionLabel(a)}
              </button>
            ))}
          </div>
        </div>
        {pendingAction === "delete" && (
          <div className="bl-confirm">
            <span>{t("blockDeleteConfirm")}</span>
            <button className="btn small" onClick={() => setPendingAction(null)}>
              {t("cancel")}
            </button>
            <button
              className="btn small danger"
              onClick={() => {
                setPendingAction(null);
                onSettings({ ...settings, blockAction: "delete" });
              }}
            >
              {t("blockConfirmDelete")}
            </button>
          </div>
        )}
      </div>

      <div className="bl-section">
        <div className="bl-head">
          <div className="bl-title">{t("blockRules")}</div>
          <span className="bl-count">{rules.length || ""}</span>
          <span className="grow" />
          <label className="search-box bl-search">
            <Icon name="search" size={14} />
            <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("searchRules")} aria-label={t("searchRules")} />
          </label>
        </div>

        <div className="bl-add">
          <input
            value={newPattern}
            onChange={(e) => setNewPattern(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && void add()}
            placeholder={t("blockInputPlaceholder")}
            aria-label={t("blockInputPlaceholder")}
          />
          <span className="bl-select-wrap">
            <select value={newScope} onChange={(e) => setNewScope(e.target.value)} aria-label={t("blockScopeLabel")}>
              <option value="">{t("allAccounts")}</option>
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {t("onlyAccount", { a: a.displayName })}
                </option>
              ))}
            </select>
            <span className="bl-select-chev" aria-hidden="true">
              <Icon name="chevronDown" size={12} strokeWidth={2} />
            </span>
          </span>
          <button className="btn primary small" onClick={() => void add()} disabled={!newPattern.trim()}>
            {t("addRule")}
          </button>
          <button className="btn small" onClick={() => setImportOpen((v) => !v)}>
            {t("importRules")}
          </button>
        </div>

        {importOpen && (
          <div className="bl-import">
            <textarea
              value={importText}
              onChange={(e) => setImportText(e.target.value)}
              placeholder={t("importPlaceholder")}
              aria-label={t("importPlaceholder")}
              rows={5}
            />
            <div className="bl-row">
              <span className="bl-hint">{t("importHint")}</span>
              <span className="grow" />
              <button className="btn small primary" onClick={() => void runImport()} disabled={!importText.trim()}>
                {t("doImport")}
              </button>
            </div>
            {importResult && (
              <div className="bl-hint">
                {t("importSummary", { a: importResult.added, e: importResult.existing, i: importResult.invalid.length })}
                {importResult.invalid.length > 0 && <div className="bl-invalid">{importResult.invalid.join("，")}</div>}
              </div>
            )}
          </div>
        )}

        <div className="bl-list">
          {filtered.length === 0 && <div className="bl-empty">{rules.length ? t("noRuleMatch") : t("noRules")}</div>}
          {filtered.map((r) => (
            <div className="bl-rule" key={r.id}>
              <div className="bl-grow">
                <code className="bl-pattern">{r.pattern}</code>
                <div className="bl-meta">
                  {accName(r.accountId)} · {t("addedAt", { d: formatDateTime(r.createdAt, lang) })} · {t("hitsCount", { n: r.hits })}
                  {r.lastHitAt ? ` · ${t("lastHit", { d: formatDateTime(r.lastHitAt, lang) })}` : ""}
                </div>
              </div>
              <button className="icon-btn bl-del" aria-label={t("delete")} {...tipAttrs(t("delete"))} onClick={() => void remove(r.id)}>
                <Icon name="trash" size={15} />
              </button>
            </div>
          ))}
        </div>
      </div>

      <div className={`bl-section bl-log-section${logOpen ? " open" : ""}`}>
        <button type="button" className="bl-head bl-toggle" aria-expanded={logOpen} onClick={() => setLogOpen((v) => !v)}>
          <span className="bl-chev" aria-hidden="true">
            <Icon name="chevronDown" size={12} strokeWidth={2} />
          </span>
          <span className="bl-title">{t("blockedRecent")}</span>
          <span className="bl-count">{log.length || ""}</span>
          <span className="grow" />
          <span className="bl-hint">{logOpen ? t("blockLogHide") : t("blockLogShow")}</span>
        </button>
        {logOpen && (
        <div className="bl-list">
          {log.length === 0 && <div className="bl-empty">{t("noBlockLog")}</div>}
          {log.map((e) => (
            <div className="bl-rule bl-log-row" key={e.id}>
              <div className="bl-grow">
                <div className="bl-log-top">
                  <span className="bl-from">{e.from}</span>
                  <span className="bl-meta">
                    {formatDateTime(e.date, lang)} · {actionLabel(e.action)}
                    {e.restored ? ` · ${t("restoredTag")}` : ""}
                  </span>
                </div>
                <div className="bl-subject">{e.subject || t("noSubject")}</div>
              </div>
              {e.action !== "delete" && !e.restored && (
                <button className="icon-btn bl-edit" aria-label={t("restore")} {...tipAttrs(t("restoreAndUnblock"))} onClick={() => void restore(e)}>
                  <Icon name="undo" size={15} />
                </button>
              )}
            </div>
          ))}
        </div>
        )}
        {logOpen && <p className="bl-footnote">{t("blockFooterNote")}</p>}
      </div>
    </div>
  );
}
