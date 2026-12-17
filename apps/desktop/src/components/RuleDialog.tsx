// 收件规则弹窗（第 38 节）：新建（按当前邮件预填）或编辑已有规则。
import { useEffect, useMemo, useState } from "react";
import * as api from "../api";
import { hiddenFolderKey, type Account, type Address, type Folder, type Id, type MailRule, type RuleAction, type RuleConditions, type RuleSaveResult } from "../types";
import { useT } from "../context";
import { useExclusivePopup } from "../popups";
import { folderDisplayName } from "../utils";
import { hasAnyCondition, ruleKeywordOf } from "../rules";
import { Icon } from "./Icon";

/** 新建：按这封邮件预填；编辑：传入已有规则 */
export interface RuleRequest {
  message?: { accountId: Id; from: Address; subject: string };
  rule?: MailRule;
}

interface Props {
  req: RuleRequest;
  /** 启用中的账号（停用的账号不出现在范围与文件夹里） */
  accounts: Account[];
  folders: Folder[];
  /** 侧栏里隐藏的项目（settings.hiddenNav）：隐藏的文件夹不出现在「移到文件夹」里，正在编辑的规则指向的除外 */
  hiddenNav?: string[];
  onClose: () => void;
  onDone: (res: RuleSaveResult) => void;
  onError: (msg: string) => void;
  onSuccess: (msg: string) => void;
}

type ActKind = "folder" | "archive" | "markRead" | "trash";
const NEW_FOLDER = "__new__";

export function RuleDialog({ req, accounts, folders, hiddenNav, onClose, onDone, onError, onSuccess }: Props) {
  const { t } = useT();
  const editing = req.rule;
  const homeId: Id | undefined = editing?.accountId ?? req.message?.accountId ?? accounts[0]?.id;
  const homeAccount = accounts.find((a) => a.id === homeId);

  // 条件：编辑时用规则原值；新建时按邮件预填（发件人地址、主题核心词，域名默认不勾）
  const seed: RuleConditions = editing?.conditions ?? {
    fromAddress: req.message?.from.email.toLowerCase(),
    fromDomain: undefined,
    subjectContains: req.message ? ruleKeywordOf(req.message.subject) || undefined : undefined,
  };
  const seedDomain = (req.message?.from.email.split("@")[1] ?? "").toLowerCase();
  const [cFrom, setCFrom] = useState(!!seed.fromAddress);
  const [fromAddr, setFromAddr] = useState(seed.fromAddress ?? "");
  const [cDomain, setCDomain] = useState(!!seed.fromDomain);
  const [domain, setDomain] = useState(seed.fromDomain ?? seedDomain);
  const [cSubject, setCSubject] = useState(!!seed.subjectContains);
  const [subject, setSubject] = useState(seed.subjectContains ?? "");

  // 范围：仅此账号 / 所有账号
  const [scope, setScope] = useState<"this" | "all">(editing ? (editing.accountId ? "this" : "all") : "this");
  // 动作
  const folderOptions = useMemo(() => {
    const pool = scope === "this" ? folders.filter((f) => f.accountId === homeId) : folders.filter((f) => accounts.some((a) => a.id === f.accountId));
    const seen = new Map<string, { path: string; name: string }>();
    const hidden = new Set(hiddenNav ?? []);
    const current = editing?.action.kind === "folder" ? editing.action.path : undefined;
    for (const f of pool) {
      if (f.role !== "other" || seen.has(f.path)) continue;
      if (hidden.has(hiddenFolderKey(f.id)) && f.path !== current) continue;
      seen.set(f.path, { path: f.path, name: folderDisplayName(f, t) });
    }
    const list = [...seen.values()].sort((a, b) => a.name.localeCompare(b.name));
    // 编辑时规则指向的文件夹即使本地列表里没有，也要显示出来
    if (editing?.action.kind === "folder" && !seen.has(editing.action.path)) list.unshift({ path: editing.action.path, name: editing.action.path });
    return list;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [folders, scope, homeId, accounts, hiddenNav]);
  const initialAct: ActKind = editing ? (editing.action.kind === "newFolder" ? "folder" : editing.action.kind) : "folder";
  const [actKind, setActKind] = useState<ActKind>(initialAct);
  // 新建时默认选第一个自定义文件夹（与下拉框显示一致）
  const [folderPath, setFolderPath] = useState<string>(
    editing?.action.kind === "folder" ? editing.action.path : (folderOptions[0]?.path ?? ""),
  );
  const [newMode, setNewMode] = useState<boolean>(!editing && folderOptions.length === 0);
  const [newName, setNewName] = useState("");
  // 同时处理已收到的：新建默认勾选，编辑默认不勾（编辑不应悄悄改动已有邮件）
  const [applyExisting, setApplyExisting] = useState(!editing);
  const [preview, setPreview] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);

  useExclusivePopup(true, onClose);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const conditions: RuleConditions = {
    fromAddress: cFrom && fromAddr.trim() ? fromAddr.trim().toLowerCase() : undefined,
    fromDomain: cDomain && domain.trim() ? domain.trim().replace(/^@/, "").toLowerCase() : undefined,
    subjectContains: cSubject && subject.trim() ? subject.trim() : undefined,
  };
  const condKey = JSON.stringify(conditions);
  const condOk = hasAnyCondition(conditions);
  const scopeAccountId = scope === "this" ? homeId : undefined;

  // 「同时处理已收到的 N 封」实时数量（输入停顿 200ms 后查询）
  useEffect(() => {
    if (!condOk) {
      setPreview(null);
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      api
        .previewRule(JSON.parse(condKey) as RuleConditions, scopeAccountId)
        .then((n) => {
          if (!cancelled) setPreview(n);
        })
        .catch((e) => onError(String(e)));
    }, 200);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [condKey, scopeAccountId, condOk]);

  const actionOk = actKind !== "folder" || (newMode ? newName.trim().length > 0 : folderPath.length > 0);
  const canSave = condOk && actionOk && !busy;

  const buildAction = (): RuleAction => {
    switch (actKind) {
      case "folder":
        return newMode ? { kind: "newFolder", name: newName.trim() } : { kind: "folder", path: folderPath };
      case "archive":
        return { kind: "archive" };
      case "markRead":
        return { kind: "markRead" };
      case "trash":
        return { kind: "trash" };
    }
  };

  const save = async () => {
    if (!canSave) return;
    setBusy(true);
    try {
      const action = buildAction();
      let res: RuleSaveResult;
      if (editing) {
        res = await api.updateRule({ ...editing, conditions, action, accountId: scopeAccountId }, applyExisting);
        onSuccess(t("ruleUpdated"));
      } else {
        res = await api.addRule({ conditions, action, accountId: scopeAccountId, applyExisting });
        onSuccess(applyExisting && res.affected > 0 ? t("ruleCreatedWith", { n: res.affected }) : t("ruleCreated"));
      }
      onDone(res);
    } catch (e) {
      onError(String(e));
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="rule-dialog" role="dialog" aria-label={editing ? t("ruleEditTitle") : t("ruleDialogTitle")}>
        <div className="rule-head">
          <div className="rule-icon">
            <Icon name="funnel" size={18} />
          </div>
          <h3>{editing ? t("ruleEditTitle") : t("ruleDialogTitle")}</h3>
        </div>

        <p className="rule-label">{t("ruleWhen")}</p>
        <div className="rule-conds">
          <div className={`rule-cond${cFrom ? " on" : ""}`}>
            <input type="checkbox" aria-label={t("ruleFromIs")} checked={cFrom} onChange={(e) => setCFrom(e.target.checked)} />
            <span className="rule-cond-key">{t("ruleFromIs")}</span>
            <input className="rule-cond-input" value={fromAddr} onFocus={() => setCFrom(true)} onChange={(e) => setFromAddr(e.target.value)} />
          </div>
          <div className={`rule-cond${cDomain ? " on" : ""}`}>
            <input type="checkbox" aria-label={t("ruleDomainIs")} checked={cDomain} onChange={(e) => setCDomain(e.target.checked)} />
            <span className="rule-cond-key">{t("ruleDomainIs")}</span>
            <input className="rule-cond-input" value={domain} onFocus={() => setCDomain(true)} onChange={(e) => setDomain(e.target.value.replace(/^@/, ""))} />
          </div>
          <div className={`rule-cond${cSubject ? " on" : ""}`}>
            <input type="checkbox" aria-label={t("ruleCondSubject")} checked={cSubject} onChange={(e) => setCSubject(e.target.checked)} />
            <span className="rule-cond-key">{t("ruleCondSubject")}</span>
            <input className="rule-cond-input" value={subject} onFocus={() => setCSubject(true)} onChange={(e) => setSubject(e.target.value)} />
          </div>
          {!condOk && <p className="rule-warn">{t("ruleCondNone")}</p>}
        </div>

        <p className="rule-label">{t("ruleThen")}</p>
        <div className="rule-acts" role="radiogroup">
          <label className={`rule-act${actKind === "folder" ? " on" : ""}`}>
            <input type="radio" name="rule-act" checked={actKind === "folder"} onChange={() => setActKind("folder")} />
            <span>{t("ruleActFolder")}</span>
            {actKind === "folder" && (
              <span className="rule-folder">
                <span className="rule-select-wrap">
                  <select
                    aria-label={t("ruleActFolder")}
                    value={newMode ? NEW_FOLDER : folderPath}
                    onChange={(e) => {
                      if (e.target.value === NEW_FOLDER) setNewMode(true);
                      else {
                        setNewMode(false);
                        setFolderPath(e.target.value);
                      }
                    }}
                  >
                    {folderOptions.length === 0 && !newMode && <option value="">{t("ruleChooseFolder")}</option>}
                    {folderOptions.map((o) => (
                      <option key={o.path} value={o.path}>
                        {o.name}
                      </option>
                    ))}
                    <option value={NEW_FOLDER}>{t("ruleActNewFolder")}</option>
                  </select>
                </span>
                {newMode && (
                  <input
                    className="rule-new-folder"
                    autoFocus
                    value={newName}
                    placeholder={t("ruleNewFolderPlaceholder")}
                    aria-label={t("ruleActNewFolder")}
                    onChange={(e) => setNewName(e.target.value)}
                  />
                )}
              </span>
            )}
          </label>
          <label className={`rule-act${actKind === "archive" ? " on" : ""}`}>
            <input type="radio" name="rule-act" checked={actKind === "archive"} onChange={() => setActKind("archive")} />
            <span>{t("ruleActArchive")}</span>
          </label>
          <label className={`rule-act${actKind === "markRead" ? " on" : ""}`}>
            <input type="radio" name="rule-act" checked={actKind === "markRead"} onChange={() => setActKind("markRead")} />
            <span>{t("ruleActRead")}</span>
          </label>
          <label className={`rule-act${actKind === "trash" ? " on" : ""}`}>
            <input type="radio" name="rule-act" checked={actKind === "trash"} onChange={() => setActKind("trash")} />
            <span>{t("ruleActTrash")}</span>
          </label>
        </div>

        <label className="check-row rule-apply">
          <input type="checkbox" checked={applyExisting} onChange={(e) => setApplyExisting(e.target.checked)} />
          <span>{t("ruleApplyExisting", { n: preview ?? "…" })}</span>
        </label>
        <div className="rule-scope" role="radiogroup">
          <label className={scope === "this" ? "on" : ""}>
            <input type="radio" name="rule-scope" checked={scope === "this"} disabled={!homeAccount} onChange={() => setScope("this")} />
            <span>{t("ruleScopeThis", { a: homeAccount?.displayName ?? "" })}</span>
          </label>
          <label className={scope === "all" ? "on" : ""}>
            <input type="radio" name="rule-scope" checked={scope === "all"} onChange={() => setScope("all")} />
            <span>{t("ruleScopeAll")}</span>
          </label>
        </div>

        <div className="rule-foot">
          <button className="btn" onClick={onClose}>
            {t("cancel")}
          </button>
          <button className="btn primary" onClick={() => void save()} disabled={!canSave}>
            {editing ? t("ruleSaveEdit") : t("ruleSave")}
          </button>
        </div>
      </div>
    </div>
  );
}
