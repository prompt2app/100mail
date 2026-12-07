// 快捷键列表（菜单 帮助 → 快捷键列表，集成阶段新增）。文案复用 i18n 已有的 shortcut* 键。
import { useEffect } from "react";
import { KEY_ACTIONS, keyLabel, keysFor } from "../keymap";
import { useT } from "../context";
import { useExclusivePopup } from "../popups";

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const { t } = useT();
  useExclusivePopup(true, onClose);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const rows: [string, string][] = [
    ...KEY_ACTIONS.map((x): [string, string] => [
      [...keysFor(x.id), ...(x.id === "next" ? ["ArrowDown"] : x.id === "prev" ? ["ArrowUp"] : [])].map(keyLabel).join(" / "),
      t(x.label),
    ]),
    ["g i", t("shortcutInbox")],
    ["Esc", t("shortcutClose")],
  ];

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="r2-dialog shortcuts-dialog" role="dialog" aria-modal="true" aria-label={t("shortcutsTitle")}>
        <h3>{t("shortcutsTitle")}</h3>
        <p className="note">{t("shortcutsHint")}</p>
        <dl className="shortcuts-list">
          {rows.map(([keys, label]) => (
            <div className="shortcuts-row" key={keys}>
              <dt>
                <kbd>{keys}</kbd>
              </dt>
              <dd>{label}</dd>
            </div>
          ))}
        </dl>
        <div className="r2-dialog-actions">
          <button className="btn primary" onClick={onClose} autoFocus>
            {t("close")}
          </button>
        </div>
      </div>
    </div>
  );
}
