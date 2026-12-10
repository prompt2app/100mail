// 快速回复小窗（round2 第 42 节）：阅读区右下角的小窗，可放大为占满阅读区，也可弹出到独立写信窗口。
// 小窗的打开/关闭/发送由 App 统一处理（复用 sendDraft、saveDraft、setCompose）；这里只管输入与显示。
// 小窗的最新内容通过 handle 句柄交给 App，App 在关闭、发送、弹出、切换会话时读取快照。
import { useEffect, useRef, useState, type KeyboardEvent, type MutableRefObject } from "react";
import { signatureHtml } from "../signature";
import type { Account, Address, Attachment, Draft, Id } from "../types";
import { useT, useToast } from "../context";
import { pickFiles } from "../api";
import { pressClick } from "../click";
import { escapeHtml, parseAddressInput } from "../utils";
import { handleEditorPaste } from "../pasteImage";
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
  /** 用户写的部分的 HTML（可含粘贴的图片）；没有时由 text 生成 */
  html?: string;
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
  return userHtml(q) + q.tail;
}

/** 用户写的部分：有编辑器 HTML 用它，否则由纯文本生成 */
function userHtml(q: Pick<QuickState, "text" | "html">): string {
  if (q.html !== undefined && (q.html.trim() !== "" || !q.text)) return q.html.trim() ? q.html : "<p><br></p>";
  return q.text ? `<p>${escapeHtml(q.text).replace(/\n/g, "<br>")}</p>` : "<p><br></p>";
}

const hasImage = (q: Pick<QuickState, "html">) => /<img\b/i.test(q.html ?? "");

/** 小窗内容转成草稿（保存 / 发送 / 弹出共用） */
export function quickDraft(q: QuickState): Draft {
  return { ...q.base, id: q.draftId, html: quickHtml(q), text: q.text };
}

/** 有可保存的内容：正文或附件任一不为空。
 *  收件人、引用是回复/转发时自动填的，不算内容——否则点一下就关掉也会留下一封空草稿。 */
export function hasQuickContent(q: QuickState): boolean {
  return q.text.trim() !== "" || hasImage(q) || q.base.attachments.length > 0;
}

const addressKey = (list: Address[]) => list.map((a) => `${a.name ?? ""}<${a.email}>`).join("\u0000");
const attachKey = (list: Draft["attachments"]) => list.map((a) => a.path).join("\u0000");

/** 编辑已有草稿时，内容和打开时一样：关闭不必再存一次。
 *  否则打开草稿看一眼再关掉，就会在服务器草稿箱里多出一份副本。 */
export function quickUnchanged(q: QuickState, seed: QuickState): boolean {
  return (
    q.text === seed.text &&
    (q.html ?? "") === (seed.html ?? "") &&
    q.tail === seed.tail &&
    q.base.accountId === seed.base.accountId &&
    q.base.subject === seed.base.subject &&
    addressKey(q.base.to) === addressKey(seed.base.to) &&
    addressKey(q.base.cc) === addressKey(seed.base.cc) &&
    addressKey(q.base.bcc) === addressKey(seed.base.bcc) &&
    attachKey(q.base.attachments) === attachKey(seed.base.attachments)
  );
}

/** 把已存草稿的 HTML 拆成「用户文字」和「签名与引用」：编辑时只改文字部分，引用与签名原样保留。 */
export function quickFromDraftHtml(html: string, fallbackText: string): { text: string; html?: string; tail: string } {
  if (!html.trim()) return { text: fallbackText, tail: "" };
  const marks = ['<div class="signature"', '<div class="quote-meta"'];
  let cut = -1;
  for (const mk of marks) {
    const i = html.indexOf(mk);
    if (i >= 0 && (cut < 0 || i < cut)) cut = i;
  }
  const head = cut >= 0 ? html.slice(0, cut) : html;
  const tail = cut >= 0 ? html.slice(cut) : "";
  // 正文里有图片时保留 HTML，编辑时图片还在；纯文字草稿仍按文字编辑
  return { text: htmlToPlain(head), html: /<img\b/i.test(head) ? head : undefined, tail };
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
  const bodyRef = useRef<HTMLDivElement | null>(null);
  // 发送、关闭等按钮按下即触发：输入法会扣住松开事件，等 click 要点两次（见 click.ts）
  const sendClick = pressClick(onSend);
  const closeClick = pressClick(onClose);
  const popOutClick = pressClick(onPopOut);

  // 每次渲染都把最新内容交给 App（关闭、发送、弹出、切换会话时读取）
  handle.current = () => q;

  // 切换视图后正文重新挂载：焦点放回正文，光标放到末尾
  // 正文是可编辑 div（为了能粘贴图片）：挂载时把当前内容写进去，之后由用户输入驱动，不随渲染回写
  useEffect(() => {
    const el = bodyRef.current;
    if (!el) return;
    const cur = handle.current?.() ?? q;
    const h = cur.html ?? (cur.text ? escapeHtml(cur.text).replace(/\n/g, "<br>") : "");
    el.innerHTML = h;
    el.focus();
    const r = document.createRange();
    r.selectNodeContents(el);
    r.collapse(false);
    const sel = window.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(r);
    // eslint-disable-next-line react-hooks/exhaustive-deps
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
      const newSig = signatureHtml(acc.signature);
      if (s.sig !== undefined && s.sig !== newSig) {
        const oldBlock = `<div class="signature">${s.sig}</div>`;
        tail = tail.replace(oldBlock, () => `<div class="signature">${newSig}</div>`);
      }
      return { ...s, base: { ...s.base, accountId: id }, sig: s.sig === undefined ? undefined : newSig, tail };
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
  const canSend = hasQuickContent(q);

  // 编辑草稿时主题也要能改：回复/转发沿用原主题，不给输入框
  const subjectRow =
    q.kind === "draft" ? (
      <div className="qr-to">
        <span className="qr-label">{t("subject")}</span>
        <input
          className="qr-to-input"
          value={q.base.subject}
          aria-label={t("subject")}
          placeholder={t("subjectPlaceholder")}
          onChange={(e) => patchBase({ subject: e.target.value })}
        />
      </div>
    ) : null;

  const recipRows = (
    <>
      <RecipRow label={t("qrToLabel")} list={q.base.to} onChange={(v) => patchBase({ to: v })} />
      {q.base.cc.length > 0 && <RecipRow label={t("qrCcLabel")} list={q.base.cc} onChange={(v) => patchBase({ cc: v })} />}
    </>
  );

  /** 编辑器内容 → 状态：text 用于判断是否为空、草稿纯文本；html 原样发送（含图片） */
  const syncBody = () => {
    const el = bodyRef.current;
    if (!el) return;
    const text = el.innerText.replace(/\n$/, "");
    const empty = !text.trim() && !el.querySelector("img");
    patch({ text: empty ? "" : text, html: empty ? "" : el.innerHTML });
  };

  const body = (cls: string) => (
    <div
      ref={bodyRef}
      className={`${cls} qr-editor`}
      contentEditable
      suppressContentEditableWarning
      role="textbox"
      aria-multiline="true"
      data-placeholder={t("qrBodyPlaceholder")}
      data-empty={!q.text.trim() && !hasImage(q) ? "" : undefined}
      aria-label={t("qrBodyPlaceholder")}
      onInput={syncBody}
      onPaste={(e) =>
        handleEditorPaste(e, {
          plainText: true,
          onTooBig: (name) => toast.push(t("pasteImageTooBig", { name }), "error"),
          onChange: syncBody,
          onAttach: (picked) => setQ((s) => ({ ...s, base: { ...s.base, attachments: [...s.base.attachments, ...picked] } })),
          onError: (msg) => toast.push(msg, "error"),
        })
      }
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
        <button className="qr-send" {...sendClick} disabled={!canSend} {...tipAttrs(t("send"), "⌘↵")}>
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
            <button className="qr-icon-btn" {...pressClick(() => setFull(true))} {...tipAttrs(t("qrExpand"))}>
              <Icon name="maximize" size={14} />
            </button>
            <button className="qr-icon-btn" {...popOutClick} {...tipAttrs(t("qrPopOut"))}>
              <Icon name="popout" size={14} />
            </button>
            <button className="qr-icon-btn" {...closeClick} {...tipAttrs(t("qrCloseSave"), "Esc")}>
              <Icon name="x" size={14} />
            </button>
          </div>
        </header>
        {subjectRow}
        {recipRows}
        {body("qr-body")}
        {/* 转发/回复会带上的签名与原文引用：默认收起，点「显示引用内容」才展开 */}
        <QuotePreview html={q.tail} />
        {footer}
      </section>
    );
  }

  return (
    <section className="qr-full" role="dialog" aria-label={subject} onKeyDown={onKey}>
      <header className="qr-full-bar">
        <div className="qr-bar-group">
          <button className="qr-icon-btn" {...closeClick} {...tipAttrs(t("qrCloseSave"), "Esc")}>
            <Icon name="x" size={15} />
          </button>
          <span className="qr-sep" aria-hidden="true" />
          <button className="qr-icon-btn" {...pressClick(() => setFull(false))} {...tipAttrs(t("qrShrink"))}>
            <Icon name="minimize" size={15} />
          </button>
          <button className="qr-icon-btn" {...popOutClick} {...tipAttrs(t("qrPopOut"))}>
            <Icon name="popout" size={15} />
          </button>
        </div>
      </header>
      <div className="qr-full-main">
        {q.kind === "draft" ? subjectRow : <h2 className="qr-full-title">{subject}</h2>}
        {recipRows}
        {body("qr-full-body")}
        <QuotePreview html={q.tail} />
      </div>
      {footer}
    </section>
  );
}

/** 引用原文预览：默认收起成一行，点开才显示（QQ 邮箱、Outlook 都是这个习惯）。
 *  引用照常随邮件发出，这里只是别让整段原文一打开就占满小窗。 */
function QuotePreview({ html }: { html: string }) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  if (!html.trim()) return null;
  return (
    <>
      <button type="button" className="qr-quote-toggle" onClick={() => setOpen((v) => !v)} aria-expanded={open}>
        <Icon name={open ? "chevronDown" : "chevronRight"} size={12} />
        <span>{open ? t("hideQuote") : t("showQuote")}</span>
      </button>
      {open && <div className="qr-quoted" aria-label={t("quote")} dangerouslySetInnerHTML={{ __html: html }} />}
    </>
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
