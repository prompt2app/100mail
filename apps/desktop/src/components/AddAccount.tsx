import { useEffect, useState } from "react";
import type { Account, AuthProviderId, ProviderPreset, ServerConfig } from "../types";
import { useT } from "../context";
import { addAccount, detectProvider, listProviders, oauthCancel, oauthConfigured, oauthStart, onOAuth, openLink } from "../api";
import { isEmail } from "../utils";
import { Icon } from "./Icon";
import { AuthCodeWizard } from "./AuthCodeWizard";
import { ProviderIcon, type ProviderKind } from "./ProviderIcon";
import "../styles/auth-wizard.css";
import { hasTranslation } from "../i18n";

/** 服务商名称和授权码说明跟界面语言走（字典里没有的服务商用后端给的中文原文）。 */
function providerText(t: (k: import("../i18n").TranslationKey) => string, p: { id: string; name: string; authHint: string }) {
  const id = p.id.replace(/-/g, "_");
  const nk = `providerName_${id}`;
  const hk = `providerHint_${id}`;
  return { name: hasTranslation(nk) ? t(nk) : p.name, hint: hasTranslation(hk) ? t(hk) : p.authHint };
}

interface Props {
  onClose: () => void;
  onDone: (account: Account) => void;
  onError: (msg: string) => void;
}

type Step = 1 | 2 | 3;

const EMPTY_SERVER: ServerConfig = { host: "", port: 993, security: "tls" };

type Mode = "choose" | AuthProviderId | "gmail" | "manual";

/** 添加账号：分组列表选择邮箱类型；QQ / 163 / 126 走通用「授权码向导」，Google 走 OAuth，其他走手动配置。 */
export function AddAccount(props: Props) {
  const { t } = useT();
  const [mode, setMode] = useState<Mode>("choose");
  if (mode === "manual") return <ManualAddAccount {...props} />;
  if (mode === "gmail") return <GmailAddAccount {...props} onBack={() => setMode("choose")} />;
  if (mode === "qq" || mode === "163" || mode === "126") {
    return <AuthCodeWizard provider={mode} onBack={() => setMode("choose")} onClose={props.onClose} onDone={props.onDone} onError={props.onError} />;
  }

  const rows: { key: string; kind: ProviderKind; title: string; sub: string; next: Mode }[] = [
    { key: "gmail", kind: "google", title: t("loginWithGoogle"), sub: t("awGoogleSub"), next: "gmail" },
    { key: "qq", kind: "qq", title: t("qqMailChoice"), sub: t("qqMailChoiceSub"), next: "qq" },
    { key: "163", kind: "163", title: t("awNetease163"), sub: t("awNeteaseSub"), next: "163" },
    { key: "126", kind: "126", title: t("awNetease126"), sub: t("awNeteaseSub"), next: "126" },
    { key: "other", kind: "other", title: t("otherMail"), sub: t("otherMailSub"), next: "manual" },
  ];

  return (
    <div className="modal-backdrop aw-backdrop" onMouseDown={(e) => e.target === e.currentTarget && props.onClose()}>
      <div className="aw-dialog aw-chooser" role="dialog" aria-label={t("addAccountTitle")} onKeyDown={(e) => e.key === "Escape" && props.onClose()}>
        <header className="aw-head">
          <h2 className="aw-title">{t("addAccountTitle")}</h2>
          <span className="aw-grow" />
          <button className="aw-icon-btn" onClick={props.onClose} aria-label={t("closeOverlay")} type="button">
            ×
          </button>
        </header>
        <section className="aw-body">
          <p className="aw-muted aw-small aw-hint">{t("awChooserHint")}</p>
          <div className="aw-group" role="list">
            {rows.map((r) => (
              <button key={r.key} type="button" role="listitem" className="aw-row" onClick={() => setMode(r.next)}>
                <ProviderIcon kind={r.kind} size={28} />
                <span className="aw-row-txt">
                  <span className="aw-row-t">{r.title}</span>
                  <span className="aw-row-s">{r.sub}</span>
                </span>
                <svg className="aw-chev" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M9.5 6l6 6-6 6" />
                </svg>
              </button>
            ))}
          </div>
          <p className="aw-foot">
            <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <rect x="5" y="10.5" width="14" height="9.5" rx="2" />
              <path d="M8 10.5V7.8a4 4 0 0 1 8 0v2.7" />
            </svg>
            {t("awLockNote")}
          </p>
        </section>
      </div>
    </div>
  );
}

function GmailAddAccount({ onClose, onDone, onError, onBack }: Props & { onBack: () => void }) {
  const { t } = useT();
  const [configured, setConfigured] = useState<boolean | null>(null);
  const [stage, setStage] = useState<"idle" | "waiting" | "exchanging" | "done" | "failed">("idle");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    oauthConfigured("gmail").then(setConfigured).catch(() => setConfigured(false));
    return onOAuth((p) => {
      if (p.stage === "waiting" || p.stage === "exchanging") setStage(p.stage);
    });
  }, []);

  const start = async () => {
    setError(null);
    setStage("waiting");
    try {
      const acc = await oauthStart("gmail");
      setStage("done");
      onDone(acc);
      onClose();
    } catch (e) {
      setStage("failed");
      setError(String(e));
      onError(String(e));
    }
  };

  const cancel = async () => {
    await oauthCancel().catch(() => {});
    setStage("idle");
  };

  const busy = stage === "waiting" || stage === "exchanging";
  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="add-account" role="dialog" aria-label={t("loginWithGoogle")} onKeyDown={(e) => e.key === "Escape" && onClose()}>
        <header className="aa-head">
          <button className="icon-btn ghost" onClick={onBack} aria-label={t("back")}>
            <Icon name="chevronRight" size={14} style={{ transform: "rotate(180deg)" }} />
          </button>
          <h2>{t("loginWithGoogle")}</h2>
          <span className="grow" />
          <button className="icon-btn ghost" onClick={onClose} aria-label={t("closeOverlay")}>
            <Icon name="x" size={14} />
          </button>
        </header>
        <section className="aa-body">
          <p>{t("gmailOauthIntro")}</p>
          {configured === false && <div className="inline-error small">{t("gmailNotConfigured")}</div>}
          {busy && (
            <div className="testing">
              <span className="spin-dot" /> {stage === "waiting" ? t("oauthWaiting") : t("oauthExchanging")}
            </div>
          )}
          {error && (
            <div className="inline-error" role="alert">
              <Icon name="alert" size={14} /> {error}
            </div>
          )}
          <p className="faint small">{t("gmailTestingNote")}</p>
          <div className="aa-actions">
            {busy ? (
              <button className="btn" onClick={() => void cancel()}>
                {t("cancel")}
              </button>
            ) : (
              <>
                <span className="grow" />
                <button className="btn primary" onClick={() => void start()} disabled={configured !== true}>
                  {t("loginWithGoogle")}
                </button>
              </>
            )}
          </div>
        </section>
      </div>
    </div>
  );
}

function ManualAddAccount({ onClose, onDone, onError }: Props) {
  const { t } = useT();
  const [step, setStep] = useState<Step>(1);
  const [email, setEmail] = useState("");
  const [preset, setPreset] = useState<ProviderPreset | null>(null);
  const [detecting, setDetecting] = useState(false);
  const [presets, setPresets] = useState<ProviderPreset[]>([]);
  const [manual, setManual] = useState(false);
  const [imap, setImap] = useState<ServerConfig>(EMPTY_SERVER);
  const [smtp, setSmtp] = useState<ServerConfig>({ host: "", port: 465, security: "tls" });
  const [password, setPassword] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [created, setCreated] = useState<Account | null>(null);

  useEffect(() => {
    listProviders().then(setPresets).catch(() => setPresets([]));
  }, []);

  // 输入邮箱后自动识别服务商（防抖）
  useEffect(() => {
    if (!isEmail(email)) {
      setPreset(null);
      setDetecting(false);
      return;
    }
    setDetecting(true);
    const timer = window.setTimeout(async () => {
      try {
        const p = await detectProvider(email);
        setPreset(p);
        if (p) {
          setImap(p.imap);
          setSmtp(p.smtp);
          setManual(false);
        } else {
          setManual(true);
        }
      } catch {
        setPreset(null);
      } finally {
        setDetecting(false);
      }
    }, 250);
    return () => window.clearTimeout(timer);
  }, [email]);

  const serversReady = !!imap.host && !!smtp.host;
  const canNext1 = isEmail(email) && (preset !== null || serversReady);

  const pickPreset = (id: string) => {
    const p = presets.find((x) => x.id === id);
    if (!p) return;
    setPreset(p);
    setImap(p.imap);
    setSmtp(p.smtp);
  };

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const acc = await addAccount({
        email: email.trim(),
        displayName: displayName.trim(),
        username: email.trim(),
        password: password.trim(),
        imap,
        smtp,
      });
      setCreated(acc);
      setStep(3);
      onDone(acc);
    } catch (e) {
      setError(String(e));
      onError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const stepLabels = [t("stepEmail"), t("stepPassword"), t("stepTesting")];

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="add-account" role="dialog" aria-label={t("addAccountTitle")} onKeyDown={(e) => e.key === "Escape" && onClose()}>
        <header className="aa-head">
          <h2>{t("addAccountTitle")}</h2>
          <span className="grow" />
          <button className="icon-btn ghost" onClick={onClose} aria-label={t("closeOverlay")}>
            <Icon name="x" size={14} />
          </button>
        </header>

        <ol className="steps" aria-label="steps">
          {stepLabels.map((label, i) => (
            <li key={label} className={step === i + 1 ? "on" : step > i + 1 ? "done" : ""}>
              <span className="step-dot">{step > i + 1 ? <Icon name="check" size={10} strokeWidth={3} /> : i + 1}</span>
              {label}
            </li>
          ))}
        </ol>

        {step === 1 && (
          <section className="aa-body">
            <label className="field">
              <span>{t("stepEmail")}</span>
              <input
                autoFocus
                type="email"
                value={email}
                placeholder={t("emailPlaceholder")}
                onChange={(e) => setEmail(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && canNext1 && setStep(2)}
              />
            </label>

            <div className="detect-line">
              {detecting && <span className="faint small">…</span>}
              {!detecting && preset && (
                <span className="provider-badge">
                  <Icon name="check" size={12} strokeWidth={2.6} /> {t("providerDetected", { p: providerText(t, preset).name })}
                </span>
              )}
              {!detecting && isEmail(email) && !preset && <span className="faint small">{t("providerUnknown")}</span>}
            </div>

            {preset && (
              <div className="auth-hint">
                <div className="auth-title">
                  <Icon name="keyboard" size={14} /> {t("authCodeTitle")}
                </div>
                <p>{providerText(t, preset).hint}</p>
                <p className="faint small">{t("authCodeHelp")}</p>
                {preset.helpUrl && (
                  <button className="link-btn" onClick={() => openLink(preset.helpUrl!)}>
                    {t("openHelpPage")} ↗
                  </button>
                )}
              </div>
            )}

            <div className="manual-toggle">
              <button className="link-btn" onClick={() => setManual((v) => !v)}>
                {t("manualServer")}
              </button>
              <select value={preset?.id ?? ""} onChange={(e) => pickPreset(e.target.value)} aria-label={t("pickProvider")}>
                <option value="">{t("pickProvider")}</option>
                {presets.map((p) => (
                  <option key={p.id} value={p.id}>
                    {providerText(t, p).name}
                  </option>
                ))}
              </select>
            </div>

            {manual && (
              <div className="manual-grid">
                <ServerFields label={t("imapHost")} portLabel={t("imapPort")} value={imap} onChange={setImap} />
                <ServerFields label={t("smtpHost")} portLabel={t("smtpPort")} value={smtp} onChange={setSmtp} />
              </div>
            )}

            <div className="aa-actions">
              <span className="grow" />
              <button className="btn" onClick={onClose}>
                {t("cancel")}
              </button>
              <button className="btn primary" disabled={!canNext1} onClick={() => setStep(2)}>
                {t("next")}
              </button>
            </div>
          </section>
        )}

        {step === 2 && (
          <section className="aa-body">
            <div className="kv">
              <span className="faint">{t("stepEmail")}</span>
              <span>{email}</span>
            </div>
            <label className="field">
              <span>{t("stepPassword")}</span>
              <input
                autoFocus
                type="password"
                value={password}
                placeholder={t("passwordPlaceholder")}
                onChange={(e) => setPassword(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && password && !busy && submit()}
                autoComplete="new-password"
              />
            </label>
            <label className="field">
              <span>{t("accountDisplayName")}</span>
              <input value={displayName} placeholder={t("displayNamePlaceholder")} onChange={(e) => setDisplayName(e.target.value)} />
            </label>
            {preset?.helpUrl && (
              <p className="faint small">
                {providerText(t, preset).hint}{" "}
                <button className="link-btn" onClick={() => openLink(preset.helpUrl!)}>
                  {t("openHelpPage")}
                </button>
              </p>
            )}
            {busy && <div className="testing"><span className="spin-dot" /> {t("testing")}</div>}
            {error && (
              <div className="inline-error" role="alert">
                <Icon name="alert" size={14} /> {error}
              </div>
            )}
            <div className="aa-actions">
              <button className="btn" onClick={() => setStep(1)} disabled={busy}>
                {t("back")}
              </button>
              <span className="grow" />
              <button className="btn primary" disabled={!password.trim() || busy} onClick={submit}>
                {t("addAccount")}
              </button>
            </div>
          </section>
        )}

        {step === 3 && created && (
          <section className="aa-body done">
            <div className="done-badge" aria-hidden="true">
              <Icon name="check" size={26} strokeWidth={2.6} />
            </div>
            <div className="done-title">{t("accountAdded")}</div>
            <div className="faint">{t("testOk")}</div>
            <div className="aa-actions center">
              <button className="btn primary" onClick={onClose}>
                {t("finish")}
              </button>
            </div>
          </section>
        )}
      </div>
    </div>
  );
}

function ServerFields({
  label,
  portLabel,
  value,
  onChange,
}: {
  label: string;
  portLabel: string;
  value: ServerConfig;
  onChange: (v: ServerConfig) => void;
}) {
  const { t } = useT();
  return (
    <div className="server-fields">
      <label className="field">
        <span>{label}</span>
        <input value={value.host} onChange={(e) => onChange({ ...value, host: e.target.value })} />
      </label>
      <label className="field narrow">
        <span>{portLabel}</span>
        <input type="number" value={value.port} onChange={(e) => onChange({ ...value, port: Number(e.target.value) || 0 })} />
      </label>
      <label className="field">
        <span>{t("security")}</span>
        <select value={value.security} onChange={(e) => onChange({ ...value, security: e.target.value as ServerConfig["security"] })}>
          <option value="tls">{t("secTls")}</option>
          <option value="starttls">{t("secStarttls")}</option>
          <option value="none">{t("secNone")}</option>
        </select>
      </label>
      {value.security === "none" && <div className="inline-error small">{t("secNoneWarning")}</div>}
    </div>
  );
}
