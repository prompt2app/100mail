import { KEY_ACTIONS, KEYMAP_EVENT, isCustom, keyLabel, keysFor, resetAll, resetKey, setKey, type KeyAction } from "../keymap";
import { plainToSignature, signatureToPlain } from "../signature";
import { useEffect, useState, type ReactNode } from "react";
import type { Account, Settings } from "../types";
import { NAV_ITEM_KEYS, hiddenFolderKey, type Folder } from "../types";
import { useT } from "../context";
import type { TranslationKey } from "../i18n";
import { ensureNotificationPermission, getAutostart, openLink, setAutostart, removeAccount, setAccountEnabled, updateAccount } from "../api";
import { getVersion } from "@tauri-apps/api/app";
import { Icon } from "./Icon";
import { BlocklistTab } from "./BlocklistTab";
import { RulesTab } from "./RulesTab";
import { AgentsTab } from "./AgentsTab";
import { openFeedback } from "../feedback";
import { IS_WIN, keyCap } from "../platform";
import { LANG_OPTIONS } from "../i18n";

type Tab = "accounts" | "general" | "blocklist" | "rules" | "agents" | "shortcuts";

interface Props {
  accounts: Account[];
  /** 文件夹（「侧栏」里列出隐藏了的文件夹，可以重新显示） */
  folders?: Folder[];
  settings: Settings;
  onSettings: (s: Settings) => void;
  onAccountsChanged: () => void;
  onAddAccount: () => void;
  onRefreshLists: () => void;
  onClose: () => void;
  onError: (msg: string) => void;
  onSuccess: (msg: string) => void;
}

const ACCENT_SWATCHES = ["#0053CE", "#0EA5A4", "#F59E0B", "#EF4444", "#22C55E", "#3B82F6", "#EC4899", "#64748B"];

/** 设置窗口底部「关于」：版本、作者、去试试、反馈问题（和百密设置页的「关于」一样）。 */
function AboutFooter({ settings }: { settings: Settings }) {
  const { t } = useT();
  const [version, setVersion] = useState("");
  // 作者链接到官网（按界面语言：中文首页 / en / ja），不跳 GitHub
  const site = t("aboutBuilderUrl").split("?")[0];
  useEffect(() => {
    getVersion().then(setVersion).catch(() => setVersion(""));
  }, []);
  return (
    <footer className="settings-about">
      <div className="settings-about-text">
        <div>
          {t("aboutAppName")} {version} · {t("aboutAuthor")}{" "}
          <a href={site} onClick={(e) => { e.preventDefault(); void openLink(site); }}>prompt2app</a>
        </div>
        <div>
          {t("aboutMadeWith")}{" "}
          <a href={t("aboutBuilderUrl")} onClick={(e) => { e.preventDefault(); void openLink(t("aboutBuilderUrl")); }}>{t("aboutTryIt")}</a>
        </div>
      </div>
      <button className="btn small" onClick={() => void openFeedback(settings)}>{t("feedbackButton")}</button>
    </footer>
  );
}

export function SettingsPanel(props: Props) {
  const { t } = useT();
  const [tab, setTab] = useState<Tab>("accounts");
  const tabs: { id: Tab; label: string }[] = [
    { id: "accounts", label: t("tabAccounts") },
    { id: "general", label: t("tabGeneral") },
    { id: "blocklist", label: t("tabBlocklist") },
    { id: "rules", label: t("tabRules") },
    { id: "agents", label: t("tabAgents") },
    { id: "shortcuts", label: t("tabShortcuts") },
  ];
  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && props.onClose()}>
      <div className="settings" role="dialog" aria-label={t("settingsTitle")}>
        <header className="settings-head">
          <nav className="settings-tabs" role="tablist">
            {tabs.map((x) => (
              <button key={x.id} role="tab" aria-selected={tab === x.id} className={tab === x.id ? "on" : ""} onClick={() => setTab(x.id)}>
                {x.label}
              </button>
            ))}
          </nav>
          <span className="grow" />
          <button className="icon-btn ghost" onClick={props.onClose} aria-label={t("closeOverlay")}>
            <Icon name="x" size={14} />
          </button>
        </header>
        <div className="settings-body">
          {tab === "accounts" && <AccountsTab {...props} />}
          {tab === "general" && <GeneralTab settings={props.settings} onChange={props.onSettings} folders={props.folders ?? []} accounts={props.accounts} />}
          {tab === "blocklist" && (
            <BlocklistTab
              accounts={props.accounts}
              settings={props.settings}
              onSettings={props.onSettings}
              onRefreshLists={props.onRefreshLists}
              onError={props.onError}
              onSuccess={props.onSuccess}
            />
          )}
          {tab === "rules" && <RulesTab accounts={props.accounts} hiddenNav={props.settings.hiddenNav} onError={props.onError} onSuccess={props.onSuccess} />}
          {tab === "agents" && <AgentsTab accounts={props.accounts} onError={props.onError} onSuccess={props.onSuccess} />}
          {tab === "shortcuts" && <ShortcutsTab />}
        </div>
        <AboutFooter settings={props.settings} />
      </div>
    </div>
  );
}

function AccountsTab(props: Props) {
  const { t } = useT();
  const [editing, setEditing] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState<string | null>(null);

  return (
    <div className="accounts-tab">
      <div className="section-head">
        <h3>{t("accountsHeading")}</h3>
        <span className="grow" />
        <button className="btn small" onClick={props.onAddAccount}>
          <Icon name="plus" size={13} />
          {t("addAccount")}
        </button>
      </div>
      {props.accounts.map((acc) => (
        <div className={`account-card${acc.enabled ? "" : " disabled"}`} key={acc.id}>
          <div className="account-card-row">
            <span className="avatar small" style={{ background: acc.color }}>
              {acc.displayName.slice(0, 1)}
            </span>
            <div className="account-card-info">
              <div className="account-card-name">
                {acc.displayName}
                {!acc.enabled && <span className="acc-disabled-tag">{t("accountDisabledTag")}</span>}
              </div>
              {acc.displayName !== acc.email && <div className="faint small">{acc.email}</div>}
              <div className="faint small">
                {!acc.enabled
                  ? t("accountDisabledHint")
                  : acc.status === "syncing"
                    ? t("syncing")
                    : acc.status === "error"
                      ? `${t("accountError")}：${acc.lastError ?? ""}`
                      : `${acc.imap.host} · ${acc.smtp.host}`}
              </div>
            </div>
            <span className="grow" />
            <button
              className="link-btn"
              onClick={async () => {
                try {
                  await setAccountEnabled(acc.id, !acc.enabled);
                  props.onAccountsChanged();
                  props.onSuccess(t(acc.enabled ? "accountDisabledToast" : "accountEnabledToast"));
                } catch (e) {
                  props.onError(String(e));
                }
              }}
            >
              {acc.enabled ? t("accountDisable") : t("accountEnable")}
            </button>
            <button className="link-btn" onClick={() => setEditing(editing === acc.id ? null : acc.id)}>
              {t("editAccount")}
            </button>
            {confirmRemove === acc.id ? (
              <span className="confirm-remove">
                <span className="small">{t("removeAccountConfirm", { e: acc.email })}</span>
                <button
                  className="btn small danger"
                  onClick={async () => {
                    try {
                      await removeAccount(acc.id);
                      setConfirmRemove(null);
                      props.onAccountsChanged();
                      props.onSuccess(t("removeAccount"));
                    } catch (e) {
                      props.onError(String(e));
                    }
                  }}
                >
                  {t("removeAccount")}
                </button>
                <button className="btn small" onClick={() => setConfirmRemove(null)}>
                  {t("cancel")}
                </button>
              </span>
            ) : (
              <button className="link-btn danger" onClick={() => setConfirmRemove(acc.id)}>
                {t("removeAccount")}
              </button>
            )}
          </div>
          {editing === acc.id && (
            <AccountEditor
              account={acc}
              onSaved={() => {
                setEditing(null);
                props.onAccountsChanged();
                props.onSuccess(t("accountSaved"));
              }}
              onError={props.onError}
              onCancel={() => setEditing(null)}
            />
          )}
        </div>
      ))}
      {props.accounts.length === 0 && <div className="empty-state small"><div className="empty-hint">{t("noAccountBody")}</div></div>}
    </div>
  );
}

function AccountEditor({ account, onSaved, onError, onCancel }: { account: Account; onSaved: () => void; onError: (m: string) => void; onCancel: () => void }) {
  const { t } = useT();
  const [name, setName] = useState(account.displayName);
  const [color, setColor] = useState(account.color);
  const [password, setPassword] = useState("");
  const [sig, setSig] = useState(signatureToPlain(account.signature));
  const [saving, setSaving] = useState(false);

  const save = async () => {
    setSaving(true);
    try {
      await updateAccount(
        { ...account, displayName: name.trim() || account.displayName, color, signature: plainToSignature(sig) },
        password ? password : undefined,
      );
      onSaved();
    } catch (e) {
      onError(String(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="account-editor">
      <label className="form-row">
        <span>{t("accountDisplayName")}</span>
        <input value={name} onChange={(e) => setName(e.target.value)} />
      </label>
      <div className="form-row">
        <span>{t("accountColor")}</span>
        <div className="swatches">
          {ACCENT_SWATCHES.map((c) => (
            <button
              key={c}
              className={`swatch${c === color ? " on" : ""}`}
              style={{ background: c }}
              onClick={() => setColor(c)}
              aria-label={c}
            />
          ))}
        </div>
      </div>
      <label className="form-row">
        <span>{t("accountPassword")}</span>
        <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder="••••••••••••" autoComplete="new-password" />
      </label>
      <label className="form-row top">
        <span>{t("accountSignature")}</span>
        {/* 签名多长就显示多高（3~16 行），不用在小框里来回滚 */}
        <textarea rows={Math.min(16, Math.max(3, sig.split("\n").length + 1))} value={sig} onChange={(e) => setSig(e.target.value)} />
      </label>
      <div className="form-actions">
        <button className="btn small" onClick={onCancel} disabled={saving}>
          {t("cancel")}
        </button>
        <button className="btn primary small" onClick={save} disabled={saving}>
          {t("confirm")}
        </button>
      </div>
    </div>
  );
}

function GeneralTab({ settings, onChange, folders, accounts }: { settings: Settings; onChange: (s: Settings) => void; folders: Folder[]; accounts: Account[] }) {
  const { t } = useT();
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => onChange({ ...settings, [k]: v });

  return (
    <div className="general-tab">
      <Group title={t("setGroupAppearance")}>
        <Row label={t("themeLabel")}>
          <Seg
            value={settings.theme}
            options={[
              { v: "system", label: t("themeSystem") },
              { v: "light", label: t("themeLight") },
              { v: "dark", label: t("themeDark") },
            ]}
            onChange={(v) => set("theme", v as Settings["theme"])}
          />
        </Row>
        <Row label={t("uiScaleLabel")} hint={t("uiScaleHint")}>
          <Seg
            value={settings.uiScale}
            options={[
              { v: "small", label: t("uiScaleSmall") },
              { v: "standard", label: t("uiScaleStandard") },
              { v: "large", label: t("uiScaleLarge") },
            ]}
            onChange={(v) => set("uiScale", v as Settings["uiScale"])}
          />
        </Row>
        <Row label={t("languageLabel")}>
          <Seg value={settings.language} options={LANG_OPTIONS} onChange={(v) => set("language", v as Settings["language"])} />
        </Row>
        <Row label={t("senderIconsLabel")} hint={t("senderIconsHint")}>
          <Toggle on={settings.showSenderIcons} onChange={(v) => set("showSenderIcons", v)} />
        </Row>
      </Group>

      <Group title={t("setGroupReading")}>
        <Row label={t("threadedLabel")} hint={t("threadedHint")}>
          <Toggle on={settings.threaded} onChange={(v) => set("threaded", v)} />
        </Row>
        <Row label={t("markReadOnOpenLabel")}>
          <Toggle on={settings.markReadOnOpen} onChange={(v) => set("markReadOnOpen", v)} />
        </Row>
        <Row label={t("remoteImagesLabel")}>
          <Seg
            value={settings.loadRemoteImages}
            options={[
              { v: "never", label: t("remoteNever") },
              { v: "ask", label: t("remoteAsk") },
              { v: "always", label: t("remoteAlways") },
            ]}
            onChange={(v) => set("loadRemoteImages", v as Settings["loadRemoteImages"])}
          />
        </Row>
      </Group>

      <Group title={t("setGroupCompose")}>
        <Row label={t("replyViewLabel")} hint={t("replyViewHint")}>
          <Seg
            value={settings.replyView ?? "quick"}
            options={[
              { v: "quick", label: t("replyViewQuick") },
              { v: "expanded", label: t("replyViewExpanded") },
              { v: "window", label: t("replyViewWindow") },
            ]}
            onChange={(v) => set("replyView", v as Settings["replyView"])}
          />
        </Row>
        <Row label={t("undoSeconds")}>
          <Seg
            value={String(settings.undoSendSeconds)}
            options={[
              { v: "0", label: t("undoOff") },
              { v: "5", label: t("undoSecondsValue", { n: 5 }) },
              { v: "10", label: t("undoSecondsValue", { n: 10 }) },
              { v: "20", label: t("undoSecondsValue", { n: 20 }) },
              { v: "30", label: t("undoSecondsValue", { n: 30 }) },
            ]}
            onChange={(v) => set("undoSendSeconds", Number(v))}
          />
        </Row>
      </Group>

      <Group title={t("setGroupSync")}>
        <Row label={t("syncRangeLabel")} hint={t("syncRangeHint")}>
          <Seg
            value={settings.syncRange ?? "all"}
            options={[
              { v: "recent", label: t("syncRangeRecent") },
              { v: "months3", label: t("syncRangeMonths3") },
              { v: "all", label: t("syncRangeAll") },
            ]}
            onChange={(v) => set("syncRange", v as NonNullable<Settings["syncRange"]>)}
          />
        </Row>
        <Row label={t("notificationsLabel")}>
          <Toggle
            on={settings.notifications}
            onChange={async (v) => {
              if (v) await ensureNotificationPermission().catch(() => false);
              set("notifications", v);
            }}
          />
        </Row>
      </Group>

      <Group title={t("setGroupSystem")}>
        <AutostartRow />
        {!IS_WIN && (
          <Row label={t("hideDockIconLabel")} hint={t("hideDockIconHint")}>
            <Toggle on={!!settings.hideDockIcon} onChange={(v) => set("hideDockIcon", v)} />
          </Row>
        )}
        <Row label={t("autoCheckUpdateLabel")} hint={t("autoCheckUpdateHint")}>
          <Toggle on={settings.autoCheckUpdate !== false} onChange={(v) => set("autoCheckUpdate", v)} />
        </Row>
      </Group>

      <Group title={t("setGroupSidebar")}>
        <Row label={t("sidebarItemsLabel")} hint={t("sidebarItemsHint")}>
          <span />
        </Row>
        {NAV_ITEM_KEYS.map((k) => {
          const hidden = settings.hiddenNav ?? [];
          const label = { snoozed: t("snoozed"), flagged: t("flagged"), scheduled: t("scheduled"), trash: t("trash"), junk: t("junk"), contacts: t("contacts") }[k];
          return (
            <Row key={k} label={label}>
              <Toggle
                on={!hidden.includes(k)}
                onChange={(v) => set("hiddenNav", v ? hidden.filter((x) => x !== k) : [...hidden, k])}
              />
            </Row>
          );
        })}
        {folders
          .filter((f) => (settings.hiddenNav ?? []).includes(hiddenFolderKey(f.id)))
          .map((f) => {
            const hidden = settings.hiddenNav ?? [];
            const key = hiddenFolderKey(f.id);
            const acc = accounts.length > 1 ? accounts.find((a) => a.id === f.accountId)?.email : undefined;
            return (
              <Row key={key} label={f.name} hint={acc}>
                <Toggle on={false} onChange={() => set("hiddenNav", hidden.filter((x) => x !== key))} />
              </Row>
            );
          })}
      </Group>
    </div>
  );
}

/** 设置分组：小标题 + 圆角卡片 */
function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="set-group">
      <h3 className="set-group-title">{title}</h3>
      <div className="set-card">{children}</div>
    </section>
  );
}

/** 开机时打开 100mail：开关读写系统的登录项，开机自动打开时不弹窗口 */
function AutostartRow() {
  const { t } = useT();
  const [on, setOn] = useState<boolean | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    getAutostart().then(setOn).catch(() => setOn(false));
  }, []);
  return (
    <Row label={t("autostartLabel")} hint={err || t(IS_WIN ? "autostartHintWin" : "autostartHint")}>
      <Toggle
        on={!!on}
        onChange={async (v) => {
          setErr("");
          try {
            setOn(await setAutostart(v));
          } catch (e) {
            setErr(t("autostartFailed", { msg: String(e) }));
            setOn(await getAutostart().catch(() => false));
          }
        }}
      />
    </Row>
  );
}

/** 固定不可改的组合键（⌘ 组合、Esc、g i） */
const FIXED_SHORTCUTS: { keys: string[]; label: TranslationKey }[] = [
  { keys: ["⌘", "⇧", "L"], label: "shortcutTheme" },
  { keys: ["⌘", "+", "/", "−"], label: "shortcutZoom" },
  { keys: ["⌘", "↵"], label: "shortcutSend" },
  { keys: ["Esc"], label: "shortcutClose" },
  { keys: ["G", "I"], label: "shortcutInbox" },
];

function ShortcutsTab() {
  const { t } = useT();
  const [, bump] = useState(0);
  const [recording, setRecording] = useState<KeyAction | null>(null);
  const [error, setError] = useState<{ id: KeyAction; msg: string } | null>(null);

  useEffect(() => {
    const on = () => bump((n) => n + 1);
    window.addEventListener(KEYMAP_EVENT, on);
    return () => window.removeEventListener(KEYMAP_EVENT, on);
  }, []);

  // 录制：捕获阶段拦截，避免触发全局快捷键 / 关闭设置
  useEffect(() => {
    if (!recording) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setRecording(null);
        return;
      }
      if (["Shift", "Meta", "Control", "Alt", "CapsLock"].includes(e.key)) return;
      if (e.metaKey || e.ctrlKey || e.altKey) {
        setError({ id: recording, msg: t("keyNoModifier") });
        return;
      }
      const r = setKey(recording, e.key);
      if (r.ok) {
        setError(null);
        setRecording(null);
      } else if (r.reason === "reserved") {
        setError({ id: recording, msg: t("keyReserved", { k: keyLabel(e.key) }) });
      } else {
        const other = KEY_ACTIONS.find((x) => x.id === r.other)!;
        setError({ id: recording, msg: t("keyConflict", { k: keyLabel(e.key), a: t(other.label) }) });
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [recording, t]);

  const anyCustom = KEY_ACTIONS.some((a) => isCustom(a.id));
  return (
    <div className="shortcuts-tab">
      <div className="shortcuts-head">
        <p className="faint small">{t("shortcutsHintEdit")}</p>
        <button className="btn small" disabled={!anyCustom} onClick={() => resetAll()}>
          {t("keyResetAll")}
        </button>
      </div>
      <div className="shortcut-table">
        {KEY_ACTIONS.map((a) => {
          const rec = recording === a.id;
          const custom = isCustom(a.id);
          return (
            <div className={`shortcut-row editable${rec ? " recording" : ""}`} key={a.id}>
              <span className="sc-label">
                {t(a.label)}
                {error?.id === a.id && <span className="sc-error">{error.msg}</span>}
              </span>
              <span className="sc-actions">
                {custom && !rec && (
                  <button className="link-btn small" onClick={() => resetKey(a.id)}>
                    {t("keyReset")}
                  </button>
                )}
                <button
                  className="keys sc-keys"
                  title={t("keyClickToChange")}
                  onClick={() => {
                    setError(null);
                    setRecording(rec ? null : a.id);
                  }}
                >
                  {rec ? (
                    <span className="sc-recording">{t("keyPressNew")}</span>
                  ) : (
                    keysFor(a.id).map((k) => <kbd key={k}>{keyLabel(k)}</kbd>)
                  )}
                </button>
              </span>
            </div>
          );
        })}
      </div>
      <div className="sc-fixed-title faint small">{t("keyFixed")}</div>
      <div className="shortcut-table">
        {FIXED_SHORTCUTS.map((s) => (
          <div className="shortcut-row" key={s.label}>
            <span>{t(s.label)}</span>
            <span className="keys">
              {s.keys.map((k) => (
                <kbd key={k}>{keyCap(k)}</kbd>
              ))}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}

function Row({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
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

function Seg({ value, options, onChange }: { value: string; options: { v: string; label: string }[]; onChange: (v: string) => void }) {
  return (
    <div className="segmented">
      {options.map((o) => (
        <button key={o.v} className={value === o.v ? "on" : ""} aria-pressed={value === o.v} onClick={() => onChange(o.v)}>
          {o.label}
        </button>
      ))}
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
