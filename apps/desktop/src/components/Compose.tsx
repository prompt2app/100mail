import { useEffect, useRef, useState, type MutableRefObject, type DragEvent as ReactDragEvent, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { AddressBookDialog } from "./AddressBookDialog";
import { signatureHtml } from "../signature";
import type { Account, Address, Attachment, Draft, Id } from "../types";
import { useT } from "../context";
import { isTauri, onFileDrop, pickFiles, saveDraft, searchContacts, syncAddressBooks, type PickedFile } from "../api";
import { pressClick } from "../click";
import { addressLabel, avatarColor, formatSize, initials, isEmail, parseAddressInput, safeHtml, timeFor, parseLocalDateTime, type TimeOption } from "../utils";
import { Icon, type IconName } from "./Icon";
import { tipAttrs } from "./Tooltip";
import { handleEditorPaste } from "../pasteImage";

export type ComposeMode = "new" | "reply" | "forward" | "draft";

export interface ComposeInitial {
  mode: ComposeMode;
  draft: Draft;
  /** 草稿或回复的 HTML 正文（不含签名） */
  bodyHtml: string;
  /** 转发时原邮件的附件（只展示，由后端附上） */
  forwardedAttachments?: Attachment[];
  /** 正文已含签名与引用（从快速回复小窗弹出时），原样放入编辑器，不再包裹签名 */
  prebuilt?: boolean;
}

interface Props {
  accounts: Account[];
  initial: ComposeInitial;
  undoSeconds: number;
  onClose: () => void;
  onSend: (draft: Draft, sendAt?: number) => Promise<boolean>;
  onDraftSaved: (id: Id) => void;
  onError: (msg: string) => void;
  /** 嵌在阅读区里编辑草稿（草稿箱）：没有遮罩、不浮在中间，铺满阅读区；样式和写信窗口一致 */
  embedded?: boolean;
  /** 取当前内容：有改动时返回草稿，没改动（或已保存 / 已发送）返回 null。App 切换草稿、关闭时据此决定要不要保存 */
  snapshot?: MutableRefObject<(() => Draft | null) | null>;
}

const SIG_OPEN = '<div class="signature" data-sig="1">';

function signatureBlock(html: string) {
  return html ? `${SIG_OPEN}${html}</div>` : `${SIG_OPEN}</div>`;
}

export function Compose(props: Props) {
  const { t, lang } = useT();
  const { accounts, initial } = props;
  const d0 = initial.draft;
  const [accountId, setAccountId] = useState<Id>(d0.accountId || accounts[0]?.id || "");
  const [to, setTo] = useState<Address[]>(d0.to);
  const [cc, setCc] = useState<Address[]>(d0.cc);
  const [bcc, setBcc] = useState<Address[]>(d0.bcc);
  const [showCc, setShowCc] = useState(d0.cc.length > 0 || d0.bcc.length > 0);
  const [subject, setSubject] = useState(d0.subject);
  const [attachments, setAttachments] = useState<PickedFile[]>(d0.attachments);
  const [savingDraft, setSavingDraft] = useState(false);
  const [maximized, setMaximized] = useState(false);
  const [dropping, setDropping] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const [customSchedule, setCustomSchedule] = useState(false);
  const [sending, setSending] = useState(false);
  const draftIdRef = useRef<Id | undefined>(d0.id);
  const editorRef = useRef<HTMLDivElement | null>(null);

  const account = accounts.find((a) => a.id === accountId) ?? accounts[0];

  // 后台同步邮箱服务器上的通讯录（6 小时内同步过的跳过），写信联想就能搜到（LHZP-3542）
  useEffect(() => {
    void syncAddressBooks(false).catch(() => {});
  }, []);

  // 初始化正文：正文 + 签名 + 引用
  useEffect(() => {
    const ed = editorRef.current;
    if (!ed) return;
    const sig = signatureHtml(account?.signature ?? "");
    const body = safeHtml(initial.bodyHtml || "<p><br></p>");
    if (initial.mode === "draft" || initial.prebuilt) {
      // 草稿/撤回的邮件：签名已在正文中，原样恢复
      ed.innerHTML = body;
    } else if (initial.mode === "reply" || initial.mode === "forward") {
      ed.innerHTML = `<p><br></p>${signatureBlock(sig)}${body.replace(/^<br><br>/, "")}`;
    } else {
      ed.innerHTML = `${body}${signatureBlock(sig)}`;
    }
    // 光标放到最前
    ed.focus();
    const sel = window.getSelection();
    const r = document.createRange();
    r.setStart(ed, 0);
    r.collapse(true);
    sel?.removeAllRanges();
    sel?.addRange(r);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const changeAccount = (id: Id) => {
    setAccountId(id);
    const acc = accounts.find((a) => a.id === id);
    const sig = editorRef.current?.querySelector<HTMLElement>(".signature");
    if (sig && acc) sig.innerHTML = signatureHtml(acc.signature);
  };

  const buildDraft = (): Draft => {
    const html = editorRef.current?.innerHTML ?? "";
    const text = editorRef.current?.innerText ?? "";
    return {
      id: draftIdRef.current,
      accountId,
      to,
      cc,
      bcc,
      subject,
      html,
      text,
      attachments,
      inReplyTo: d0.inReplyTo,
      references: d0.references,
      replyToMessageId: d0.replyToMessageId,
      forwardAttachmentsFrom: d0.forwardAttachmentsFrom,
    };
  };

  const hasContent = () => to.length > 0 || cc.length > 0 || subject.trim() !== "" || (editorRef.current?.innerText.trim() ?? "") !== "" || !!editorRef.current?.querySelector("img") || attachments.length > 0;

  /** 关闭 = 不保存（编辑已有草稿时保留服务器上的旧内容）。只有点「保存草稿」才落盘。 */
  const closeCompose = () => props.onClose();

  /** 点「保存草稿」：保存到草稿箱后关闭写信窗口。什么都没写就等同取消（不产生空草稿）。 */
  const saveAndClose = async () => {
    if (savingDraft) return;
    if (!hasContent()) {
      props.onClose();
      return;
    }
    setSavingDraft(true);
    try {
      const d = buildDraft();
      const id = await saveDraft(d);
      draftIdRef.current = id;
      baselineRef.current = contentKey(d);
      props.onDraftSaved(id);
      props.onClose();
    } catch (e) {
      setSavingDraft(false);
      props.onError(String(e));
    }
  };

  // 拖放添加附件（Tauri 能拿到真实路径；浏览器里走 DOM 拖放的文件名）
  useEffect(() => {
    return onFileDrop((paths) => {
      setAttachments((list) => [
        ...list,
        ...paths.map((p) => ({ path: p, filename: p.split(/[\\/]/).pop() || p, size: 0 })),
      ]);
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const addFiles = async () => {
    try {
      const picked = await pickFiles();
      if (picked.length) {
        setAttachments((list) => [...list, ...picked]);
      }
    } catch (e) {
      props.onError(String(e));
    }
  };

  const domDrop = (e: ReactDragEvent) => {
    e.preventDefault();
    setDropping(false);
    if (isTauri()) return;
    const files = Array.from(e.dataTransfer.files);
    if (!files.length) return;
    setAttachments((list) => [...list, ...files.map((f) => ({ path: `mock://${f.name}`, filename: f.name, size: f.size }))]);
  };

  // 嵌入模式：记下打开时的内容，之后有改动才需要保存（只看一眼就关，不产生多余的保存和服务器副本）
  const contentKey = (d: Draft) =>
    JSON.stringify([d.accountId, d.to, d.cc, d.bcc, d.subject, d.html, d.attachments.map((a) => a.path)]);
  const baselineRef = useRef<string | null>(null);
  const doneRef = useRef(false);
  useEffect(() => {
    baselineRef.current = contentKey(buildDraft());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (props.snapshot) {
    props.snapshot.current = () => {
      if (doneRef.current) return null;
      const d = buildDraft();
      return contentKey(d) === baselineRef.current ? null : d;
    };
  }

  const sendNow = async (sendAt?: number) => {
    if (sending) return;
    if (to.length === 0) {
      setSendError(t("noRecipient"));
      return;
    }
    setSendError(null);
    setSending(true);
    setScheduleOpen(false);
    const ok = await props.onSend(buildDraft(), sendAt);
    if (ok) doneRef.current = true;
    setSending(false);
    if (!ok) setSendError(t("outboxFailed"));
  };

  // 键盘：⌘Enter 发送，Esc 关闭（不在菜单打开时）
  const onKey = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      void sendNow();
    } else if (e.key === "Escape") {
      if (scheduleOpen) setScheduleOpen(false);
      else if (linkOpen) setLinkOpen(false);
      else if (customSchedule) setCustomSchedule(false);
      else void closeCompose();
    }
  };

  // ---- 富文本 ----
  const [linkOpen, setLinkOpen] = useState(false);
  const [linkUrl, setLinkUrl] = useState("https://");
  const savedRange = useRef<Range | null>(null);

  const exec = (cmd: string, value?: string) => {
    editorRef.current?.focus();
    document.execCommand(cmd, false, value);
  };

  const openLink = () => {
    const sel = window.getSelection();
    savedRange.current = sel && sel.rangeCount ? sel.getRangeAt(0).cloneRange() : null;
    setLinkOpen(true);
  };

  const applyLink = () => {
    const url = linkUrl.trim();
    setLinkOpen(false);
    if (!url || url === "https://") return;
    const sel = window.getSelection();
    if (savedRange.current && sel) {
      sel.removeAllRanges();
      sel.addRange(savedRange.current);
    }
    editorRef.current?.focus();
    document.execCommand("createLink", false, url);
  };

  const sendLabel = t("send");

  const panel = (
      <div
        className={`compose${props.embedded ? " compose-embedded" : maximized ? " max" : ""}${dropping ? " dropping" : ""}`}
        role="dialog"
        aria-label={t("compose")}
        onKeyDown={onKey}
        onDragOver={(e) => {
          e.preventDefault();
          setDropping(true);
        }}
        onDragLeave={() => setDropping(false)}
        onDrop={domDrop}
      >
        <header className="compose-head drag-host">
          {!props.embedded && <div className="drag-strip" data-tauri-drag-region aria-hidden="true" />}
          <span className="compose-title">
            {initial.mode === "draft"
              ? t("draftTitle")
              : initial.mode === "reply"
                ? t("replyTitle")
                : initial.mode === "forward"
                  ? t("forwardTitle")
                  : t("composeTitle")}
          </span>
          <span className="grow" />
          <span className="save-state">{savingDraft ? t("draftSaving") : ""}</span>
          {!props.embedded && (
            <button className="icon-btn ghost" {...pressClick(() => setMaximized((v) => !v))} {...tipAttrs(maximized ? t("restore") : t("maximize"))}>
              <Icon name={maximized ? "minimize" : "maximize"} size={14} />
            </button>
          )}
          <button className="icon-btn ghost" {...pressClick(closeCompose)} {...tipAttrs(t("closeCompose"))}>
            <Icon name="x" size={14} />
          </button>
        </header>

        <div className="compose-fields">
          <div className="field-row">
            <span className="field-label">{t("fromAccount")}</span>
            <span className="account-select-wrap">
              <select className="account-select" value={accountId} onChange={(e) => changeAccount(e.target.value)} aria-label={t("fromAccount")}>
                {accounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {/* 名字就是邮箱（没设昵称）时只显示一次，不要「x@y.com <x@y.com>」 */}
                    {!a.displayName || a.displayName === a.email ? a.email : `${a.displayName} <${a.email}>`}
                  </option>
                ))}
              </select>
              <span className="account-select-chev" aria-hidden="true">
                <Icon name="chevronDown" size={12} strokeWidth={2} />
              </span>
            </span>
          </div>
          <RecipientField
            label={t("to")}
            value={to}
            placeholder={t("toPlaceholder")}
            onChange={(v) => {
              setTo(v);
            }}
            extra={
              !showCc ? (
                <button className="link-btn" onClick={() => setShowCc(true)}>
                  {t("addCc")}
                </button>
              ) : null
            }
          />
          {showCc && (
            <>
              <RecipientField
                label={t("cc")}
                value={cc}
                placeholder={t("toPlaceholder")}
                onChange={(v) => {
                  setCc(v);
                }}
              />
              <RecipientField
                label={t("bcc")}
                value={bcc}
                placeholder={t("toPlaceholder")}
                onChange={(v) => {
                  setBcc(v);
                }}
              />
            </>
          )}
          <div className="field-row">
            <span className="field-label">{t("subject")}</span>
            <input
              className="subject-input"
              value={subject}
              placeholder={t("subjectPlaceholder")}
              onChange={(e) => {
                setSubject(e.target.value);
              }}
              aria-label={t("subject")}
            />
          </div>
        </div>

        <div className="rt-toolbar" role="toolbar">
          <RtBtn icon="bold" label={t("bold")} onClick={() => exec("bold")} />
          <RtBtn icon="italic" label={t("italic")} onClick={() => exec("italic")} />
          <RtBtn icon="underline" label={t("underline")} onClick={() => exec("underline")} />
          <span className="rt-sep" />
          <RtBtn icon="ul" label={t("bulletList")} onClick={() => exec("insertUnorderedList")} />
          <RtBtn icon="ol" label={t("numberList")} onClick={() => exec("insertOrderedList")} />
          <RtBtn icon="link" label={t("link")} onClick={openLink} />
          <RtBtn icon="quote" label={t("quote")} onClick={() => exec("formatBlock", "blockquote")} />
          <RtBtn icon="eraser" label={t("clearFormat")} onClick={() => exec("removeFormat")} />
          <span className="rt-sep" />
          <RtBtn icon="paperclip" label={t("addAttachment")} onClick={addFiles} />
          {linkOpen && (
            <div className="link-pop">
              <input
                autoFocus
                value={linkUrl}
                onChange={(e) => setLinkUrl(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") applyLink();
                  if (e.key === "Escape") setLinkOpen(false);
                }}
                aria-label={t("linkUrl")}
              />
              <button className="btn small primary" onClick={applyLink}>
                {t("confirm")}
              </button>
            </div>
          )}
        </div>

        <div className="editor-wrap" onMouseDown={(e) => e.stopPropagation()}>
          <div
            ref={editorRef}
            className="editor"
            contentEditable
            suppressContentEditableWarning
            role="textbox"
            aria-multiline="true"
            aria-label={t("bodyPlaceholder")}
            data-placeholder={t("bodyPlaceholder")}
            // 粘贴截图 / 图片：插在光标处，发送时转成内嵌图片；粘贴复制的文件：加到底部附件；其他内容照常粘贴（保留格式）
            onPaste={(e) =>
              handleEditorPaste(e, {
                plainText: false,
                onTooBig: (name) => props.onError(t("pasteImageTooBig", { name })),
                onAttach: (picked) => setAttachments((list) => [...list, ...picked]),
                onError: props.onError,
              })
            }
          />
        </div>

        {(attachments.length > 0 || (initial.forwardedAttachments?.length ?? 0) > 0) && (
          <div className="compose-atts">
            {attachments.map((a, i) => (
              <span className="att-chip" key={`${a.path}-${i}`}>
                <Icon name="paperclip" size={12} />
                <span className="att-chip-name">{a.filename}</span>
                {a.size > 0 && <span className="att-chip-size">{formatSize(a.size)}</span>}
                <button
                  className="chip-x"
                  aria-label={t("attachmentRemove")}
                  onClick={() => {
                    setAttachments((list) => list.filter((_, idx) => idx !== i));
                  }}
                >
                  <Icon name="x" size={10} />
                </button>
              </span>
            ))}
            {initial.forwardedAttachments?.map((a) => (
              <span className="att-chip fwd" key={a.id} title={t("forwardedAttachment")}>
                <Icon name="paperclip" size={12} />
                <span className="att-chip-name">{a.filename}</span>
                <span className="att-chip-size">{t("forwardedAttachment")}</span>
              </span>
            ))}
          </div>
        )}

        {dropping && <div className="drop-hint">{t("dropToAttach")}</div>}

        <footer className="compose-foot">
          {sendError && (
            <span className="inline-error small" role="alert">
              {sendError}
            </span>
          )}
          <span className="grow" />
          <button
            className="ghost-btn"
            {...pressClick(() => void saveAndClose())}
            disabled={savingDraft}
            {...tipAttrs(t("saveDraft"))}
          >
            <Icon name="save" size={14} />
            {savingDraft ? t("draftSaving") : t("saveDraft")}
          </button>
          <div className="split-btn">
            <button className="btn primary" {...pressClick(() => void sendNow())} disabled={sending} {...tipAttrs(sendLabel, "⌘↵")}>
              <Icon name="send" size={14} />
              {sendLabel}
            </button>
            <button className="btn primary caret" onClick={() => setScheduleOpen((v) => !v)} {...tipAttrs(t("scheduleSend"))} aria-expanded={scheduleOpen}>
              <Icon name="chevronDown" size={12} />
            </button>
            {scheduleOpen && (
              <ScheduleMenu
                lang={lang}
                onPick={(opt) => sendNow(timeFor(opt))}
                onCustom={() => {
                  setScheduleOpen(false);
                  setCustomSchedule(true);
                }}
                onClose={() => setScheduleOpen(false)}
              />
            )}
          </div>
        </footer>

        {customSchedule && (
          <CustomTime
            title={t("scheduleCustomTitle")}
            onCancel={() => setCustomSchedule(false)}
            onConfirm={(ts) => {
              setCustomSchedule(false);
              sendNow(ts);
            }}
          />
        )}
      </div>
  );

  if (props.embedded) return panel;
  return (
    <div className="modal-backdrop compose-backdrop" onMouseDown={(e) => e.target === e.currentTarget && void closeCompose()}>
      {panel}
    </div>
  );
}

function RtBtn(props: { icon: IconName; label: string; onClick: () => void }) {
  return (
    <button
      className="rt-btn"
      onMouseDown={(e) => e.preventDefault()}
      onClick={props.onClick}
      {...tipAttrs(props.label)}
      type="button"
    >
      <Icon name={props.icon} size={15} />
    </button>
  );
}

function ScheduleMenu(props: { lang: import("../i18n").Lang; onPick: (o: TimeOption) => void; onCustom: () => void; onClose: () => void }) {
  const { t } = useT();
  const items: { o: TimeOption; label: string; hint: string }[] = [
    { o: "h1", label: t("schedule1h"), hint: "" },
    { o: "today18", label: t("scheduleToday18"), hint: "" },
    { o: "tomorrow8", label: t("scheduleTomorrow8"), hint: "" },
    { o: "monday8", label: t("scheduleMonday8"), hint: "" },
  ];
  return (
    <div className="popover schedule-menu" role="menu" onMouseLeave={() => props.onClose()}>
      <div className="popover-title">{t("scheduleSend")}</div>
      {items.map((it) => (
        <button key={it.o} role="menuitem" className="pop-item" onClick={() => props.onPick(it.o)}>
          <span>{it.label}</span>
          <span className="faint">{timePreview(it.o)}</span>
        </button>
      ))}
      <button role="menuitem" className="pop-item" onClick={props.onCustom}>
        <span>{t("scheduleCustom")}</span>
      </button>
    </div>
  );
}

function timePreview(o: TimeOption) {
  const d = new Date(timeFor(o));
  const hm = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  return `${d.getMonth() + 1}/${d.getDate()} ${hm}`;
}

/** 本地日期 YYYY-MM-DD / 时分 HH:mm（不用原生 datetime-local，控件样式与对话框统一） */
function ymdOf(ts: number, plusDays = 0): string {
  const d = new Date(ts);
  d.setDate(d.getDate() + plusDays);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
function hmOf(ts: number): string {
  const d = new Date(ts);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}
const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const TIME_RE = /^([01]\d|2[0-3]):[0-5]\d$/;

export function CustomTime(props: { title: string; onCancel: () => void; onConfirm: (ts: number) => void; initial?: number }) {
  const { t } = useT();
  const init = props.initial ?? Date.now() + 60 * 60 * 1000;
  const [date, setDate] = useState(ymdOf(init));
  const [time, setTime] = useState(hmOf(init));
  const ts = DATE_RE.test(date) && TIME_RE.test(time) ? parseLocalDateTime(`${date}T${time}`) : null;
  const valid = ts !== null && ts > Date.now();
  const now = Date.now();
  return (
    <div className="modal-backdrop inner" onMouseDown={(e) => e.target === e.currentTarget && props.onCancel()}>
      <div
        className="mini-modal dt-modal"
        role="dialog"
        aria-label={props.title}
        onKeyDown={(e) => {
          // Esc 只关闭这个弹层，不能冒泡到写信窗口把整封草稿关掉
          if (e.key === "Escape") {
            e.stopPropagation();
            props.onCancel();
          }
        }}
      >
        <div className="mini-title">{props.title}</div>
        <label className="dt-label">
          <span>{t("dtDate")}</span>
          <input
            className="dt-input"
            value={date}
            inputMode="numeric"
            placeholder="2026-12-04"
            spellCheck={false}
            onChange={(e) => setDate(e.target.value.trim())}
            aria-invalid={!DATE_RE.test(date)}
          />
        </label>
        <div className="dt-chips" role="group" aria-label={t("dtDate")}>
          <button type="button" className="dt-chip" onClick={() => setDate(ymdOf(now))}>{t("dtToday")}</button>
          <button type="button" className="dt-chip" onClick={() => setDate(ymdOf(now, 1))}>{t("dtTomorrow")}</button>
          <button type="button" className="dt-chip" onClick={() => setDate(ymdOf(now, 2))}>{t("dtDayAfter")}</button>
        </div>
        <label className="dt-label">
          <span>{t("dtTime")}</span>
          <input
            className="dt-input"
            value={time}
            inputMode="numeric"
            placeholder="18:30"
            spellCheck={false}
            onChange={(e) => setTime(e.target.value.trim())}
            aria-invalid={!TIME_RE.test(time)}
          />
        </label>
        <div className="dt-chips" role="group" aria-label={t("dtTime")}>
          {["08:00", "12:00", "18:00", "21:00"].map((hm) => (
            <button type="button" key={hm} className={`dt-chip${time === hm ? " on" : ""}`} onClick={() => setTime(hm)}>
              {hm}
            </button>
          ))}
        </div>
        {!valid && <div className="inline-error small">{t("pastTime")}</div>}
        <div className="mini-actions">
          <button className="btn" onClick={props.onCancel}>
            {t("cancel")}
          </button>
          <button className="btn primary" disabled={!valid} onClick={() => ts && props.onConfirm(ts)}>
            {t("confirm")}
          </button>
        </div>
      </div>
    </div>
  );
}

// ---- 收件人 chip 输入 ----
function RecipientField(props: { label: string; value: Address[]; placeholder: string; onChange: (v: Address[]) => void; extra?: ReactNode }) {
  const [text, setText] = useState("");
  const [suggest, setSuggest] = useState<Address[]>([]);
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  // 输入法（如搜狗）正在拼写时，输入框里挂着带下划线、未上屏的文字。
  // 这时点联想项：地址照常加入，但输入法随后会把拼写的文字上屏写回输入框，看起来像没点中。
  // 所以拼写中点联想项时，先让输入框失焦结束拼写，并丢掉这次上屏的文字。
  const composingRef = useRef(false);
  // 输入法拼写中（搜狗等）：它的候选框就贴在光标正下方，会正好盖住联想列表的第一条，
  // 点下去点的是输入法的候选框，百邮收不到（界面测试实测：候选框 287×64 盖在第一条上）。
  // 拼写期间把联想列表整体下移，避开候选框。
  const [composing, setComposing] = useState(false);
  const dropComposedRef = useRef(false);

  useEffect(() => {
    const q = text.trim();
    if (!q) {
      setSuggest([]);
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(async () => {
      try {
        const list = await searchContacts(q);
        if (!cancelled) {
          setSuggest(list.filter((a) => !props.value.some((v) => v.email === a.email)));
          setActive(0);
        }
      } catch {
        if (!cancelled) setSuggest([]);
      }
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [text]);

  const commit = (a: Address) => {
    if (!isEmail(a.email)) return false;
    if (!props.value.some((v) => v.email.toLowerCase() === a.email.toLowerCase())) props.onChange([...props.value, a]);
    setText("");
    setSuggest([]);
    return true;
  };

  /** 点联想项：按下就选中（不等松开，输入法会扣住松开事件，见 click.ts） */
  const pickSuggest = (a: Address) => {
    const input = inputRef.current;
    // 不管有没有检测到「正在拼写」都按拼写处理：搜狗有时不发 compositionstart，
    // 选中后又把拼音（如「Je」）写回输入框，联想再冒出来，看起来像没选中、要选第二次。
    // 所以选中后短时间内丢掉一切写回的文字，并失焦一次结束拼写，再把焦点还回来。
    dropComposedRef.current = true;
    commit(a);
    input?.blur();
    window.setTimeout(() => {
      dropComposedRef.current = false;
      setText("");
      setSuggest([]);
      if (input) {
        input.value = "";
        input.focus();
      }
    }, 120);
  };

  const commitText = () => {
    const a = parseAddressInput(text);
    if (a && commit(a)) return true;
    return false;
  };

  const [bookOpen, setBookOpen] = useState(false);
  const { t } = useT();

  return (
    <div className="field-row recipients">
      {/* 点标签或行末图标打开通讯录窗口（LHZP-3542） */}
      <button type="button" className="field-label field-label-btn" onClick={() => setBookOpen(true)} {...tipAttrs(t("abOpen"))}>
        {props.label}
      </button>
      <div className="chips" onClick={() => inputRef.current?.focus()}>
        {props.value.map((a) => (
          <span className="chip" key={a.email} title={a.email}>
            {addressLabel(a)}
            <button
              aria-label={`×${a.email}`}
              onClick={(e) => {
                e.stopPropagation();
                props.onChange(props.value.filter((x) => x.email !== a.email));
              }}
            >
              <Icon name="x" size={9} strokeWidth={2.4} />
            </button>
          </span>
        ))}
        <input
          ref={inputRef}
          className="chip-input"
          value={text}
          placeholder={props.value.length ? "" : props.placeholder}
          onCompositionStart={() => {
            composingRef.current = true;
            setComposing(true);
          }}
          onCompositionEnd={() => {
            composingRef.current = false;
            setComposing(false);
          }}
          onChange={(e) => {
            if (dropComposedRef.current) return;
            const v = e.target.value;
            const a = /[,，;；]$/.test(v) ? parseAddressInput(v.slice(0, -1)) : null;
            if (a && commit(a)) return;
            setText(v);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && suggest.length) {
              e.preventDefault();
              setActive((i) => (i + 1) % suggest.length);
            } else if (e.key === "ArrowUp" && suggest.length) {
              e.preventDefault();
              setActive((i) => (i - 1 + suggest.length) % suggest.length);
            } else if (e.key === "Enter" || e.key === "," || e.key === "Tab") {
              if (suggest.length && text.trim() && e.key !== "," && suggest[active]) {
                e.preventDefault();
                commit(suggest[active]);
              } else if (text.trim()) {
                if (commitText()) e.preventDefault();
              }
            } else if (e.key === "Backspace" && !text && props.value.length) {
              props.onChange(props.value.slice(0, -1));
            } else if (e.key === "Escape" && suggest.length) {
              // 第一下 Esc 只收起联想列表，不要冒泡到写信窗口的「Esc 关闭」
              e.stopPropagation();
              setSuggest([]);
            }
          }}
          onBlur={() => {
            if (!dropComposedRef.current && text.trim()) commitText();
          }}
          aria-label={props.label}
        />
        {suggest.length > 0 && (
          <div className={`popover suggest${composing ? " below-ime" : ""}`} role="listbox">
            {suggest.map((a, i) => (
              <button
                key={a.email}
                role="option"
                aria-selected={i === active}
                className={`pop-item${i === active ? " active" : ""}`}
                onMouseEnter={() => setActive(i)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  if (e.button === 0) pickSuggest(a);
                }}
                onClick={(e) => {
                  if (e.detail === 0) pickSuggest(a);
                }}
              >
                <span className="sg-avatar" style={{ background: avatarColor(a.email) }} aria-hidden="true">
                  {initials(addressLabel(a))}
                </span>
                {a.name && a.name !== a.email ? (
                  <>
                    <span className="sg-name">{a.name}</span>
                    <span className="sg-email faint">{a.email}</span>
                  </>
                ) : (
                  <span className="sg-name">{a.email}</span>
                )}
              </button>
            ))}
          </div>
        )}
      </div>
      <button type="button" className="icon-btn ghost ab-open" onClick={() => setBookOpen(true)} {...tipAttrs(t("abOpen"))} aria-label={t("abOpen")}>
        <Icon name="user" size={14} />
      </button>
      {props.extra}
      {bookOpen && (
        <AddressBookDialog
          title={t("abTitle")}
          value={props.value}
          onClose={() => {
            setBookOpen(false);
            inputRef.current?.focus();
          }}
          onDone={(v) => {
            props.onChange(v);
            setBookOpen(false);
            inputRef.current?.focus();
          }}
        />
      )}
    </div>
  );
}
