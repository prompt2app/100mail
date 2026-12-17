// 设置 → 收件规则（第 38 节）：列表（条件 → 动作，已处理 N 封）、启用/暂停、编辑、删除。
// 样式与「屏蔽列表」页统一（复用 bl- 系列类名）。
import { useCallback, useEffect, useState } from "react";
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
        <div className="bl-list">
          {rules.length === 0 && <div className="bl-empty">{t("ruleEmptyList")}</div>}
          {rules.map((r) => (
            <div className={`bl-rule rule-row${r.enabled ? "" : " paused"}`} key={r.id}>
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
