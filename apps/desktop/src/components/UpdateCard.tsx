import type { UpdateInfo } from "../types";
import { useT } from "../context";
import { Icon } from "./Icon";
import * as api from "../api";

/** 侧栏底部的新版本提示：版本号、要点、下载 / 跳过。 */
export function UpdateCard(props: { info: UpdateInfo; onSkip: () => void; onClose: () => void }) {
  const { t } = useT();
  const { info } = props;
  const notes = info.notes.slice(0, 3);
  return (
    <div className="update-card" role="status">
      <button className="update-close" onClick={props.onClose} aria-label={t("updateLater")}>
        <Icon name="x" size={12} />
      </button>
      <div className="update-title">
        <span className="update-dot" aria-hidden="true" />
        {t("updateAvailable", { v: info.latest })}
      </div>
      {notes.length > 0 && (
        <ul className="update-notes">
          {notes.map((n, i) => (
            <li key={i}>{n}</li>
          ))}
        </ul>
      )}
      <div className="update-actions">
        <button className="btn primary small" onClick={() => void api.openLink(info.downloadUrl)}>
          {t("updateDownload")}
        </button>
        <button className="update-link" onClick={() => void api.openLink(info.pageUrl)}>
          {t("updateNotes")}
        </button>
        <button className="update-link muted" onClick={props.onSkip}>
          {t("updateSkip")}
        </button>
      </div>
    </div>
  );
}
