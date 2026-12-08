import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { Account, Folder } from "../types";
import { useT } from "../context";
import * as api from "../api";

/** 新建文件夹：输入名称（多个账号时选账号），在服务器上创建，成功后回调新文件夹。 */
export function NewFolderDialog(props: { accounts: Account[]; accountId?: string; onDone: (f: Folder) => void; onClose: () => void }) {
  const { t } = useT();
  const { accounts, onClose } = props;
  const [accountId, setAccountId] = useState(props.accountId ?? accounts[0]?.id ?? "");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    input.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const submit = async () => {
    if (!name.trim() || !accountId || busy) return;
    setBusy(true);
    setError("");
    try {
      const f = await api.createFolder(accountId, name.trim());
      props.onDone(f);
      onClose();
    } catch (e) {
      setError(String(e).replace(/^Error:\s*/, ""));
      setBusy(false);
    }
  };

  return createPortal(
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="nf-dialog" role="dialog" aria-label={t("newFolder")}>
        <div className="nf-title">{t("newFolder")}</div>
        {accounts.length > 1 && (
          <label className="nf-field">
            <span>{t("newFolderAccount")}</span>
            <select value={accountId} onChange={(e) => setAccountId(e.target.value)} disabled={busy}>
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.email}
                </option>
              ))}
            </select>
          </label>
        )}
        <label className="nf-field">
          <span>{t("newFolderName")}</span>
          <input
            ref={input}
            value={name}
            maxLength={60}
            placeholder={t("newFolderPlaceholder")}
            disabled={busy}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => {
              // 输入法组字时的回车不提交
              if (e.key === "Enter" && !e.nativeEvent.isComposing) void submit();
            }}
          />
        </label>
        {error && <p className="nf-error">{error}</p>}
        <div className="nf-actions">
          <button className="btn" onClick={onClose} disabled={busy}>
            {t("cancel")}
          </button>
          <button className="btn primary" onClick={() => void submit()} disabled={busy || !name.trim()}>
            {busy ? t("newFolderCreating") : t("newFolderCreate")}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
