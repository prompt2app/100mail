// 会话里的草稿卡片（round2 第 42 节）：头像 + 「草稿」标签 + 至 收件人 + 正文预览，右侧 删除 / 编辑 / 发送。
import type { MessageDetail } from "../types";
import { useT } from "../context";
import { addressLabel, avatarColor, initials, stripTags } from "../utils";

interface Props {
  m: MessageDetail;
  onEdit: () => void;
  onSend: () => void;
  onDelete: () => void;
}

export function DraftCard({ m, onEdit, onSend, onDelete }: Props) {
  const { t } = useT();
  const from = addressLabel(m.from);
  const recipients = m.to.length ? m.to.map(addressLabel).join(", ") : "—";
  const preview = (m.text ?? stripTags(m.html ?? "")).trim();

  return (
    <article className="msg-card draft-card" aria-label={t("draftLabel")}>
      <div className="draft-head">
        <div className="avatar" style={{ background: avatarColor(m.from.email) }}>
          {initials(from)}
        </div>
        <span className="draft-badge">{t("draftLabel")}</span>
        <span className="draft-to">
          <span className="recip-prefix">{t("toPrefix")}</span> <span className="draft-to-name">{recipients}</span>
        </span>
        <span className="grow" />
        <div className="draft-actions">
          <button className="qr-pill" onClick={onDelete}>
            {t("delete")}
          </button>
          <button className="qr-pill" onClick={onEdit}>
            {t("draftEdit")}
          </button>
          <button className="qr-pill primary" onClick={onSend}>
            {t("send")}
          </button>
        </div>
      </div>
      <div className={`draft-preview${preview ? "" : " empty"}`}>{preview || t("draftNoContent")}</div>
    </article>
  );
}
