import { useEffect, useRef, useState } from "react";
import type { Account, AccountStepPayload, AuthProviderId } from "../types";
import { useT } from "../context";
import { initials } from "../utils";
import {
  closeAuthWindow,
  isTauri,
  onAccountStep,
  onAuthCode,
  onAuthWindow,
  openAuthWindow,
  readClipboardAuthCode,
  testAccountSteps,
} from "../api";
import { AUTH_CODE_RE, AUTH_PROVIDERS, emailMatchesProvider, normalizeAuthEmail } from "./authProviders";
import { AuthCodeInput } from "./AuthCodeInput";
import { AuthMockWindow } from "./AuthMockWindow";
import { ProviderIcon } from "./ProviderIcon";

interface Props {
  provider: AuthProviderId;
  onBack?: () => void;
  onClose: () => void;
  onDone: (acc: Account) => void;
  onError: (msg: string) => void;
}

type Stage = "email" | "window" | "code" | "checking" | "done";
type StepKey = AccountStepPayload["step"];
type StepState = { status: "idle" | "running" | "ok" | "failed"; hint?: AccountStepPayload["hint"]; message?: string };
const STEP_KEYS: StepKey[] = ["imap", "smtp", "folders"];
const IDLE: Record<StepKey, StepState> = { imap: { status: "idle" }, smtp: { status: "idle" }, folders: { status: "idle" } };

/**
 * 授权码向导（通用组件，QQ / 163 / 126 共用）：
 * 填邮箱 → 内嵌登录窗口（浏览器里是模拟面板）→ 授权码输入（窗口回传 / 剪贴板提示 / 手动）→ 连接检查清单 → 成功页。
 */
export function AuthCodeWizard({ provider, onBack, onClose, onDone, onError }: Props) {
  const { t, lang } = useT();
  const meta = AUTH_PROVIDERS[provider];
  const inTauri = isTauri();

  const [email, setEmail] = useState("");
  // 邮箱合法后保留一行只读显示（不删除行，避免授权码区域整体跳动）；点「修改」再展开输入框
  const [emailEdit, setEmailEdit] = useState(false);
  const [stage, setStageState] = useState<Stage>("email");
  const stageRef = useRef<Stage>("email");
  const setStage = (s: Stage) => {
    stageRef.current = s;
    setStageState(s);
  };
  const [code, setCode] = useState("");
  const [codeFromWindow, setCodeFromWindow] = useState(false);
  const [clip, setClip] = useState<string | null>(null);
  const [steps, setSteps] = useState<Record<StepKey, StepState>>(IDLE);
  const [busy, setBusy] = useState(false);
  const [failMsg, setFailMsg] = useState("");
  const [account, setAccount] = useState<Account | null>(null);
  const [mockOpen, setMockOpen] = useState(false);

  const normalized = normalizeAuthEmail(email, meta);
  const validEmail = emailMatchesProvider(normalized, meta);
  const codeReady = AUTH_CODE_RE.test(code);

  // 最新的检测函数，供事件回调使用（避免闭包里拿到旧的 email）
  const checkRef = useRef<(c: string) => void>(() => {});
  checkRef.current = (c: string) => void startCheck(c);

  const checkClipboard = () => {
    readClipboardAuthCode()
      .then((c) => {
        if (c) setClip(c);
      })
      .catch(() => {});
  };

  // 进入授权码步骤时自动识别剪贴板里的授权码（以提示条出现，不静默使用）
  useEffect(() => {
    if (stage === "code") checkClipboard();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stage]);

  // 后端事件：授权码回传 / 窗口关闭 / 连接检查进度
  useEffect(() => {
    const offCode = onAuthCode((p) => {
      if (p.provider !== provider) return;
      setMockOpen(false);
      setCodeFromWindow(true);
      setClip(null);
      setCode(p.code);
      checkRef.current(p.code);
    });
    const offWin = onAuthWindow((p) => {
      if (p.state === "closed" && stageRef.current === "window") {
        setStage("code");
        checkClipboard();
      }
    });
    const offStep = onAccountStep((p) => {
      setSteps((prev) => ({ ...prev, [p.step]: { status: p.status, hint: p.hint, message: p.message } }));
    });
    // 切回百邮时只提示剪贴板里的授权码，从不静默使用
    const onFocus = () => {
      if (stageRef.current === "window" || stageRef.current === "code") checkClipboard();
    };
    window.addEventListener("focus", onFocus);
    return () => {
      offCode();
      offWin();
      offStep();
      window.removeEventListener("focus", onFocus);
      if (inTauri) void closeAuthWindow().catch(() => {});
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [provider]);

  const openWindow = async () => {
    setCodeFromWindow(false);
    setClip(null);
    if (!inTauri) {
      setMockOpen(true);
      setStage("window");
      return;
    }
    try {
      await openAuthWindow(provider, lang);
      setStage("window");
    } catch (e) {
      onError(String(e));
      setStage("code");
    }
  };

  async function startCheck(c: string) {
    if (!validEmail) return;
    setStage("checking");
    setCode(c);
    setBusy(true);
    setSteps(IDLE);
    setFailMsg("");
    try {
      const acc = await testAccountSteps({
        email: normalized,
        displayName: normalized.split("@")[0],
        username: normalized,
        password: c,
        imap: meta.imap,
        smtp: meta.smtp,
      });
      setAccount(acc);
      setStage("done");
      onDone(acc);
    } catch (e) {
      const raw = String(e);
      // 失败原因只在向导内的错误面板里展示一次（不再同时弹 toast、不在步骤行重复）
      setFailMsg(raw);
    } finally {
      setBusy(false);
    }
  }

  // 浏览器里模拟窗口回传授权码
  const onMockCode = (c: string) => {
    setMockOpen(false);
    setCodeFromWindow(true);
    setClip(null);
    setCode(c);
    checkRef.current(c);
  };

  const progress = stage === "email" ? 0 : stage === "window" || stage === "code" ? 1 : 2;
  const failedStep = STEP_KEYS.map((k) => steps[k]).find((s) => s.status === "failed");
  const hintText = (hint?: AccountStepPayload["hint"], msg?: string) => {
    switch (hint) {
      case "auth":
        return t("awErrAuth");
      case "imapOff":
        return t("awErrImapOff");
      case "network":
        return t("awErrNetwork");
      default:
        // 未归类的错误不直接展示后端英文原文，统一用中文人话（原文只留给排查，不进界面）
        void msg;
        return t("awErrGeneric");
    }
  };
  const stepLabel = (k: StepKey) =>
    k === "folders" ? t("awStepFolders") : k === "imap" ? t("awStepImap", { host: meta.imap.host }) : t("awStepSmtp", { host: meta.smtp.host });

  const title =
    stage === "done"
      ? t("accountAdded")
      : t(meta.nameKey);

  return (
    <div className="modal-backdrop aw-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="aw-dialog aw-wizard" role="dialog" aria-label={title} onKeyDown={(e) => e.key === "Escape" && onClose()}>
        <header className="aw-head">
          {onBack && stage !== "done" ? (
            <button className="aw-icon-btn" onClick={onBack} aria-label={t("back")} type="button">
              <BackIcon />
            </button>
          ) : null}
          <h2 className="aw-title">{title}</h2>
          <span className="aw-grow" />
          <button className="aw-icon-btn" onClick={onClose} aria-label={t("closeOverlay")} type="button">
            ×
          </button>
        </header>

        {stage !== "done" && (
          <ol className="aw-progress" aria-label={t("awStageCheck")}>
            {[t("awStageEmail"), t("awStageCode"), t("awStageCheck")].map((label, i) => (
              <li key={label} className={i < progress ? "done" : i === progress ? "on" : ""}>
                <span className="aw-dot">{i < progress ? "✓" : i + 1}</span>
                <span className="aw-dot-label">{label}</span>
              </li>
            ))}
          </ol>
        )}

        {stage === "email" && (
          <section className="aw-body">
            <div className="aw-hero">
              <ProviderIcon kind={provider} size={36} />
              <p className="aw-intro">{t("awIntro", { name: t(meta.nameKey) })}</p>
            </div>
            <label className="aw-field">
              <span>{t("awEmailLabel")}</span>
              <input
                autoFocus
                type="text"
                inputMode="email"
                autoComplete="off"
                spellCheck={false}
                value={email}
                placeholder={provider === "qq" ? t("awEmailPlaceholderQq") : t("awEmailPlaceholderNetease")}
                onChange={(e) => setEmail(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && validEmail && void openWindow()}
              />
            </label>
            {provider === "qq" && <p className="aw-muted aw-small">{t("awQqEmailHint")}</p>}
            <div className="aw-actions">
              <button type="button" className="aw-link" onClick={() => setStage("code")}>
                {t("awHaveCode")}
              </button>
              <span className="aw-grow" />
              <button type="button" className="aw-btn primary" disabled={!validEmail} onClick={() => void openWindow()}>
                {t("awGetCode", { name: t(meta.nameKey) })}
              </button>
            </div>
          </section>
        )}

        {stage === "window" && (
          <section className="aw-body">
            <div className="aw-note">
              <span className="aw-spin" aria-hidden="true" />
              <div>
                <div className="aw-note-title">{t("awWindowTitle")}</div>
                <div className="aw-muted aw-small">{t("awWindowBody")}</div>
              </div>
            </div>
            <div className="aw-actions">
              <button type="button" className="aw-btn" onClick={() => void openWindow()}>
                {t("awReopen")}
              </button>
              <span className="aw-grow" />
              <button type="button" className="aw-btn" onClick={() => { checkClipboard(); setStage("code"); }}>
                {t("awCheckClipboard")}
              </button>
            </div>
          </section>
        )}

        {stage === "code" && (
          <section className="aw-body">
            {clip && clip !== code && (
              <div className="aw-clip" role="status">
                <span>{t("awClipboardFound")}</span>
                <span className="aw-grow" />
                <button type="button" className="aw-btn small primary" onClick={() => { setCode(clip); setClip(null); }}>
                  {t("awUse")}
                </button>
              </div>
            )}
            {validEmail && !emailEdit ? (
              <div className="aw-field aw-field-ro">
                <span>{t("awEmailLabel")}</span>
                <div className="aw-ro-row">
                  <span className="aw-email-val">{email.trim()}</span>
                  <button type="button" className="aw-link" onClick={() => setEmailEdit(true)}>
                    {t("awEmailEdit")}
                  </button>
                </div>
              </div>
            ) : (
              <label className="aw-field">
                <span>{t("awEmailLabel")}</span>
                <input
                  type="text"
                  inputMode="email"
                  autoComplete="off"
                  spellCheck={false}
                  value={email}
                  placeholder={provider === "qq" ? t("awEmailPlaceholderQq") : t("awEmailPlaceholderNetease")}
                  onChange={(e) => setEmail(e.target.value)}
                />
              </label>
            )}
            <div className="aw-field-label">{t("awCodeLabel")}</div>
            <AuthCodeInput value={code} onChange={(v) => { setCode(v); setCodeFromWindow(false); }} lowercase={provider === "qq"} autoFocus />
            {codeFromWindow && (
              <p className="aw-ok aw-small">✓ {t("awFromWindow")}</p>
            )}
            <p className="aw-muted aw-small">{t("awCodeHelp")}</p>
            <p className="aw-muted aw-small">{t("awNoWindowCode")}</p>
            <div className="aw-actions">
              <button type="button" className="aw-link" onClick={() => void openWindow()}>
                {t("awReopen")}
              </button>
              <span className="aw-grow" />
              <button type="button" className="aw-btn" onClick={checkClipboard}>
                {t("awCheckClipboard")}
              </button>
              <button type="button" className="aw-btn primary" disabled={!codeReady || !validEmail} onClick={() => void startCheck(code)}>
                {t("awStartCheck")}
              </button>
            </div>
          </section>
        )}

        {stage === "checking" && (
          <section className="aw-body">
            <div className="aw-checklist-title">{t("awChecklist")}</div>
            <ul className="aw-checklist">
              {STEP_KEYS.map((k) => {
                const s = steps[k];
                return (
                  <li key={k} className={`aw-check ${s.status}`}>
                    <span className="aw-check-ico" aria-hidden="true">
                      {s.status === "running" && <span className="aw-spin" />}
                      {s.status === "ok" && <CheckIcon />}
                      {s.status === "failed" && <CrossIcon />}
                      {s.status === "idle" && <span className="aw-idle" />}
                    </span>
                    <span className="aw-check-text">
                      <span>{stepLabel(k)}</span>
                    </span>
                  </li>
                );
              })}
            </ul>
            {!busy && (failedStep || failMsg) && (
              <div className="aw-error" role="alert">
                <div>{failedStep ? hintText(failedStep.hint, failedStep.message) : hintText("other")}</div>
                <div className="aw-actions">
                  {failedStep?.hint === "imapOff" || failedStep?.hint === "auth" ? (
                    <button type="button" className="aw-btn" onClick={() => void openWindow()}>
                      {failedStep?.hint === "auth" ? t("awRegenerate") : t("awReopenSettings")}
                    </button>
                  ) : null}
                  <button type="button" className="aw-link" onClick={() => setStage("code")}>
                    {t("awEditCode")}
                  </button>
                  <span className="aw-grow" />
                  <button type="button" className="aw-btn primary" onClick={() => void startCheck(code)}>
                    {t("awRetry")}
                  </button>
                </div>
              </div>
            )}
          </section>
        )}

        {stage === "done" && account && (
          <section className="aw-body aw-done">
            {/* 账号头像：与侧栏、列表一致（账号色 + 首字母）；名字全是数字（如 QQ 号）时用信封图标，不显示裸数字 */}
            <div className="aw-avatar" style={{ background: account.color || meta.color }} aria-hidden="true">
              {/[A-Za-z一-鿿]/.test(account.displayName || "") ? (
                initials(account.displayName)
              ) : (
                <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="#fff" strokeWidth="1.7" strokeLinejoin="round">
                  <rect x="3.5" y="5.5" width="17" height="13" rx="2" />
                  <path d="M4 7l8 6 8-6" />
                </svg>
              )}
            </div>
            <div className="aw-done-title">{t("awAddedTo", { email: account.email })}</div>
            <p className="aw-muted">{t("awDoneHint")}</p>
            <div className="aw-actions center">
              <button type="button" className="aw-btn primary wide" onClick={onClose}>
                {t("awStartUsing")}
              </button>
            </div>
          </section>
        )}
      </div>

      {mockOpen && (
        <AuthMockWindow provider={provider} onCode={onMockCode} onClose={() => { setMockOpen(false); setStage("code"); }} />
      )}
    </div>
  );
}

function BackIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M15 6l-6 6 6 6" />
    </svg>
  );
}
function CheckIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M5 12.5l4.5 4.5L19 7" />
    </svg>
  );
}
function CrossIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" aria-hidden="true">
      <path d="M6 6l12 12M18 6L6 18" />
    </svg>
  );
}
