// 阅读区工具栏最右侧「⋯ 更多」（round2 第 15 节）：分组菜单 + 二级菜单。
// 菜单项只负责发出命令 id，实际动作由 Reader 的 runCommand 统一执行（阅读区 + 命令面板共用）。
import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useT } from "../context";
import { folderDisplayName } from "../utils";
import { useExclusivePopup } from "../popups";
import type { Folder, MessageSummary } from "../types";
import { Icon, type IconName } from "./Icon";
import { tipAttrs } from "./Tooltip";
import "../styles/reader-more.css";
import { keysLabel } from "../platform";

type SubId = "block" | "move" | "print" | "copy" | "export";

interface Props {
  summary: MessageSummary;
  folders: Folder[];
  /** 当前文件夹是「已发送」：转发位置换成「重新发送」 */
  inSent: boolean;
  /** 阅读区最新一封是否有 Message-ID（无则「复制邮件链接」置灰） */
  hasMessageId: boolean;
  /** 发件人域名，如 yy.com（用于「拉黑整个域名 @yy.com」） */
  senderDomain: string;
  senderEmail: string;
  run: (id: string) => void;
  onOpenPalette: () => void;
}

export function ReaderMoreMenu({
  summary,
  folders,
  inSent,
  hasMessageId,
  senderDomain,
  senderEmail,
  run,
  onOpenPalette,
}: Props) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const [sub, setSub] = useState<SubId | null>(null);
  const [query, setQuery] = useState("");
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const btnRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState({ top: 0, right: 0 });
  const close = () => {
    setOpen(false);
    setSub(null);
    setQuery("");
  };
  useExclusivePopup(open, close);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: Event) => {
      const n = e.target as Node;
      if (!wrapRef.current?.contains(n) && !menuRef.current?.contains(n))
        close();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      document.removeEventListener("keydown", onKey);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const targets = folders.filter(
    (f) => f.accountId === summary.accountId && f.id !== summary.folderId,
  );
  const q = query.trim().toLowerCase();
  const shown = q
    ? targets.filter((f) => folderDisplayName(f, t).toLowerCase().includes(q))
    : targets;

  const pick = (id: string) => {
    close();
    run(id);
  };

  return (
    <div className="rm-wrap" ref={wrapRef}>
      <button
        className={`tb-btn tb-more rm-trigger${open ? " on" : ""}`}
        ref={btnRef}
        onClick={() => {
          if (!open && btnRef.current) {
            const r = btnRef.current.getBoundingClientRect();
            setPos({ top: r.bottom + 6, right: window.innerWidth - r.right });
          }
          if (open) close();
          else setOpen(true);
        }}
        aria-haspopup="menu"
        aria-expanded={open}
        {...tipAttrs(t("moreActions"))}
      >
        <Icon name="more" size={16} />
      </button>
      {/* 菜单挂到 body 上：放在工具栏里会被阅读区裁掉，往左弹出的「移动」等二级菜单左半截看不见 */}
      {open &&
        createPortal(
          <div
            className="rm-menu"
            role="menu"
            ref={menuRef}
            style={{ top: pos.top, right: pos.right }}
          >
            <Item
              icon="reply"
              label={t("toolReply")}
              onClick={() => pick("reply")}
            />
            <Item
              icon="replyAll"
              label={t("toolReplyAll")}
              onClick={() => pick("reply-all")}
            />
            {inSent ? (
              <Item
                icon="send"
                label={t("rmResend")}
                onClick={() => pick("resend")}
              />
            ) : (
              <Item
                icon="forward"
                label={t("toolForward")}
                onClick={() => pick("forward")}
              />
            )}
            <Item
              icon="clock"
              label={t("toolSnooze")}
              onClick={() => pick("snooze")}
            />
            <Sep />

            <SubGroup
              id="block"
              sub={sub}
              setSub={setSub}
              icon="block"
              label={t("rmBlock")}
              wide
            >
              <SubItem
                label={t("rmBlockAddress", { addr: senderEmail })}
                onClick={() => pick("block-address")}
              />
              {senderDomain && (
                <SubItem
                  label={t("rmBlockDomain", { domain: `@${senderDomain}` })}
                  onClick={() => pick("block-domain")}
                />
              )}
            </SubGroup>
            <SubGroup
              id="move"
              sub={sub}
              setSub={setSub}
              icon="folder"
              label={t("rmMove")}
              wide
            >
              <div className="rm-search">
                <Icon name="search" size={13} />
                <input
                  value={query}
                  autoFocus
                  placeholder={t("rmMoveSearch")}
                  aria-label={t("rmMoveSearch")}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && shown[0])
                      pick(`move:${shown[0].id}`);
                  }}
                />
              </div>
              {shown.length === 0 && (
                <div className="rm-empty">{t("rmNoFolderMatch")}</div>
              )}
              <div className="rm-scroll">
                {shown.map((f) => (
                  <SubItem
                    key={f.id}
                    label={folderDisplayName(f, t)}
                    onClick={() => pick(`move:${f.id}`)}
                  />
                ))}
              </div>
            </SubGroup>
            <Item
              icon="funnel"
              label={t("ruleCreate")}
              onClick={() => pick("create-rule")}
            />
            <Item
              icon="shieldAlert"
              label={t("rmSpam")}
              onClick={() => pick("spam")}
            />
            <Sep />

            <SubGroup
              id="print"
              sub={sub}
              setSub={setSub}
              icon="print"
              label={t("rmPrintDo")}
            >
              <SubItem
                label={t("rmPrintDo")}
                kbd="⌘P"
                onClick={() => pick("print")}
              />
              <SubItem
                label={t("rmPrintPdf")}
                onClick={() => pick("export-pdf")}
              />
            </SubGroup>
            <SubGroup
              id="copy"
              sub={sub}
              setSub={setSub}
              icon="copy"
              label={t("rmCopyAs")}
            >
              <SubItem
                label={t("rmCopyMarkdown")}
                onClick={() => pick("copy-markdown")}
              />
              <SubItem
                label={t("rmCopyText")}
                onClick={() => pick("copy-text")}
              />
              <SubItem
                label={t("rmCopyLink")}
                disabled={!hasMessageId}
                tip={hasMessageId ? undefined : t("rmNoMessageId")}
                onClick={() => pick("copy-link")}
              />
            </SubGroup>
            <Sep />

            <SubGroup
              id="export"
              sub={sub}
              setSub={setSub}
              icon="upload"
              label={t("rmExportTo")}
            >
              <SubItem
                label={t("rmExportEml")}
                onClick={() => pick("export-eml")}
              />
              <SubItem
                label={t("rmPrintPdf")}
                onClick={() => pick("export-pdf")}
              />
              <SubItem
                label={t("rmExportHtml")}
                onClick={() => pick("export-html")}
              />
            </SubGroup>
            <Sep />

            <Item
              icon="list"
              label={t("rmAllActions")}
              onClick={() => {
                close();
                onOpenPalette();
              }}
            />
          </div>,
          document.body,
        )}
    </div>
  );
}

function Item({
  icon,
  label,
  onClick,
}: {
  icon: IconName;
  label: string;
  onClick: () => void;
}) {
  return (
    <button role="menuitem" className="rm-item" onClick={onClick}>
      <span className="rm-ico">
        <Icon name={icon} size={16} />
      </span>
      <span className="rm-label">{label}</span>
    </button>
  );
}

function Sep() {
  return <div className="rm-sep" role="separator" />;
}

function SubGroup({
  id,
  sub,
  setSub,
  icon,
  label,
  wide,
  children,
}: {
  id: SubId;
  sub: SubId | null;
  setSub: (v: SubId | null | ((cur: SubId | null) => SubId | null)) => void;
  icon: IconName;
  label: string;
  wide?: boolean;
  children: ReactNode;
}) {
  const open = sub === id;
  // 鼠标从主菜单移到子菜单要穿过一条缝，离开后稍等再收起，免得子菜单还没点到就没了
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (
    <div
      className="rm-group"
      onMouseEnter={() => window.clearTimeout(timer.current)}
      onMouseLeave={() => {
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(
          () => setSub((cur) => (cur === id ? null : cur)),
          500,
        );
      }}
    >
      <button
        role="menuitem"
        className={`rm-item${open ? " on" : ""}`}
        aria-haspopup="menu"
        aria-expanded={open}
        onMouseEnter={() => setSub(id)}
        onClick={() => setSub(id)}
      >
        <span className="rm-ico">
          <Icon name={icon} size={16} />
        </span>
        <span className="rm-label">{label}</span>
        <Icon name="chevronRight" size={12} className="rm-chev" />
      </button>
      {open && (
        <div className={`rm-sub${wide ? " wide" : ""}`} role="menu">
          {children}
        </div>
      )}
    </div>
  );
}

function SubItem({
  label,
  kbd,
  disabled,
  tip,
  onClick,
}: {
  label: string;
  kbd?: string;
  disabled?: boolean;
  tip?: string;
  onClick: () => void;
}) {
  return (
    <button
      role="menuitem"
      className="rm-subitem"
      disabled={disabled}
      onClick={onClick}
      {...(tip ? tipAttrs(tip) : {})}
    >
      <span className="rm-label">{label}</span>
      {kbd && <kbd>{keysLabel(kbd)}</kbd>}
    </button>
  );
}
