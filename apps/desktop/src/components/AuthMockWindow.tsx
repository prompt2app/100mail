import { useState } from "react";
import { useT } from "../context";
import { AUTH_PROVIDERS } from "./authProviders";
import type { AuthProviderId } from "../types";

/** 浏览器（非 Tauri）下代替内嵌登录窗口的模拟面板：走完「扫码 → 设置 → 生成授权码」，然后回传授权码。 */
export const MOCK_AUTH_CODE = "xkqwmzpbtrhfylng";

interface Props {
  provider: AuthProviderId;
  onCode: (code: string) => void;
  onClose: () => void;
}

export function AuthMockWindow({ provider, onCode, onClose }: Props) {
  const { t } = useT();
  const meta = AUTH_PROVIDERS[provider];
  const [page, setPage] = useState<"login" | "settings" | "code">("login");
  const [shown, setShown] = useState(false);

  const generate = () => {
    setPage("code");
    setShown(true);
    window.setTimeout(() => onCode(MOCK_AUTH_CODE), 900);
  };

  const stepIndex = page === "login" ? 0 : page === "settings" ? 1 : 2;
  const stepLabels = [t("awStepLogin"), t("awStepService"), t("awStepCode")];

  return (
    <div className="aw-mock-backdrop" role="dialog" aria-label={t("awWindowTitle")}>
      <div className="aw-mock-badge">{t("awMockBadge")}</div>
      <div className="aw-mock-win">
        <div className="aw-mock-chrome">
          <span className="aw-mock-dots" aria-hidden="true">
            <i /> <i /> <i />
          </span>
          <span className="aw-mock-title">{t(meta.nameKey)} · {t("awStageCode")}</span>
          <button type="button" className="aw-mock-x" onClick={onClose} aria-label={t("awMockClose")}>
            ×
          </button>
        </div>
        <div className="aw-mock-guide" role="status">
          <span className="aw-mock-steps">
            {stepLabels.map((label, i) => (
              <span key={label} className={`aw-mock-step ${i === stepIndex ? "on" : i < stepIndex ? "done" : ""}`}>
                <i>{i < stepIndex ? "✓" : i + 1}</i>
                {label}
              </span>
            ))}
          </span>
          <span className="aw-mock-msg">
            {page === "login" && t("awMockScan")}
            {page === "settings" && t("awMockSettings")}
            {page === "code" && (shown ? t("awMockCodeShown") : "")}
          </span>
        </div>
        <div className="aw-mock-page">
          {page === "login" && (
            <div className="aw-mock-login">
              <div className="aw-mock-qr" aria-hidden="true" />
              <p>{t("awMockScan")}</p>
              <button type="button" className="aw-btn primary" onClick={() => setPage("settings")}>
                {t("awMockLogin")}
              </button>
            </div>
          )}
          {page === "settings" && (
            <div className="aw-mock-settings">
              <div className="aw-mock-row">{t("awMockRowSecurity")}</div>
              <div className="aw-mock-row">{t("awMockRowImap")}</div>
              <button type="button" className="aw-btn primary" onClick={generate}>
                {t("awMockGenerate")}
              </button>
            </div>
          )}
          {page === "code" && (
            <div className="aw-mock-settings">
              <div className="aw-mock-row">{t("awMockAuthCode")}</div>
              <code className="aw-mock-code">{shown ? MOCK_AUTH_CODE : "········"}</code>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
