import { useEffect, useState, type ReactNode } from "react";
import * as api from "../api";
import type { Account, CliAccess, CliLevel, CliStatus } from "../types";
import { useT } from "../context";
import type { TranslationKey } from "../i18n";
import { Icon } from "./Icon";

interface Props {
  accounts: Account[];
  onError: (msg: string) => void;
  onSuccess: (msg: string) => void;
}

const LEVELS: CliLevel[] = ["read", "organize", "send"];
const LEVEL_KEY: Record<CliLevel, TranslationKey> = { read: "cliLevelRead", organize: "cliLevelOrganize", send: "cliLevelSend" };
const LEVEL_HINT: Record<CliLevel, TranslationKey> = {
  read: "cliLevelReadHint",
  organize: "cliLevelOrganizeHint",
  send: "cliLevelSendHint",
};

/** 设置 → AI 智能体：一项「百邮命令行工具」，点「设置」打开授权弹窗。 */
export function AgentsTab({ accounts, onError, onSuccess }: Props) {
  const { t } = useT();
  const [access, setAccess] = useState<CliAccess | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);

  useEffect(() => {
    api
      .getCliAccess()
      .then(setAccess)
      .catch((e) => onError(String(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const status = access
    ? access.enabled
      ? t("agentsStatusOn", { level: t(LEVEL_KEY[access.level]), n: access.accounts.length })
      : t("agentsStatusOff")
    : "";

  return (
    <div className="agents-tab">
      <div className="account-card agent-card">
        <div className="agent-row">
          <span className="agent-icon" aria-hidden="true">
            <Icon name="terminal" size={18} />
          </span>
          <div className="agent-info">
            <div className="agent-title">{t("agentsCliTitle")}</div>
            <div className="faint small agent-desc">{t("agentsCliDesc")}</div>
            {access && <div className={`agent-status${access.enabled ? " on" : ""}`}>{status}</div>}
          </div>
          <span className="grow" />
          <button className="btn small" onClick={() => setDialogOpen(true)} disabled={!access}>
            {t("agentsSettingsBtn")}
          </button>
        </div>
      </div>
      <p className="agents-safety faint small">
        <Icon name="alert" size={13} />
        <span>{t("agentsSafety")}</span>
      </p>
      {dialogOpen && access && (
        <CliDialog
          access={access}
          accounts={accounts}
          onChange={setAccess}
          onClose={() => setDialogOpen(false)}
          onError={onError}
          onSuccess={onSuccess}
        />
      )}
    </div>
  );
}

function CliDialog({
  access,
  accounts,
  onChange,
  onClose,
  onError,
  onSuccess,
}: {
  access: CliAccess;
  accounts: Account[];
  onChange: (a: CliAccess) => void;
  onClose: () => void;
  onError: (msg: string) => void;
  onSuccess: (msg: string) => void;
}) {
  const { t } = useT();

  // 每次改动立即保存（和通用设置一样），保存失败时提示并回到服务器上的值
  const save = async (next: CliAccess) => {
    onChange(next);
    try {
      const saved = await api.setCliAccess(next);
      onChange(saved);
    } catch (e) {
      onError(String(e));
      try {
        onChange(await api.getCliAccess());
      } catch {
        /* 保持现状 */
      }
    }
  };

  const toggleAccount = (id: string) => {
    const has = access.accounts.includes(id);
    void save({ ...access, accounts: has ? access.accounts.filter((x) => x !== id) : [...access.accounts, id] });
  };

  return (
    <div className="modal-backdrop inner" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="cli-dialog" role="dialog" aria-label={t("cliDialogTitle")}>
        <header className="cli-dialog-head">
          <span className="agent-icon" aria-hidden="true">
            <Icon name="terminal" size={16} />
          </span>
          <span className="cli-dialog-title">{t("cliDialogTitle")}</span>
          <span className="grow" />
          <button className="icon-btn ghost" onClick={onClose} aria-label={t("closeOverlay")}>
            <Icon name="x" size={14} />
          </button>
        </header>
        <div className="cli-dialog-body">
          <CliRow label={t("cliEnable")} hint={t("cliEnableHint")}>
            <Toggle on={access.enabled} onChange={(v) => void save({ ...access, enabled: v })} />
          </CliRow>

          <div className="cli-section">
            <div className="cli-section-title">{t("cliAccountsLabel")}</div>
            <div className="faint small cli-section-hint">{t("cliAccountsHint")}</div>
            <div className="cli-accounts">
              {accounts.length === 0 && <div className="faint small cli-empty">{t("cliNoAccounts")}</div>}
              {accounts.map((acc) => {
                const checked = access.accounts.includes(acc.id);
                return (
                  <button
                    key={acc.id}
                    className={`cli-account${checked ? " on" : ""}`}
                    role="checkbox"
                    aria-checked={checked}
                    onClick={() => toggleAccount(acc.id)}
                  >
                    <span className="cli-check" aria-hidden="true">
                      {checked && <Icon name="check" size={12} />}
                    </span>
                    <span className="avatar small" style={{ background: acc.color }}>
                      {acc.displayName.slice(0, 1)}
                    </span>
                    <span className="cli-account-text">
                      <span className="cli-account-name">{acc.displayName}</span>
                      {acc.displayName !== acc.email && <span className="faint small">{acc.email}</span>}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          <div className="cli-section">
            <div className="cli-section-title">{t("cliLevelLabel")}</div>
            <div className="segmented cli-level">
              {LEVELS.map((lv) => (
                <button key={lv} className={access.level === lv ? "on" : ""} aria-pressed={access.level === lv} onClick={() => void save({ ...access, level: lv })}>
                  {t(LEVEL_KEY[lv])}
                </button>
              ))}
            </div>
            <div className="faint small cli-section-hint">{t(LEVEL_HINT[access.level])}</div>
          </div>

          <CliInstall onError={onError} onSuccess={onSuccess} />
        </div>
      </div>
    </div>
  );
}

function CliInstall({ onError, onSuccess }: { onError: (msg: string) => void; onSuccess: (msg: string) => void }) {
  const { t } = useT();
  const [status, setStatus] = useState<CliStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    api
      .getCliStatus()
      .then(setStatus)
      .catch((e) => onError(String(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const install = async () => {
    setBusy(true);
    try {
      const s = await api.installCli();
      setStatus(s);
      onSuccess(t("cliInstallDone"));
    } catch (e) {
      onError(t("cliInstallFailed", { e: String(e) }));
    } finally {
      setBusy(false);
    }
  };

  const copy = async () => {
    if (!status) return;
    try {
      await navigator.clipboard.writeText(status.example);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      /* 剪贴板不可用时不打扰用户 */
    }
  };

  return (
    <div className="cli-section">
      <div className="cli-section-title">{t("cliInstallLabel")}</div>
      {status && !status.bundled ? (
        <div className="faint small cli-section-hint">{t("cliNotBundled")}</div>
      ) : (
        <div className="cli-install-row">
          <div className="cli-install-text">
            {status?.installed ? (
              <div className="cli-installed">
                <Icon name="check" size={13} />
                <span>{t("cliInstalled", { path: status.linkPath })}</span>
              </div>
            ) : (
              <div className="faint small">{t("cliNotInstalled")}</div>
            )}
          </div>
          <span className="grow" />
          <button className="btn small" onClick={install} disabled={busy || !status}>
            {status?.installed ? t("cliReinstallBtn") : t("cliInstallBtn")}
          </button>
        </div>
      )}
      {status?.installed && !status.inPath && <div className="faint small cli-section-hint">{t("cliPathHint")}</div>}
      {status && (
        <div className="cli-example">
          <div className="faint small">{t("cliExampleLabel")}</div>
          <div className="cli-example-row">
            <code>{status.example}</code>
            <button className="btn small" onClick={copy}>
              {copied ? t("cliCopied") : t("cliCopy")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

function CliRow({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="setting-row">
      <div className="setting-label">
        <div>{label}</div>
        {hint && <div className="faint small">{hint}</div>}
      </div>
      <div>{children}</div>
    </div>
  );
}

function Toggle({ on, onChange }: { on: boolean; onChange: (v: boolean) => void }) {
  return (
    <button className={`toggle${on ? " on" : ""}`} role="switch" aria-checked={on} onClick={() => onChange(!on)}>
      <span className="knob" />
    </button>
  );
}
