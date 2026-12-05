// 快速回复小窗（round2 第 42 节）：阅读区右下角的小窗，可放大为占满阅读区，也可弹出到独立写信窗口。
// 小窗的打开/关闭/发送由 App 统一处理（复用 sendDraft、saveDraft、setCompose）；这里只管输入与显示。
// 小窗的最新内容通过 handle 句柄交给 App，App 在关闭、发送、弹出、切换会话时读取快照。
import { useEffect, useRef, useState, type KeyboardEvent, type MutableRefObject } from "react";
import type { Account, Address, Attachment, Draft, Id } from "../types";
import { useT, useToast } from "../context";
import { pickFiles } from "../api";
import { escapeHtml, parseAddressInput } from "../utils";
import { Icon } from "./Icon";
import { tipAttrs } from "./Tooltip";

export type QuickKind = "reply" | "reply-all" | "forward" | "draft";

/** 小窗的全部内容。正文 = text（用户输入的纯文本）+ tail（签名与引用，原样保留，发送时拼在后面）。 */
export interface QuickState {
  kind: QuickKind;
  /** 所在会话：切换到别的会话时自动存草稿并关闭 */
  threadId: Id;
  /** 正在编辑的已存草稿 id；新回复为空 */
  draftId?: Id;
  /** 新回复使用的签名 HTML；切换发件账号时据此替换。编辑草稿时为 undefined（签名已在 tail 里） */
  sig?: string;
  text: string;
  tail: string;
  /** 草稿字段：发件账号、收件人、主题、引用头等；html 由 quickHtml 拼出 */
  base: Draft;
  /** 转发时原邮件的附件（只展示，由后端附上） */
  forwardedAttachments?: Attachment[];
}

export interface OpenQuick {
  /** 每次打开递增，让组件重新挂载 */
  key: number;
  seed: QuickState;
}

/** App 提供给阅读区的小窗控制器 */
export interface QuickCtl {
  open: OpenQuick | null;
  /** 小窗每次渲染时把最新内容写到这里，App 通过它取快照 */
  handle: MutableRefObject<(() => QuickState) | null>;
  /** 关闭并存草稿（有内容时） */
  close: () => void;
  send: () => void;
  /** 弹出到独立写信窗口（现有 Compose），带上已写内容 */
  popOut: () => void;
  /** 打开时直接放大（设置 → 回复邮件默认打开方式 = 放大） */
  expanded: boolean;
}

/** 再次回复 / 快捷键 r a f 时，小窗已经打开：只把焦点放回正文 */
export const QUICK_FOCUS_EVENT = "mail:quick-focus";

/** 正文 HTML：用户文字（段落）+ 签名与引用。 */
export function quickHtml(q: QuickState): string {
  const para = q.text ? `<p>${escapeHtml(q.text).replace(/\n/g, "<br>")}</p>` : "<p><br></p>";
  return para + q.tail;
}

/** 小窗内容转成草稿（保存 / 发送 / 弹出共用） */
export function quickDraft(q: QuickState): Draft {
  return { ...q.base, id: q.draftId, html: quickHtml(q), text: q.text };
}

/** 有可保存的内容：正文、收件人、抄送或附件任一不为空 */
export function hasQuickContent(q: QuickState): boolean {
  return q.text.trim() !== "" || q.base.to.length > 0 || q.base.cc.length > 0 || q.base.attachments.length > 0;
}

/** 把已存草稿的 HTML 拆成「用户文字」和「签名与引用」：编辑时只改文字部分，引用与签名原样保留。 */
export function quickFromDraftHtml(html: string, fallbackText: string): { text: string; tail: string } {
  if (!html.trim()) return { text: fallbackText, tail: "" };
  const marks = ['<div class="signature"', '<div class="quote-meta"'];
  let cut = -1;
  for (const mk of marks) {
    const i = html.indexOf(mk);
    if (i >= 0 && (cut < 0 || i < cut)) cut = i;
  }
  const head = cut >= 0 ? html.slice(0, cut) : html;
  const tail = cut >= 0 ? html.slice(cut) : "";
  return { text: htmlToPlain(head), tail };
}

/** 简单的 HTML → 纯文本：换行保留，标签去掉 */
function htmlToPlain(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("br").forEach((b) => b.replaceWith("\n"));
  doc.querySelectorAll("p, div, li, blockquote").forEach((el) => el.append("\n"));
  return (doc.body.textContent ?? "").replace(/\n{3,}/g, "\n\n").trim();
}

const fmtRecipients = (list: Address[]) => list.map((a) => (a.name ? `${a.name} <${a.email}>` : a.email)).join(", ");
const parseRecipients = (raw: string): Address[] =>
  raw
    .split(/[,，;；]/)
    .map((s) => parseAddressInput(s))
    .filter((a): a is Address => a !== null);

interface Props {
  seed: QuickState;
  accounts: Account[];
  handle: MutableRefObject<(() => QuickState) | null>;
  onClose: () => void;
  onSend: () => void;
  onPopOut: () => void;
  initialFull?: boolean;
}

export function QuickReply({ seed, accounts, handle, onClose, onSend, onPopOut, initialFull }: Props) {
  const { t } = useT();
  const toast = useToast();
  const [q, setQ] = useState<QuickState>(seed);
  const [full, setFull] = useState(!!initialFull);
  const bodyRef = useRef<HTMLTextAreaElement | null>(null);

  // 每次渲染都把最新内容交给 App（关闭、发送、弹出、切换会话时读取）
  handle.current = () => q;

  // 切换视图后正文重新挂载：焦点放回正文，光标放到末尾
  useEffect(() => {
    const el = bodyRef.current;
    if (!el) return;
    el.focus();
    const n = el.value.length;
    el.setSelectionRange(n, n);
  }, [full]);

  // 小窗已打开时再次触发回复，只把焦点放回正文
  useEffect(() => {
    const focus = () => bodyRef.current?.focus();
    window.addEventListener(QUICK_FOCUS_EVENT, focus);
    return () => window.removeEventListener(QUICK_FOCUS_EVENT, focus);
  }, []);

  const patch = (p: Partial<QuickState>) => setQ((s) => ({ ...s, ...p }));
  const patchBase = (p: Partial<Draft>) => setQ((s) => ({ ...s, base: { ...s.base, ...p } }));

  /** ⌘↵ 发送，Esc 关闭（两种视图都生效） */
  const onKey = (e: KeyboardEvent<HTMLElement>) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      onSend();
    } else if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  };

  /** 切换发件账号：新回复的签名跟着换；编辑草稿时签名已在正文里，不动 */
  const changeAccount = (id: Id) => {
    const acc = accounts.find((a) => a.id === id);
    setQ((s) => {
      if (!acc) return { ...s, base: { ...s.base, accountId: id } };
      let tail = s.tail;
      if (s.sig !== undefined && s.sig !== acc.signature) {
        const oldBlock = `<div class="signature">${s.sig}</div>`;
        tail = tail.replace(oldBlock, () => `<div class="signature">${acc.signature}</div>`);
      }
      return { ...s, base: { ...s.base, accountId: id }, sig: s.sig === undefined ? undefined : acc.signature, tail };
    });
  };

  const addFiles = async () => {
    try {
      const picked = await pickFiles();
      if (picked.length) setQ((s) => ({ ...s, base: { ...s.base, attachments: [...s.base.attachments, ...picked] } }));
    } catch (e) {
      toast.push(String(e), "error");
    }
  };

  const removeAtt = (i: number) =>
    setQ((s) => ({ ...s, base: { ...s.base, attachments: s.base.attachments.filter((_, j) => j !== i) } }));

  const subject = q.base.subject || t("noSubject");
  const canSend = q.text.trim() !== "" || q.base.attachments.length > 0;

  const recipRows = (
    <>
      <RecipRow label={t("qrToLabel")} list={q.base.to} onChange={(v) => patchBase({ to: v })} />
      {q.base.cc.length > 0 && <RecipRow label={t("qrCcLabel")} list={q.base.cc} onChange={(v) => patchBase({ cc: v })} />}
    </>
  );

  const body = (cls: string) => (
    <textarea
      ref={bodyRef}
      className={cls}
      value={q.text}
      placeholder={t("qrBodyPlaceholder")}
      aria-label={t("qrBodyPlaceholder")}
      onChange={(e) => patch({ text: e.target.value })}
    />
  );

  const footer = (
    <>
      {(q.base.attachments.length > 0 || (q.forwardedAttachments?.length ?? 0) > 0) && (
        <div className="qr-atts">
          {q.forwardedAttachments?.map((a) => (
            <span className="att-chip qr-chip" key={`f-${a.id}`}>
              <Icon name="paperclip" size={12} />
              <span className="att-chip-name">{a.filename}</span>
            </span>
          ))}
          {q.base.attachments.map((a, i) => (
            <span className="att-chip qr-chip" key={`${a.path}-${i}`}>
              <Icon name="paperclip" size={12} />
              <span className="att-chip-name">{a.filename}</span>
              <button className="qr-chip-x" onClick={() => removeAtt(i)} {...tipAttrs(t("qrRemoveAttachment"))}>
                <Icon name="x" size={10} />
              </button>
            </span>
          ))}
        </div>
      )}
      <div className="qr-foot">
        <button className="qr-icon-btn" onClick={() => void addFiles()} {...tipAttrs(t("addAttachment"))}>
          <Icon name="paperclip" size={16} />
        </button>
        <span className="grow" />
        <label className="qr-account">
          <select value={q.base.accountId} onChange={(e) => changeAccount(e.target.value)} aria-label={t("fromAccount")}>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.email}
              </option>
            ))}
          </select>
          <Icon name="chevronDown" size={11} />
        </label>
        <button className="qr-send" onClick={onSend} disabled={!canSend} {...tipAttrs(t("send"), "⌘↵")}>
          <Icon name="send" size={15} />
        </button>
      </div>
    </>
  );

  if (!full) {
    return (
      <section className="qr-dock" role="dialog" aria-label={subject} onKeyDown={onKey}>
        <header className="qr-head">
          <span className="qr-title" title={subject}>
            {subject}
          </span>
          <div className="qr-head-btns">
            <button className="qr-icon-btn" onClick={() => setFull(true)} {...tipAttrs(t("qrExpand"))}>
              <Icon name="maximize" size={14} />
            </button>
            <button className="qr-icon-btn" onClick={onPopOut} {...tipAttrs(t("qrPopOut"))}>
              <Icon name="popout" size={14} />
            </button>
            <button className="qr-icon-btn" onClick={onClose} {...tipAttrs(t("qrCloseSave"), "Esc")}>
              <Icon name="x" size={14} />
            </button>
          </div>
        </header>
        {recipRows}
        {body("qr-body")}
        {footer}
      </section>
    );
  }

  return (
    <section className="qr-full" role="dialog" aria-label={subject} onKeyDown={onKey}>
      <header className="qr-full-bar">
        <div className="qr-bar-group">
          <button className="qr-icon-btn" onClick={onClose} {...tipAttrs(t("qrCloseSave"), "Esc")}>
            <Icon name="x" size={15} />
          </button>
          <span className="qr-sep" aria-hidden="true" />
          <button className="qr-icon-btn" onClick={() => setFull(false)} {...tipAttrs(t("qrShrink"))}>
            <Icon name="minimize" size={15} />
          </button>
          <button className="qr-icon-btn" onClick={onPopOut} {...tipAttrs(t("qrPopOut"))}>
            <Icon name="popout" size={15} />
          </button>
        </div>
      </header>
      <div className="qr-full-main">
        <h2 className="qr-full-title">{subject}</h2>
        {recipRows}
        {body("qr-full-body")}
      </div>
      {footer}
    </section>
  );
}

/** 收件人一行：可直接编辑，输入时实时解析，失焦时整理成标准格式 */
function RecipRow({ label, list, onChange }: { label: string; list: Address[]; onChange: (v: Address[]) => void }) {
  const [raw, setRaw] = useState(() => fmtRecipients(list));
  return (
    <div className="qr-to">
      <span className="qr-label">{label}</span>
      <input
        className="qr-to-input"
        value={raw}
        aria-label={label}
        onChange={(e) => {
          setRaw(e.target.value);
          onChange(parseRecipients(e.target.value));
        }}
        onBlur={() => setRaw(fmtRecipients(list))}
      />
    </div>
  );
}
