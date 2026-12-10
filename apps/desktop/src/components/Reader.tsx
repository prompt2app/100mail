import { useEffect, useMemo, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { Account, Address, Attachment, BlockScope, Folder, MessageDetail, MessageSummary } from "../types";
import { useT, useToast } from "../context";
import * as api from "../api";
import { addressList, addressLabel, avatarColor, formatDateTime, formatFullDate, formatSize, initials } from "../utils";
import { copyToClipboard, messageLink, messageToMarkdown, messageToPlainText, printMessages, safeFileName } from "../readerTools";
import { PALETTE_EVENT, READER_CMD_EVENT } from "../commands";
import { HtmlFrame } from "./HtmlFrame";
import { cleanSnippet, isPlainHtml, looksLikeMarkdown, markdownToHtml } from "../markdown";
import { Icon, type IconName } from "./Icon";
import { ReaderMoreMenu } from "./ReaderMoreMenu";
import { DraftCard } from "./DraftCard";
import { QuickReply, type QuickCtl } from "./QuickReply";
import { tipAttrs } from "./Tooltip";
import "../styles/r4-light.css";

export interface ReaderActions {
  archive: () => void;
  trash: () => void;
  snooze: (rect: DOMRect) => void;
  toggleStar: () => void;
  togglePin: () => void;
  markUnread: () => void;
  /** 工具栏「○」：已读 ↔ 未读切换（按当前状态） */
  toggleRead: () => void;
  /** 工具栏「✕」：关闭阅读（取消选中，回到空状态） */
  close: () => void;
  moveTo: (folderId: string) => void;
  spam: () => void;
  /** 拉黑：scope 缺省 = 地址（确认框里可改）；「屏蔽」子菜单里预选 */
  block: (scope?: BlockScope) => void;
  /** 回复 / 回复全部：在阅读区右下角打开快速回复小窗（round2 第 42 节） */
  reply: (all: boolean) => void;
  /** 转发：同样打开快速回复小窗（转发模式） */
  forward: () => void;
  /** 重新发送（已发送文件夹里的邮件）：用原内容打开新写信窗口 */
  resend: () => void;
  openLink: (url: string) => void;
  openAttachment: (msgId: string, att: Attachment) => void;
  saveAttachment: (msgId: string, att: Attachment) => void;
  loadRemote: (msgId: string) => void;
  alwaysLoadRemote: (msgId: string) => void;
  /** 会话里的草稿卡片：编辑（在小窗里继续写） */
  editDraft: (m: MessageDetail) => void;
  /** 草稿卡片：发送 */
  sendDraft: (m: MessageDetail) => void;
  /** 草稿卡片：删除 */
  deleteDraft: (m: MessageDetail) => void;
  unsnooze: () => void;
}

interface Props {
  summary?: MessageSummary;
  thread: MessageDetail[] | null;
  loading: boolean;
  error?: string;
  accounts: Account[];
  folders: Folder[];
  remoteHtml: Record<string, string>;
  actions: ReaderActions;
  onRetry: () => void;
  lang: import("../i18n").Lang;
  /** 深色主题：邮件正文用深底浅字；设计型 HTML 邮件放圆角白卡片 */
  dark?: boolean;
  /** 快速回复小窗（由 App 持有状态） */
  quick: QuickCtl;
  /** 草稿箱里正在编辑的草稿（嵌入的写信表单）：有它时盖住阅读区，替代快速回复小窗 */
  draftPane?: ReactNode;
}

export function Reader({ summary, thread, loading, error, accounts, folders, remoteHtml, actions, onRetry, dark = false, quick: quickCtl, draftPane }: Props) {
  const { t, lang } = useT();
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  /** 草稿文件夹的 id：会话里这些邮件显示成草稿卡片 */
  const draftFolderIds = useMemo(() => new Set(folders.filter((f) => f.role === "drafts").map((f) => f.id)), [folders]);

  // 切换会话时：只展开最新一封
  const threadKey = summary?.threadId;
  useEffect(() => {
    if (!thread?.length) return;
    setExpanded(new Set([thread[thread.length - 1].id]));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [threadKey, summary?.id]);

  const latest = thread?.[thread.length - 1];
  /** 最新一封非草稿邮件的下标：它默认展开，并带回复按钮 */
  let lastReplyIdx = -1;
  if (thread) for (let i = thread.length - 1; i >= 0; i--) if (!draftFolderIds.has(thread[i].folderId)) { lastReplyIdx = i; break; }
  const acc = summary ? accounts.find((a) => a.id === summary.accountId) : undefined;
  const subject = latest?.subject || summary?.subject || t("noSubject");
  const folderOfSummary = summary ? folders.find((f) => f.id === summary.folderId) : undefined;
  const inboxOfAccount = summary ? folders.find((f) => f.accountId === summary.accountId && f.role === "inbox") : undefined;
  const toast = useToast();

  /** 阅读区命令：「⋯」菜单、命令面板（mail:reader-cmd 事件）共用。 */
  const runCommand = (id: string) => {
    if (!summary) return;
    if (id.startsWith("move:")) return actions.moveTo(id.slice(5));
    const msg = latest;
    switch (id) {
      case "reply":
        return actions.reply(false);
      case "reply-all":
        return actions.reply(true);
      case "forward":
        return actions.forward();
      case "resend":
        return actions.resend();
      case "quick-reply":
        return actions.reply(false);
      case "spam":
        return actions.spam();
      case "snooze": {
        // 「稍后提醒」放在「⋯」菜单里：时间选单贴着「⋯」按钮弹出
        const r = document.querySelector(".reader-toolbar .rm-trigger")?.getBoundingClientRect();
        if (r) actions.snooze(r);
        return;
      }
      case "create-rule":
        // 第 38 节：打开「创建收件规则」弹窗（App 监听此事件，按这封邮件预填）
        window.dispatchEvent(new CustomEvent<MessageSummary>("mail:create-rule", { detail: summary }));
        return;
      case "block-address":
        return actions.block("address");
      case "block-domain":
        return actions.block("domain");
      case "print":
      case "export-pdf": {
        // 打印 = 隐藏 iframe 渲染干净的打印版；「存为 PDF」在系统打印框里完成
        const list = thread?.length ? thread : msg ? [msg] : [];
        printMessages(list, t, lang);
        return;
      }
      case "copy-markdown":
      case "copy-text":
      case "copy-link": {
        if (!msg) return;
        const text =
          id === "copy-markdown"
            ? messageToMarkdown(msg, t, lang)
            : id === "copy-text"
              ? messageToPlainText(msg, t, lang)
              : messageLink(msg);
        if (!text) {
          toast.push(t("rmNoMessageId"), "error");
          return;
        }
        void copyToClipboard(text).then((ok) => toast.push(ok ? t("rmCopied") : t("rmCopyFailed"), ok ? "success" : "error"));
        return;
      }
      case "export-eml":
      case "export-html": {
        if (!msg) return;
        const format = id === "export-eml" ? "eml" : "html";
        const name = `${safeFileName(msg.subject, t("noSubject"))}.${format}`;
        void (async () => {
          try {
            const dest = await api.pickSavePath(name);
            if (!dest) return;
            await api.exportMessage(msg.id, format, dest);
            toast.push(t("rmExported"), "success");
          } catch (e) {
            toast.push(`${t("rmExportFailed")}：${String(e)}`, "error");
          }
        })();
        return;
      }
      default:
        return;
    }
  };
  const runRef = useRef(runCommand);
  runRef.current = runCommand;
  useEffect(() => {
    const onCmd = (e: Event) => runRef.current((e as CustomEvent<string>).detail);
    window.addEventListener(READER_CMD_EVENT, onCmd);
    return () => window.removeEventListener(READER_CMD_EVENT, onCmd);
  }, []);

  if (!summary) {
    return (
      <section className="reader-pane reader-empty">
        {/* 未选邮件时顶部也是一条可拖动的工具栏空条（round2 第 26 节） */}
        <header className="reader-toolbar r2-tb reader-empty-bar drag-host"><div className="drag-strip" data-tauri-drag-region aria-hidden="true" /></header>
        <div className="empty-art big" aria-hidden="true">
          <Icon name="mail" size={44} strokeWidth={1.2} />
        </div>
        <div className="empty-title">{t("selectMessage")}</div>
        <div className="empty-hint">{t("selectMessageHint")}</div>
      </section>
    );
  }

  const toggle = (id: string) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });


  return (
    <section className="reader-pane" aria-label="reader">
      <header className="reader-toolbar r2-tb drag-host">
        <div className="drag-strip" data-tauri-drag-region aria-hidden="true" />
        {/* 左侧白色胶囊：关闭阅读 ｜ 归档 */}
        <div className="tb-group r2-tbgroup tb-capsule">
          <TbBtn icon="x" label={t("toolCloseReader")} onClick={actions.close} />
          <span className="tb-sep" aria-hidden="true" />
          <TbBtn icon="check" label={t("toolArchive")} kbd="E" onClick={actions.archive} />
        </div>
        {/* 右侧纯线性图标，无底色无边框；「⋯」紧跟最后一个图标 */}
        <div className="tb-icons">
          <TbBtn icon="trash" label={t("toolTrash")} kbd="#" onClick={actions.trash} />
          <TbBtn icon="reply" label={t("toolQuickReply")} onClick={() => actions.reply(false)} />
          <TbBtn
            icon="circle"
            label={summary.seen ? t("toolMarkUnread") : t("toolMarkRead")}
            kbd="U"
            onClick={actions.toggleRead}
          />
          <TbBtn
            icon="pin"
            label={summary.pinned ? t("toolUnpin") : t("toolPin")}
            kbd="P"
            active={summary.pinned}
            onClick={actions.togglePin}
          />
          <TbBtn icon="userBlock" label={t("toolBlock")} kbd="!" onClick={() => actions.block()} />
          {(folderOfSummary?.role === "junk" || folderOfSummary?.role === "trash") && inboxOfAccount ? (
            <TbBtn
              icon="inbox"
              label={folderOfSummary.role === "junk" ? t("toolNotSpam") : t("toolBackToInbox")}
              onClick={() => actions.moveTo(inboxOfAccount.id)}
            />
          ) : null}
          {folderOfSummary?.role !== "junk" && <SpamBtn label={t("toolSpam")} question={t("spamConfirmQ")} okLabel={t("spamConfirmOk")} cancelLabel={t("cancel")} onConfirm={actions.spam} />}
          <ReaderMoreMenu
            summary={summary}
            folders={folders}
            inSent={folderOfSummary?.role === "sent" || (!!latest && accounts.some((a) => a.email.toLowerCase() === latest.from.email.toLowerCase()))}
            hasMessageId={!!latest?.messageIdHeader}
            senderEmail={(latest?.from ?? summary.from).email}
            senderDomain={((latest?.from ?? summary.from).email.split("@")[1] ?? "").toLowerCase()}
            run={runCommand}
            onOpenPalette={() => window.dispatchEvent(new Event(PALETTE_EVENT))}
          />
        </div>
        <span className="grow" />
        {acc && <span className="acc-tag" {...tipAttrs(acc.email)}><span className="acc-dot" style={{ background: acc.color }} />{acc.email}</span>}
        {summary.snoozeUntil && (
          <button className="snoozed-tag" onClick={actions.unsnooze} {...tipAttrs(t("unsnooze"))}>
            <Icon name="clock" size={12} /> {formatDateTime(summary.snoozeUntil, lang)}
          </button>
        )}
        {folderOfSummary?.role === "drafts" && <span className="draft-tag">{t("draftLabel")}</span>}
      </header>

      <div className="reader-scroll">
        <div className="reader-head">
          <h1 className="reader-subject">{subject}</h1>
          <div className="reader-sub">
            {thread && thread.length > 1 ? t("messageCount", { n: thread.length }) : null}
          </div>
        </div>

        {loading && !thread && (
          <div className="reader-loading" aria-busy="true">
            <div className="skel-line w40" />
            <div className="skel-line w90" />
            <div className="skel-line w75" />
            <div className="skel-line w90 faint" />
            <div className="skel-line w60 faint" />
            <div className="reader-loading-text">{t("loadingMessage")}</div>
          </div>
        )}

        {error && !loading && (
          <div className="inline-error" role="alert">
            <Icon name="alert" size={16} />
            <span>
              {t("messageLoadFailed")}：{error}
            </span>
            <button className="btn small" onClick={onRetry}>
              {t("retry")}
            </button>
          </div>
        )}

        {thread?.map((m, idx) => {
          // 草稿：显示成卡片，不参与「最新一封」的判断
          if (draftFolderIds.has(m.folderId)) {
            return (
              <DraftCard
                key={m.id}
                m={m}
                onEdit={() => actions.editDraft(m)}
                onSend={() => actions.sendDraft(m)}
                onDelete={() => actions.deleteDraft(m)}
              />
            );
          }
          const isLatest = idx === lastReplyIdx;
          const open = expanded.has(m.id) || isLatest;
          return (
            <MessageCard
              key={m.id}
              m={m}
              open={open}
              isLatest={isLatest}
              lang={lang}
              dark={dark}
              accountEmail={accounts.find((a) => a.id === m.accountId)?.email}
              mine={accounts.some((a) => a.email.toLowerCase() === m.from.email.toLowerCase())}
              onToggle={() => toggle(m.id)}
              remoteHtml={remoteHtml[m.id]}
              actions={actions}
            />
          );
        })}
      </div>

      {draftPane}
      {!draftPane && quickCtl.open && (
        <QuickReply
          key={quickCtl.open.key}
          seed={quickCtl.open.seed}
          accounts={accounts}
          handle={quickCtl.handle}
          onClose={quickCtl.close}
          onSend={quickCtl.send}
          onPopOut={quickCtl.popOut}
          initialFull={quickCtl.expanded}
        />
      )}
    </section>
  );
}

/** 「标为垃圾邮件」：点一下先弹一个小确认，防止误点（第 44 节） */
function SpamBtn(props: { label: string; question: string; okLabel: string; cancelLabel: string; onConfirm: () => void }) {
  const [at, setAt] = useState<{ top: number; right: number } | null>(null);
  const okRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!at) return;
    okRef.current?.focus();
    const close = () => setAt(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") { e.stopPropagation(); close(); }
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", close);
    };
  }, [at]);
  return (
    <>
      <button
        className="tb-btn"
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          setAt(at ? null : { top: r.bottom + 6, right: Math.max(8, window.innerWidth - r.right - 60) });
        }}
        {...tipAttrs(props.label)}
      >
        <Icon name="shieldAlert" size={16} />
      </button>
      {at &&
        createPortal(
          <>
            <div className="spam-confirm-mask" onMouseDown={() => setAt(null)} />
            <div className="spam-confirm" style={{ top: at.top, right: at.right }} role="dialog">
              <div className="spam-confirm-q">{props.question}</div>
              <div className="spam-confirm-actions">
                <button className="btn small" onClick={() => setAt(null)}>{props.cancelLabel}</button>
                <button
                  ref={okRef}
                  className="btn small primary"
                  onClick={() => {
                    setAt(null);
                    props.onConfirm();
                  }}
                >
                  {props.okLabel}
                </button>
              </div>
            </div>
          </>,
          document.body,
        )}
    </>
  );
}

function TbBtn(props: { icon: IconName; label: string; kbd?: string; active?: boolean; onClick: (e: MouseEvent<HTMLButtonElement>) => void }) {
  return (
    <button className={`tb-btn${props.active ? " on" : ""}`} onClick={props.onClick} {...tipAttrs(props.label, props.kbd)}>
      <Icon name={props.icon} size={16} />
    </button>
  );
}

interface CardProps {
  m: MessageDetail;
  open: boolean;
  isLatest: boolean;
  dark?: boolean;
  lang: import("../i18n").Lang;
  accountEmail?: string;
  /** 自己发出的邮件（发件人是自己的某个账号）：底部多一个「再次编辑」 */
  mine?: boolean;
  onToggle: () => void;
  remoteHtml?: string;
  actions: ReaderActions;
}

/** 收件人行：自己的地址显示「我 / Me」（本地化），其余显示名字或地址 */
function recipientLine(list: Address[], accountEmail: string | undefined, meLabel: string): string {
  const me = accountEmail?.toLowerCase();
  return list.map((a) => (me && a.email.toLowerCase() === me ? meLabel : addressLabel(a))).join(", ");
}

function MessageCard({ m, open, isLatest, lang, accountEmail, mine, onToggle, remoteHtml, actions, dark }: CardProps) {
  const { t } = useT();
  const [details, setDetails] = useState(false);
  const from = addressLabel(m.from);
  const html = remoteHtml ?? m.html;
  const bodyHtml = useMemo(() => html ?? "", [html]);
  // 纯文本邮件里写的是 Markdown：默认按 Markdown 渲染，可切回原文
  // 纯文本邮件（后端会把纯文本包成 <div>…<br>…</div> 再给过来）：可切换按 Markdown 显示；
  // 内容看起来是 Markdown 时默认就按 Markdown 显示，用户手动切过就以用户的为准
  const plainText = useMemo(() => !!m.text?.trim() && isPlainHtml(bodyHtml), [bodyHtml, m.text]);
  const autoMd = useMemo(() => plainText && looksLikeMarkdown(m.text ?? ""), [plainText, m.text]);
  const [mdChoice, setMdChoice] = useState<boolean | null>(null);
  const showMd = plainText && (mdChoice ?? autoMd);
  const mdHtml = useMemo(() => (showMd ? markdownToHtml(m.text ?? "") : ""), [showMd, m.text]);
  const isMe = accountEmail && m.from.email.toLowerCase() === accountEmail.toLowerCase();

  if (!open) {
    return (
      <article className="msg-card collapsed" onClick={onToggle}>
        <div className="avatar small" style={{ background: avatarColor(m.from.email) }}>{initials(from)}</div>
        <div className="collapsed-main">
          <span className="collapsed-from">{from}</span>
          <span className="collapsed-snippet">{cleanSnippet(m.snippet)}</span>
        </div>
        <span className="collapsed-time">{formatDateTime(m.date, lang)}</span>
      </article>
    );
  }

  return (
    <article className={`msg-card${isLatest ? " latest" : ""}`}>
      <header className="card-head">
        <div className="avatar" style={{ background: avatarColor(m.from.email) }}>{initials(from)}</div>
        <div className="card-who">
          <div className="card-from">
            <span className="from-name">{isMe ? t("me") : from}</span>
            {m.from.name && <span className="from-email">&lt;{m.from.email}&gt;</span>}
          </div>
          <button className="card-recip" onClick={() => setDetails((v) => !v)}>
            <span className="recip-prefix">{t("toPrefix")}</span>
            <span className="recip-name">{recipientLine(m.to, accountEmail, t("me")) || "—"}</span>
            <Icon name={details ? "chevronDown" : "chevronRight"} size={11} />
          </button>
          {details && (
            <div className="card-details">
              {m.cc.length > 0 && <div><b>{t("cc")}</b> {addressList(m.cc)}</div>}
              {m.bcc.length > 0 && <div><b>{t("bcc")}</b> {addressList(m.bcc)}</div>}
              {m.replyTo.length > 0 && <div><b>{t("replyTo")}</b> {addressList(m.replyTo)}</div>}
              <div><b>{t("from")}</b> {m.from.email}</div>
            </div>
          )}
        </div>
        <div className="card-meta">
          <time className="card-date" title={formatFullDate(m.date, lang)}>{formatDateTime(m.date, lang)}</time>
          {plainText && (
            <button className="md-toggle" onClick={() => setMdChoice(!showMd)}>
              {showMd ? t("mdShowSource") : t("mdShowRendered")}
            </button>
          )}
        </div>
        {!isLatest && (
          <button className="icon-btn ghost" onClick={onToggle} {...tipAttrs(t("collapseCard"))}>
            <Icon name="chevronDown" size={14} style={{ transform: "rotate(180deg)" }} />
          </button>
        )}
      </header>

      {m.hasRemoteImages && !remoteHtml && (
        <div className="remote-bar" role="status">
          <Icon name="image" size={15} />
          <span>{t("remoteImagesBlocked")}</span>
          <span className="grow" />
          <button className="link-btn" onClick={() => actions.loadRemote(m.id)}>
            {t("showImages")}
          </button>
          <button className="link-btn muted" onClick={() => actions.alwaysLoadRemote(m.id)}>
            {t("alwaysShowImages")}
          </button>
        </div>
      )}

      <div className="card-body">
        {showMd ? (
          <HtmlFrame html={mdHtml} onLink={actions.openLink} dark={dark} />
        ) : bodyHtml ? (
          <HtmlFrame html={bodyHtml} onLink={actions.openLink} dark={dark} />
        ) : (
          <div className="plain-body">{m.text ? m.text : <span className="faint">{t("noContent")}</span>}</div>
        )}
      </div>

      {isLatest && (
        <div className="card-replybar">
          <button className="qr-pill" onClick={() => actions.reply(false)} {...tipAttrs(t("toolReply"), "R")}>
            <Icon name="reply" size={14} />
            {t("toolReply")}
          </button>
          <button className="qr-pill" onClick={() => actions.reply(true)} {...tipAttrs(t("toolReplyAll"), "A")}>
            <Icon name="replyAll" size={14} />
            {t("toolReplyAll")}
          </button>
          <button className="qr-pill" onClick={() => actions.forward()} {...tipAttrs(t("toolForward"), "F")}>
            <Icon name="forward" size={14} />
            {t("toolForward")}
          </button>
          {mine && (
            // 再次编辑：带上原收件人、主题、正文和附件打开写信窗口，改完重新发出
            <button className="qr-pill" onClick={() => actions.resend()} {...tipAttrs(t("rmResendHint"))}>
              <Icon name="compose" size={14} />
              {t("rmResend")}
            </button>
          )}
        </div>
      )}

      {m.attachments.length > 0 && (
        <div className="attachments">
          <div className="att-title">
            <Icon name="paperclip" size={13} /> {t("attachments")} · {m.attachments.length}
          </div>
          <div className="att-grid">
            {m.attachments.map((att) => (
              <div className="att" key={att.id}>
                <div className="att-ico">{att.filename.split(".").pop()?.slice(0, 4).toUpperCase()}</div>
                <div className="att-info">
                  <div className="att-name" title={att.filename}>{att.filename}</div>
                  <div className="att-size">{formatSize(att.size)}</div>
                </div>
                <div className="att-actions">
                  <button className="link-btn" onClick={() => actions.openAttachment(m.id, att)}>
                    {t("open")}
                  </button>
                  <button className="link-btn muted" onClick={() => actions.saveAttachment(m.id, att)}>
                    {t("saveAs")}
                  </button>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}
    </article>
  );
}
