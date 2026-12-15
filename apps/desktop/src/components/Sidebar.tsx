import { useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useExclusivePopup } from "../popups";
import { hiddenFolderKey, type Account, type Folder, type FolderRole, type MailboxRef, type NavItemKey } from "../types";
import { useT } from "../context";
import { IS_WIN } from "../platform";
import { Icon, type IconName } from "./Icon";
import { NewFolderDialog } from "./NewFolderDialog";
import { DeleteFolderDialog } from "./DeleteFolderDialog";
import { tipAttrs } from "./Tooltip";

export function mailboxKey(m: MailboxRef): string {
  switch (m.kind) {
    case "role":
      return `role:${m.role}:${m.accountId ?? "*"}`;
    case "pinned":
      return `pinned:${m.accountId ?? "*"}`;
    case "folder":
      return `folder:${m.folderId}`;
    default:
      return m.kind;
  }
}

export function sameMailbox(a: MailboxRef, b: MailboxRef) {
  return mailboxKey(a) === mailboxKey(b);
}

const STATE_KEY = "100mail.sidebar.v3";

interface SidebarState {
  /** 折叠状态（键：inbox / pinned / drafts / sent / archive / more）。「更多」默认收起 */
  collapsed: Record<string, boolean>;
}

function loadState(): SidebarState {
  try {
    const v = JSON.parse(localStorage.getItem(STATE_KEY) ?? "null");
    if (v && typeof v.collapsed === "object") return v;
  } catch {
    /* ignore */
  }
  return { collapsed: { more: true } };
}

interface Props {
  accounts: Account[];
  folders: Folder[];
  mailbox: MailboxRef;
  counts: { unread: number; snoozed: number; scheduled: number };
  onSelect: (m: MailboxRef) => void;
  onSettings: () => void;
  onSync: () => void;
  /** 右键「立即收取」：指定账号，不传 = 全部账号 */
  onSyncAccount: (accountId?: string) => void;
  /** 通讯录是否打开（打开时其它项不高亮） */
  contactsActive?: boolean;
  /** 侧栏底部的提示卡片（新版本提醒） */
  notice?: ReactNode;
  onContacts?: () => void;
  onHide: () => void;
  /** 收起状态：整块隐藏（display none），由 App 记住 */
  hidden: boolean;
  syncing: boolean;
  dark: boolean;
  onToggleTheme: () => void;
  /** 侧栏里隐藏的固定项 */
  hiddenNav?: string[];
  /** 右键「在侧栏隐藏」 */
  onHideNav?: (key: string, name: string) => void;
  /** 「更多」右键「显示隐藏的项目」：全部恢复显示 */
  onShowHidden?: () => void;
  /** 删除了自建文件夹 */
  onFolderDeleted?: (f: Folder) => void;
}

type CatKey = "inbox" | "pinned" | "drafts" | "sent" | "archive";

export function Sidebar(props: Props) {
  const { t } = useT();
  const { accounts, folders, counts, onSelect } = props;
  // 通讯录打开时，邮箱类的项都不高亮（kind 不会和任何真实邮箱相同）
  const mailbox: MailboxRef = props.contactsActive ? ({ kind: "contacts" } as unknown as MailboxRef) : props.mailbox;
  const [state, setState] = useState<SidebarState>(loadState);
  // 只有一个账号时，类别下不展开账号子项，也不显示折叠箭头
  const multi = accounts.length > 1;
  // 右键菜单：账号行 = 收取该账号；其它位置 = 收取全部账号
  const [ctx, setCtx] = useState<{ x: number; y: number; accountId?: string; nav?: { key: string; name: string }; folder?: Folder; moreHead?: boolean } | null>(null);
  const [delFolder, setDelFolder] = useState<Folder | null>(null);
  /** 自建文件夹的右键菜单：多一项「删除文件夹…」，新建也建在同一个账号下 */
  const folderCtx = (f: Folder) => (e: ReactMouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setCtx({ x: e.clientX, y: e.clientY, accountId: f.accountId, folder: f, nav: { key: hiddenFolderKey(f.id), name: f.name } });
  };
  const hidden = new Set(props.hiddenNav ?? []);
  const shown = (k: NavItemKey) => !hidden.has(k);
  // 还在的隐藏项数（已删除的文件夹不算）
  const hiddenCount = [...hidden].filter((k) => !k.startsWith("folder:") || folders.some((f) => hiddenFolderKey(f.id) === k)).length;
  /** 固定项的右键菜单：多一项「在侧栏隐藏」 */
  const navCtx = (key: NavItemKey, name: string) =>
    props.onHideNav
      ? (e: ReactMouseEvent) => {
          e.preventDefault();
          e.stopPropagation();
          setCtx({ x: e.clientX, y: e.clientY, nav: { key, name } });
        }
      : undefined;
  // 新建文件夹弹窗：undefined = 关闭；"" = 打开、未指定账号（多账号时在弹窗里选）
  const [newFolderFor, setNewFolderFor] = useState<string | undefined>(undefined);
  const openCtx = (e: ReactMouseEvent, accountId?: string) => {
    e.preventDefault();
    e.stopPropagation();
    setCtx({ x: e.clientX, y: e.clientY, accountId });
  };

  // 第 33 节：刷新图标 1.6 秒一圈（原 0.9 秒太快）；同步结束时把当前这一圈转完再停，避免转半圈突然卡住
  const SPIN_MS = 1600;
  const [spinning, setSpinning] = useState(props.syncing);
  const spinStart = useRef(0);
  useEffect(() => {
    if (props.syncing) {
      if (!spinning) spinStart.current = Date.now();
      setSpinning(true);
      return;
    }
    if (!spinning) return;
    const elapsed = Date.now() - spinStart.current;
    const timer = window.setTimeout(() => setSpinning(false), SPIN_MS - (elapsed % SPIN_MS));
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.syncing]);

  const isCollapsed = (key: string) => !!state.collapsed[key];
  const toggle = (key: string) => {
    setState((prev) => {
      const next = { collapsed: { ...prev.collapsed, [key]: !prev.collapsed[key] } };
      localStorage.setItem(STATE_KEY, JSON.stringify(next));
      return next;
    });
  };

  const foldersOf = (accountId: string) => folders.filter((f) => f.accountId === accountId);
  const roleFolder = (accountId: string, role: FolderRole) => {
    const list = foldersOf(accountId);
    if (role === "archive") return list.find((f) => f.role === "archive") ?? list.find((f) => f.role === "all");
    return list.find((f) => f.role === role);
  };

  const cats = useMemo<{ key: CatKey; label: string; icon: IconName; m: MailboxRef; child: (acc: Account) => MailboxRef | null }[]>(
    () => [
      {
        key: "inbox",
        label: t("unified"),
        icon: "inbox",
        m: { kind: "role", role: "inbox" },
        child: (acc) => (roleFolder(acc.id, "inbox") ? { kind: "role", role: "inbox", accountId: acc.id } : null),
      },
      {
        key: "pinned",
        label: t("pinned"),
        icon: "pin",
        m: { kind: "pinned" },
        child: (acc) => ({ kind: "pinned", accountId: acc.id }),
      },
      {
        key: "drafts",
        label: t("drafts"),
        icon: "draft",
        m: { kind: "role", role: "drafts" },
        child: (acc) => (roleFolder(acc.id, "drafts") ? { kind: "role", role: "drafts", accountId: acc.id } : null),
      },
      {
        key: "sent",
        label: t("sent"),
        icon: "send",
        m: { kind: "role", role: "sent" },
        child: (acc) => (roleFolder(acc.id, "sent") ? { kind: "role", role: "sent", accountId: acc.id } : null),
      },
      {
        key: "archive",
        label: t("archive"),
        icon: "check",
        m: { kind: "role", role: "archive" },
        child: (acc) => (roleFolder(acc.id, "archive") ? { kind: "role", role: "archive", accountId: acc.id } : null),
      },
    ],
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [folders, t],
  );

  // 侧栏里隐藏的文件夹不显示（设置 → 通用 → 侧栏 里可以重新显示）
  const others = folders.filter((f) => f.role === "other" && !hidden.has(hiddenFolderKey(f.id)));
  const more = !isCollapsed("more");
  const moreUnread = others.reduce((n, f) => n + (f.unread || 0), 0);
  // 稍后提醒 / 定时发送有内容时直接显示在「更多」上方，没有就收进「更多」里
  const snoozedDirect = counts.snoozed > 0;
  const scheduledDirect = counts.scheduled > 0;
  const firstInitial = accounts[0] ? initialOf(accounts[0].displayName || accounts[0].email) : "";

  const renderCat = (cat: (typeof cats)[number]) => {
          // 「收件箱」类别只用来展开各账号的收件箱；只有一个账号时与「所有收件箱」重复，不显示
          const isInbox = cat.key === "inbox";
          if (isInbox && !multi) return null;
          const collapsed = multi && isCollapsed(cat.key);
          const headActive = !isInbox && sameMailbox(mailbox, cat.m);
          return (
            <section className={`cat-group${collapsed ? " collapsed" : ""}${isInbox ? " inbox-cat" : ""}`} key={cat.key}>
              <div className={`nav-row cat-head${headActive ? " active" : ""}`}>
                {multi ? (
                  <button className="chev-btn" onClick={() => toggle(cat.key)} aria-expanded={!collapsed} aria-label={collapsed ? t("expand") : t("collapse")}>
                    <Icon name={collapsed ? "chevronRight" : "chevronDown"} size={12} />
                  </button>
                ) : (
                  <span className="chev-slot" aria-hidden="true" />
                )}
                <button
                  className="cat-label"
                  onClick={() => {
                    // 点类别文字：收起状态先展开；已选中的类别再点一次则收起/展开（箭头也能单独切换）
                    if (isInbox) {
                      // 收件箱类别：只展开/收起账号列表，聚合视图在上面的「所有收件箱」
                      toggle(cat.key);
                      return;
                    }
                    if (multi && (headActive || collapsed)) toggle(cat.key);
                    if (!headActive) onSelect(cat.m);
                  }}
                  aria-current={headActive ? "page" : undefined}
                  aria-expanded={multi ? !collapsed : undefined}
                >
                  <Icon name={cat.icon} size={16} />
                  <span className="nav-label">{cat.label}</span>
                </button>
              </div>
              {multi &&
                !collapsed &&
                accounts.map((acc) => {
                  const m = cat.child(acc);
                  if (!m) return null;
                  const n = cat.key === "inbox" ? (roleFolder(acc.id, "inbox")?.unread ?? 0) : 0;
                  return (
                    <NavRow
                      key={`${cat.key}-${acc.id}`}
                      child
                      active={sameMailbox(mailbox, m)}
                      dot={acc.color}
                      initial={initialOf(acc.displayName || acc.email)}
                      label={acc.email}
                      {...tipAttrs(acc.email)}
                      count={n || undefined}
                      onClick={() => onSelect(m)}
                      onContextMenu={(e) => openCtx(e, acc.id)}
                    />
                  );
                })}
            </section>
          );
  };

  return (
    <aside className="sidebar" aria-label="sidebar" hidden={props.hidden} onContextMenu={(e) => openCtx(e)}>
      {ctx && (
        <SideMenu
          x={ctx.x}
          y={ctx.y}
          label={ctx.accountId ? t("fetchNowAccount") : t("fetchNowAll")}
          onFetch={() => props.onSyncAccount(ctx.accountId)}
          onSettings={props.onSettings}
          onNewFolder={accounts.length ? () => setNewFolderFor(ctx.accountId ?? (multi ? "" : accounts[0].id)) : undefined}
          hideLabel={ctx.nav ? `${t("hideFromSidebar")}「${ctx.nav.name}」` : undefined}
          onHideItem={ctx.nav && props.onHideNav ? () => props.onHideNav!(ctx.nav!.key, ctx.nav!.name) : undefined}
          onDeleteFolder={ctx.folder ? () => setDelFolder(ctx.folder!) : undefined}
          showHiddenLabel={t("showHiddenItems", { n: hiddenCount })}
          onShowHidden={ctx.moreHead && props.onShowHidden ? props.onShowHidden : undefined}
          showHiddenDisabled={hiddenCount === 0}
          onClose={() => setCtx(null)}
        />
      )}
      {delFolder && (
        <DeleteFolderDialog folder={delFolder} onDone={() => props.onFolderDeleted?.(delFolder)} onClose={() => setDelFolder(null)} />
      )}
      {newFolderFor !== undefined && (
        <NewFolderDialog
          accounts={accounts}
          accountId={newFolderFor || undefined}
          onDone={(f) => {
            // 新文件夹出现在「更多」里：展开「更多」和对应账号分组，并打开它
            if (!more) toggle("more");
            if (multi && isCollapsed(`more:${f.accountId}`)) toggle(`more:${f.accountId}`);
            onSelect({ kind: "folder", folderId: f.id });
          }}
          onClose={() => setNewFolderFor(undefined)}
        />
      )}
      <div className="sidebar-top drag-host">
        <div className="drag-strip" data-tauri-drag-region aria-hidden="true" />
        {/* Windows 没有系统标题栏（LHZP-3613）：macOS 放交通灯的这块显示百邮图标和名字；点上去照样能拖动窗口 */}
        {IS_WIN && (
          <span className="win-brand">
            <img src="/logo.svg" alt="" width={20} height={20} />
            <span className="win-brand-name">{t("appName")}</span>
          </span>
        )}
        <span className="grow" />
        <button className="icon-btn side-ico" onClick={props.onSync} {...tipAttrs(t("syncNow"))}>
          <span className={spinning ? "sync-spin" : undefined} style={{ display: "inline-flex" }}>
            <Icon name="sync" size={16} />
          </span>
        </button>
        <button className="icon-btn side-ico" onClick={props.onHide} {...tipAttrs(t("hideSidebar"))}>
          <Icon name="sidebar" size={16} />
        </button>
      </div>

      <div className="sidebar-scroll">
        {/* 第 22 节：最上面单独一项「所有收件箱」——所有账号的收件箱聚合在一起（参考图「主屏」的位置） */}
        <div className="side-top-group">
          <NavRow
            active={sameMailbox(mailbox, { kind: "role", role: "inbox" })}
            icon="inbox"
            label={t("allInboxes")}
            count={counts.unread || undefined}
            onClick={() => onSelect({ kind: "role", role: "inbox" })}
          />
          {/* 第 34 节：「置顶」只保留一项（所有账号的置顶合在一起），放在所有收件箱下面，不再按邮箱分 */}
          <NavRow
            active={sameMailbox(mailbox, { kind: "pinned" })}
            icon="pin"
            label={t("pinned")}
            onClick={() => onSelect({ kind: "pinned" })}
          />
        </div>
        {cats.filter((c) => c.key !== "archive" && c.key !== "pinned").map((cat) => renderCat(cat))}

        <div className="sidebar-sub">{t("customFolders")}</div>
        {/* 第 23 节：「归档」放在「文件夹」下面（用户要求），仍可展开各账号 */}
        {cats.filter((c) => c.key === "archive").map((cat) => renderCat(cat))}
        {snoozedDirect && (
          <NavRow active={mailbox.kind === "snoozed"} icon="clock" label={t("snoozed")} count={counts.snoozed} onClick={() => onSelect({ kind: "snoozed" })} />
        )}
        {scheduledDirect && (
          <NavRow active={mailbox.kind === "scheduled"} icon="calendar" label={t("scheduled")} count={counts.scheduled} onClick={() => onSelect({ kind: "scheduled" })} />
        )}
        <button
          className="nav-row more-head"
          onClick={() => toggle("more")}
          aria-expanded={more}
          onContextMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
            setCtx({ x: e.clientX, y: e.clientY, moreHead: true });
          }}
        >
          <Icon name="more" size={16} />
          <span className="nav-label">{t("moreFolders")}</span>
          {/* 收起时显示里面自建文件夹的未读总数（不含废纸篓、垃圾邮件和隐藏的文件夹）；展开后各文件夹自己显示 */}
          {!more && moreUnread > 0 && <span className="nav-count">{moreUnread}</span>}
        </button>
        {more && (
          <>
            {!snoozedDirect && shown("snoozed") && (
              <NavRow sub active={mailbox.kind === "snoozed"} icon="clock" label={t("snoozed")} onClick={() => onSelect({ kind: "snoozed" })} onContextMenu={navCtx("snoozed", t("snoozed"))} />
            )}
            {shown("flagged") && (
              <NavRow sub active={mailbox.kind === "flagged"} icon="star" label={t("flagged")} onClick={() => onSelect({ kind: "flagged" })} onContextMenu={navCtx("flagged", t("flagged"))} />
            )}
            {!scheduledDirect && shown("scheduled") && (
              <NavRow sub active={mailbox.kind === "scheduled"} icon="calendar" label={t("scheduled")} onClick={() => onSelect({ kind: "scheduled" })} onContextMenu={navCtx("scheduled", t("scheduled"))} />
            )}
            {shown("trash") && (
              <NavRow sub active={sameMailbox(mailbox, { kind: "role", role: "trash" })} icon="trash" label={t("trash")} onClick={() => onSelect({ kind: "role", role: "trash" })} onContextMenu={navCtx("trash", t("trash"))} />
            )}
            {shown("junk") && (
              <NavRow sub active={sameMailbox(mailbox, { kind: "role", role: "junk" })} icon="junk" label={t("junk")} onClick={() => onSelect({ kind: "role", role: "junk" })} onContextMenu={navCtx("junk", t("junk"))} />
            )}
            {props.onContacts && shown("contacts") && (
              <NavRow sub active={!!props.contactsActive} icon="user" label={t("contacts")} onClick={props.onContacts} onContextMenu={navCtx("contacts", t("contacts"))} />
            )}
            {/* 第 43 节第 4 条：多账号时自定义文件夹按账号分组（可折叠小标题 = 账号圆点 + 邮箱）；单账号不显示标题，平铺 */}
            {multi
              ? accounts.map((acc) => {
                  const list = others.filter((f) => f.accountId === acc.id);
                  if (list.length === 0) return null;
                  const groupKey = `more:${acc.id}`;
                  const closed = isCollapsed(groupKey);
                  return (
                    <div className="more-acc-group" key={acc.id}>
                      <button
                        className="nav-row sub child acc-group-head"
                        onClick={() => toggle(groupKey)}
                        onContextMenu={(e) => openCtx(e, acc.id)}
                        aria-expanded={!closed}
                        {...tipAttrs(acc.email)}
                      >
                        <span className="account-dot" style={{ background: acc.color }}>
                          {initialOf(acc.displayName || acc.email)}
                        </span>
                        <span className="nav-label">{acc.email}</span>
                        {closed && list.reduce((n, f) => n + (f.unread || 0), 0) > 0 && (
                          <span className="nav-count">{list.reduce((n, f) => n + (f.unread || 0), 0)}</span>
                        )}
                        <Icon name={closed ? "chevronRight" : "chevronDown"} size={12} className="acc-group-chev" />
                      </button>
                      {!closed &&
                        list.map((f) => (
                          <NavRow
                            key={f.id}
                            sub
                            child
                            inGroup
                            active={sameMailbox(mailbox, { kind: "folder", folderId: f.id })}
                            icon="folder"
                            label={f.name}
                            count={f.unread || undefined}
                            onClick={() => onSelect({ kind: "folder", folderId: f.id })}
                            onContextMenu={folderCtx(f)}
                          />
                        ))}
                    </div>
                  );
                })
              : others.map((f) => {
                  const acc = accounts.find((a) => a.id === f.accountId);
                  return (
                    <NavRow
                      key={f.id}
                      sub
                      child
                      active={sameMailbox(mailbox, { kind: "folder", folderId: f.id })}
                      dot={acc?.color ?? "#858c97"}
                      initial={initialOf(acc?.displayName || acc?.email || f.name)}
                      label={f.name}
                      {...tipAttrs(acc?.email ?? f.name)}
                      count={f.unread || undefined}
                      onClick={() => onSelect({ kind: "folder", folderId: f.id })}
                      onContextMenu={folderCtx(f)}
                    />
                  );
                })}
          </>
        )}
      </div>

      {props.notice}
      <div className="sidebar-foot">
        <button className="foot-account" onClick={props.onSettings} {...tipAttrs(t("settings"), ",")}>
          {accounts[0] ? (
            <span className="avatar foot-avatar" style={{ background: accounts[0].color }}>
              {firstInitial}
            </span>
          ) : (
            <Icon name="settings" size={16} />
          )}
          <span className="foot-label">{t("settings")}</span>
        </button>
        <button className="icon-btn side-ico" onClick={props.onToggleTheme} {...tipAttrs(props.dark ? t("themeLight") : t("themeDark"), "⌘⇧L")} aria-label={t("toggleTheme")}>
          <Icon name={props.dark ? "sun" : "moon"} size={16} />
        </button>
      </div>
    </aside>
  );
}

export function initialOf(name: string): string {
  const ch = name.trim().charAt(0);
  return ch ? ch.toUpperCase() : "?";
}

function NavRow(props: {
  active: boolean;
  icon?: IconName;
  dot?: string;
  initial?: string;
  label: string;
  title?: string;
  count?: number;
  child?: boolean;
  sub?: boolean;
  /** 第 43 节：「更多」里按账号分组后的文件夹行（样式在 r11-fixes.css） */
  inGroup?: boolean;
  onClick: () => void;
  onContextMenu?: (e: ReactMouseEvent) => void;
}) {
  const cls = ["nav-row", props.active && "active", props.child && "child", props.sub && "sub", props.inGroup && "in-group"].filter(Boolean).join(" ");
  return (
    <button className={cls} onClick={props.onClick} onContextMenu={props.onContextMenu} aria-current={props.active ? "page" : undefined} {...(props.title ? tipAttrs(props.title) : {})}>
      {props.dot ? (
        <span className="account-dot" style={{ background: props.dot }}>
          {props.initial}
        </span>
      ) : props.icon ? (
        <Icon name={props.icon} size={16} />
      ) : null}
      <span className="nav-label">{props.label}</span>
      {props.count ? <span className="nav-count">{props.count}</span> : null}
    </button>
  );
}

function SideMenu(props: {
  x: number;
  y: number;
  label: string;
  onFetch: () => void;
  onSettings: () => void;
  onNewFolder?: () => void;
  /** 固定项上右键：「在侧栏隐藏「xx」」 */
  hideLabel?: string;
  onHideItem?: () => void;
  /** 自建文件夹上右键：「删除文件夹…」 */
  onDeleteFolder?: () => void;
  /** 「更多」上右键：「显示隐藏的项目」 */
  showHiddenLabel?: string;
  onShowHidden?: () => void;
  showHiddenDisabled?: boolean;
  onClose: () => void;
}) {
  const { t } = useT();
  const { onClose } = props;
  useExclusivePopup(true, onClose);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    const onOutside = () => onClose();
    window.addEventListener("keydown", onKey);
    window.addEventListener("click", onOutside);
    window.addEventListener("contextmenu", onOutside, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("click", onOutside);
      window.removeEventListener("contextmenu", onOutside, true);
    };
  }, [onClose]);
  const run = (fn: () => void) => {
    onClose();
    fn();
  };
  // 靠近窗口底部/右边右键时，菜单往上/往左摆，整块留在窗口里（否则下面几项被窗口边缘遮住）
  const box = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: props.x, top: props.y });
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const width = el.offsetWidth;
    const height = el.offsetHeight;
    const m = 8;
    const top = props.y + height + m > window.innerHeight ? Math.max(m, props.y - height) : props.y;
    const left = props.x + width + m > window.innerWidth ? Math.max(m, window.innerWidth - width - m) : props.x;
    setPos({ left, top });
  }, [props.x, props.y]);
  return createPortal(
    <div ref={box} className="popover ctx-menu side-ctx" style={pos} role="menu" onClick={(e) => e.stopPropagation()}>
      {props.onShowHidden && (
        <>
          <button role="menuitem" className="r2-ctx-item" disabled={props.showHiddenDisabled} onClick={() => run(props.onShowHidden!)}>
            <Icon name="eye" size={14} /> {props.showHiddenLabel}
          </button>
          <div className="r2-ctx-sep" />
        </>
      )}
      {props.onHideItem && (
        <>
          <button role="menuitem" className="r2-ctx-item" onClick={() => run(props.onHideItem!)}>
            <Icon name="eyeOff" size={14} /> {props.hideLabel}
          </button>
          <div className="r2-ctx-sep" />
        </>
      )}
      <button role="menuitem" className="r2-ctx-item" onClick={() => run(props.onFetch)}>
        <Icon name="sync" size={14} /> {props.label}
      </button>
      {props.onNewFolder && (
        <button role="menuitem" className="r2-ctx-item" onClick={() => run(props.onNewFolder!)}>
          <Icon name="folderPlus" size={14} /> {t("newFolder")}…
        </button>
      )}
      {props.onDeleteFolder && (
        <button role="menuitem" className="r2-ctx-item danger" onClick={() => run(props.onDeleteFolder!)}>
          <Icon name="trash" size={14} /> {t("deleteFolderMenu")}
        </button>
      )}
      <div className="r2-ctx-sep" />
      <button role="menuitem" className="r2-ctx-item" onClick={() => run(props.onSettings)}>
        <Icon name="settings" size={14} /> {t("accountSettingsMenu")}
      </button>
    </div>,
    document.body,
  );
}
