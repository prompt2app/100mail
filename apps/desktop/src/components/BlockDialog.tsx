import { useEffect, useState } from "react";
import * as api from "../api";
import type { Account, BlockAction, BlockPreview, BlockScope, Id } from "../types";
import { useT } from "../context";
import { useExclusivePopup } from "../popups";
import { Icon } from "./Icon";

export interface BlockRequest {
  ids: Id[];
  accountId: Id;
  from: string;
  /** 第 15 节「屏蔽」子菜单预选：拉黑地址或整个域名 */
  initialScope?: BlockScope;
}

interface Props {
  req: BlockRequest;
  accounts: Account[];
  blockAction: BlockAction;
  onClose: () => void;
  onDone: (ids: Id[]) => void;
  onError: (msg: string) => void;
  onSuccess: (msg: string) => void;
}

/** 拉黑发件人确认框：地址 / 整个域名；可同时处理已收到的邮件；delete 需二次确认 */
export function BlockDialog({ req, accounts, blockAction, onClose, onDone, onError, onSuccess }: Props) {
  const { t } = useT();
  const [scope, setScope] = useState<BlockScope>(req.initialScope ?? "address");
  const [previews, setPreviews] = useState<Partial<Record<BlockScope, BlockPreview>>>({});
  const [applyExisting, setApplyExisting] = useState(true);
  const [onlyThis, setOnlyThis] = useState(false);
  const [armed, setArmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const account = accounts.find((a) => a.id === req.accountId);

  useEffect(() => {
    let cancelled = false;
    Promise.all([api.previewBlock(req.ids, "address"), api.previewBlock(req.ids, "domain")])
      .then(([a, d]) => {
        if (!cancelled) setPreviews({ address: a, domain: d });
      })
      .catch((e) => {
        onError(String(e));
        onClose();
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useExclusivePopup(true, onClose);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const preview = previews[scope];
  const isDelete = blockAction === "delete";
  const existing = preview?.existingCount ?? 0;

  const confirm = async () => {
    if (!preview || busy) return;
    if (isDelete && !armed) {
      setArmed(true);
      return;
    }
    setBusy(true);
    try {
      const res = await api.blockSenders(req.ids, scope, applyExisting, onlyThis ? req.accountId : undefined);
      onSuccess(t("blockDone", { p: res.rule.pattern, n: res.affected }));
      onDone(req.ids);
    } catch (e) {
      onError(String(e));
      setBusy(false);
    }
  };

  const who = account?.displayName ?? "";

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="block-dialog" role="dialog" aria-label={t("blockTitle")}>
        <div className="block-head">
          <div className="block-icon">
            <Icon name="userBlock" size={20} />
          </div>
          <div>
            <h3>{t("blockTitle")}</h3>
            <p className="block-from">{req.from}</p>
          </div>
        </div>

        <div className="block-options" role="radiogroup">
          <label className={`block-option${scope === "address" ? " on" : ""}`}>
            <input type="radio" name="scope" checked={scope === "address"} onChange={() => setScope("address")} />
            <span className="opt-main">{t("blockThisAddress")}</span>
            <code>{previews.address?.pattern ?? "…"}</code>
          </label>
          <label className={`block-option${scope === "domain" ? " on" : ""}`}>
            <input type="radio" name="scope" checked={scope === "domain"} onChange={() => setScope("domain")} />
            <span className="opt-main">{t("blockWholeDomain")}</span>
            <code>{previews.domain?.pattern ?? "…"}</code>
          </label>
          {scope === "domain" && <p className="block-note">{t("blockDomainNote")}</p>}
        </div>

        <label className="check-row">
          <input type="checkbox" checked={applyExisting} onChange={(e) => setApplyExisting(e.target.checked)} />
          <span>{t("blockAlsoExisting", { n: existing })}</span>
        </label>
        <label className="check-row">
          <input type="checkbox" checked={onlyThis} onChange={(e) => setOnlyThis(e.target.checked)} />
          <span>{t("blockOnlyThisAccount", { a: who })}</span>
        </label>

        {isDelete && <p className={`block-warn${armed ? " armed" : ""}`}>{t("blockDeleteWarn")}</p>}

        <div className="block-actions">
          <button className="btn" onClick={onClose}>
            {t("cancel")}
          </button>
          <button className="btn danger" onClick={() => void confirm()} disabled={!preview || busy}>
            {isDelete && armed ? t("blockConfirmDelete") : t("blockConfirm")}
          </button>
        </div>
      </div>
    </div>
  );
}
