import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import type { Folder } from "../types";
import { useT } from "../context";
import * as api from "../api";

/** 删除自建文件夹：确认后在服务器上删除（里面的邮件一起删），成功后回调。 */
export function DeleteFolderDialog(props: { folder: Folder; onDone: () => void; onClose: () => void }) {
  const { t } = useT();
  const { folder, onClose } = props;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !busy && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, busy]);

  const submit = async () => {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await api.deleteFolder(folder.id);
      props.onDone();
      onClose();
    } catch (e) {
      setError(String(e).replace(/^Error:\s*/, ""));
      setBusy(false);
    }
  };

  return createPortal(
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && !busy && onClose()}>
      <div className="nf-dialog" role="dialog" aria-label={t("deleteFolder")}>
        <div className="nf-title">{t("deleteFolderTitle", { name: folder.name })}</div>
        <p className="nf-desc">{folder.total > 0 ? t("deleteFolderBodyN", { n: folder.total }) : t("deleteFolderBody")}</p>
        {error && <p className="nf-error">{error}</p>}
        <div className="nf-actions">
          <button className="btn" onClick={onClose} disabled={busy}>
            {t("cancel")}
          </button>
          <button className="btn danger" onClick={() => void submit()} disabled={busy}>
            {busy ? t("deleteFolderDeleting") : t("deleteFolderConfirm")}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
