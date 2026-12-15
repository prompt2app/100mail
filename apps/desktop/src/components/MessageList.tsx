import { forwardRef, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent, type ReactNode, type RefObject } from "react";
import { cleanSnippet } from "../markdown";
import type { Account, DateRange, Folder, Id, MessageSummary } from "../types";
import { useT } from "../context";
import { addressLabel, folderDisplayName, formatTime, groupMessages, avatarColor, initials } from "../utils";
import { pressClick } from "../click";
import { Icon, type IconName } from "./Icon";
import { tipAttrs } from "./Tooltip";
import { AccountPicker, SearchHome, pushRecentSearch } from "./SearchHome";
import { isPendingSearch } from "../searchSyntax";
import { beforeDateInput, groupRange, relativeBefore } from "./DateArchive";
import { useExclusivePopup } from "../popups";
import { SenderAvatar } from "./SenderAvatar";
import "../styles/r15-list.css";
import { modKey } from "../platform";

export interface ListActions {
  archive: (m: MessageSummary) => void;
  trash: (m: MessageSummary) => void;
  snooze: (m: MessageSummary, rect: DOMRect) => void;
  togglePin: (m: MessageSummary) => void;
  toggleStar: (m: MessageSummary) => void;
  toggleRead: (m: MessageSummary) => void;
  block: (m: MessageSummary) => void;
  /** 右键「移到…」：移到同一账号的某个文件夹 */
  moveTo: (m: MessageSummary, folderId: Id) => void;
}

/** 按日期归档请求：范围 + 确认框里的描述语（已本地化） */
export interface DateArchiveRequest {
  range: DateRange;
  desc: string;
}

interface Props {
  /** 主标题：视图名（收件箱 / 已发送 / 归档 …） */
  title: string;
  /** 副标题：「全部账号 · 237 封」或「you@example.com · 237 封」 */
  subtitle: string;
  items: MessageSummary[];
  total: number;
  loading: boolean;
  loadingMore: boolean;
  hasMore: boolean;
  activeId?: string;
  selected: Set<string>;
  accounts: Account[];
  folders: Folder[];
  showRecipient: boolean;
  /** 草稿分类：行首用圆形铅笔头像，标题写「草稿 至 收件人」 */
  draftMode?: boolean;
  search: string;
  /** 搜索页账号筛选（undefined = 全部账号） */
  searchAccount?: string;
  onSearchAccount?: (id: string | undefined) => void;
  unreadOnly: boolean;
  actions: ListActions;
  onSearch: (q: string) => void;
  onToggleUnread: () => void;
  onOpen: (m: MessageSummary) => void;
  onRowClick: (m: MessageSummary, mods: { shift: boolean; toggle: boolean }) => void;
  onLoadMore: () => void;
  onClearSelection: () => void;
  onBatch: (action: "archive" | "trash" | "read" | "unread" | "star" | "snooze", rect?: DOMRect) => void;
  onRefresh: () => void;
  /** 当前视图里的未读邮件全部标为已读 */
  onMarkAllRead: () => void;
  /** 按日期归档（分组「全部归档」或 ⋯ 菜单） */
  onArchiveRange: (req: DateArchiveRequest) => void;
  headerExtra?: ReactNode;
  searchRef: RefObject<HTMLInputElement | null>;
  emptyHint?: string;
  emptyTitle?: string;
  /** 正在播放收起动画的行 */
  leaving: Set<string>;
  /** 界面大小系数（小 0.92 / 标准 1 / 大 1.12），决定行高 */
  scale: number;
  /** 收件箱且无搜索过滤时，空列表显示「收件箱已清空」 */
  inboxZero: boolean;
  onCompose: () => void;
  /** 侧栏已收起时，列表头部显示「展开侧栏」按钮 */
  sidebarHidden: boolean;
  /** 视图「置顶在前」：开 = 置顶邮件单独成组放最前（默认）；关 = 置顶邮件按日期混排 */
  pinnedFirst?: boolean;
  onTogglePinnedFirst?: () => void;
  /** 设置「显示发件人图标」（第三轮 §15，默认开） */
  showSenderIcons?: boolean;
  onShowSidebar: () => void;
}

// 固定行高虚拟滚动（标准档）：分组标题 30px，邮件行 62px，按界面大小系数缩放（第 9 节）
const HEADER_H = 36; // 第 35 节：分组标题上方留白约 16px
const ROW_H = 70; // 第 40 节：行高 70px（三行各 20px + 上下 5px，参照 Spark 留白）
const OVERSCAN = 6;

type Flat = { kind: "header"; key: string; label: string; count: number } | { kind: "row"; m: MessageSummary };

export const MessageList = forwardRef<HTMLDivElement, Props>(function MessageList(props, ref) {
  const { t, lang } = useT();
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const { items, actions, selected, scale } = props;
  const selecting = selected.size > 0;
  const headerH = HEADER_H * scale;
  const rowH = ROW_H * scale;

  // ---- 扁平化：分组标题 + 行，并计算每个元素的 top ----
  // 过了零点要重新分组：「今天/昨天」的标题和整组归档的日期范围都按当天算，不能沿用昨天的分组
  const dayKey = new Date().toDateString();
  const { flat, offsets, total } = useMemo(() => {
    const groups = groupMessages(items, "pinned", props.pinnedFirst !== false);
    const flatList: Flat[] = [];
    const offs: number[] = [];
    let y = 0;
    for (const g of groups) {
      flatList.push({ kind: "header", key: g.key, label: g.key, count: g.items.length });
      offs.push(y);
      y += headerH;
      for (const m of g.items) {
        flatList.push({ kind: "row", m });
        offs.push(y);
        y += rowH;
      }
    }
    return { flat: flatList, offsets: offs, total: y };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [items, headerH, rowH, props.pinnedFirst, dayKey]);

  const [scrollTop, setScrollTop] = useState(0);
  const [viewH, setViewH] = useState(600);
  const onScroll = useCallback(() => {
    const el = scrollRef.current;
    if (!el) return;
    setScrollTop(el.scrollTop);
    if (props.hasMore && el.scrollTop + el.clientHeight > total - 240 * scale) props.onLoadMore();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.hasMore, props.onLoadMore, total, scale]);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setViewH(el.clientHeight));
    ro.observe(el);
    setViewH(el.clientHeight);
    return () => ro.disconnect();
  }, []);

  // 列表内容变了（切换文件夹、邮件变少）时，浏览器会把滚动位置收回来但不一定触发 scroll 事件，
  // 记下的 scrollTop 还停在旧位置，可见范围算到列表外面，就出现「一片空白、滚一下才有」。这里每次都对齐一次。
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (el && el.scrollTop !== scrollTop) setScrollTop(el.scrollTop);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [items, total]);

  // 没有填满视口时也要继续加载下一页
  useEffect(() => {
    const el = scrollRef.current;
    if (el && props.hasMore && el.clientHeight && total < el.clientHeight + 240 * scale) props.onLoadMore();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [total, props.hasMore]);

  // 键盘移动（j/k）时让当前行滚入可视区域
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || !props.activeId) return;
    const idx = flat.findIndex((f) => f.kind === "row" && f.m.id === props.activeId);
    if (idx < 0) return;
    const top = offsets[idx];
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + rowH > el.scrollTop + el.clientHeight) el.scrollTop = top + rowH - el.clientHeight;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.activeId]);

  // 可见范围（二分查找第一个 top+h > scrollTop）
  let first = 0;
  {
    let lo = 0;
    let hi = offsets.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (offsets[mid] + (flat[mid].kind === "header" ? headerH : rowH) <= scrollTop) lo = mid + 1;
      else hi = mid;
    }
    first = lo;
  }
  let last = first;
  while (last < offsets.length && offsets[last] < scrollTop + viewH) last++;
  const from = Math.max(0, first - OVERSCAN);
  const to = Math.min(flat.length, last + OVERSCAN);

  const groupLabel = (key: string) =>
    key === "pinned"
      ? t("groupPinned")
      : key === "today"
        ? t("groupToday")
        : key === "yesterday"
          ? t("groupYesterday")
          : key === "week"
            ? t("groupWeek")
            : t("groupEarlier");

  // ---- 列表头部：搜索收成图标，点开展开 ----
  const [searchOpen, setSearchOpen] = useState(false);
  // 标题旁 ⌄ 下拉（视图 / 立即同步 / 按日期归档），第三轮 §15
  const [menuOpen, setMenuOpen] = useState(false);
  const showSearch = searchOpen || !!props.search;
  const { searchRef } = props;
  // 搜索页：搜索框为空时列表区显示「最近搜索 + 语法贴士」
  const trimmedSearch = props.search.trim();
  // 只有裸语法（刚点了贴士，如 from:）时仍留在搜索页，把值填完再出结果
  const searchHome = showSearch && (!trimmedSearch || isPendingSearch(trimmedSearch));
  useEffect(() => {
    // 停止输入约 1.2 秒后记入最近搜索
    if (!showSearch || !trimmedSearch) return;
    const timer = window.setTimeout(() => pushRecentSearch(trimmedSearch), 1200);
    return () => window.clearTimeout(timer);
  }, [showSearch, trimmedSearch]);
  useEffect(() => {
    // App 的「/」快捷键与菜单「查找」都发这个事件：展开并聚焦搜索框
    const open = () => {
      setSearchOpen(true);
      window.setTimeout(() => searchRef.current?.focus(), 0);
    };
    window.addEventListener("mail:search", open);
    return () => window.removeEventListener("mail:search", open);
  }, [searchRef]);
  const closeSearch = () => {
    props.onSearch("");
    setSearchOpen(false);
  };
  // ⋯ 更多：立即同步 / 按日期归档…（第 17 节：列表头部 ⋯ 菜单保留「按日期归档…」）
  const [moreOpen, setMoreOpen] = useState(false);
  const [moreDateOpen, setMoreDateOpen] = useState(false);
  const anyMenuOpen = menuOpen || moreOpen;
  useExclusivePopup(anyMenuOpen, () => {
    setMenuOpen(false);
    setMoreOpen(false);
  });
  useEffect(() => {
    // 菜单「邮箱 › 按日期归档」：打开 ⋯ 菜单并展开日期范围
    const open = () => {
      setMoreOpen(true);
      setMoreDateOpen(true);
    };
    window.addEventListener("mail:archive-by-date", open);
    return () => window.removeEventListener("mail:archive-by-date", open);
  }, []);
  useEffect(() => {
    // 点击外部或按 Esc 关闭（与命令面板、确认框的 Esc 行为一致）
    if (!anyMenuOpen) return;
    const close = () => {
      setMenuOpen(false);
      setMoreOpen(false);
      setMoreDateOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [anyMenuOpen]);

  // ---- 右键菜单 ----
  const [ctx, setCtx] = useState<{ m: MessageSummary; x: number; y: number } | null>(null);

  return (
    <section className="list-pane" ref={ref}>
      <header className={`list-head r2-head r15-head drag-host${selecting ? " selecting" : ""}`}>
        <div className="drag-strip" data-tauri-drag-region aria-hidden="true" />
        {props.sidebarHidden && !showSearch && (
          <button className="r2-ibtn r15-ibtn" onClick={props.onShowSidebar} {...tipAttrs(t("showSidebar"))}>
            <Icon name="sidebar" size={16} />
          </button>
        )}
        {showSearch ? (
          <div className="r2-search-open r15-search-open">
            <label className="search-box r7-search-big">
              <Icon name="search" size={15} />
              <input
                ref={props.searchRef}
                value={props.search}
                placeholder={t("searchPlaceholder")}
                autoFocus
                onChange={(e) => props.onSearch(e.target.value)}
                onBlur={() => {
                  if (!props.search) setSearchOpen(false);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter") pushRecentSearch((e.target as HTMLInputElement).value);
                  if (e.key === "Escape") {
                    closeSearch();
                    (e.target as HTMLInputElement).blur();
                  }
                }}
                aria-label={t("search")}
              />
              {props.search && (
                <button className="clear-search" onClick={() => props.onSearch("")} aria-label={t("cancel")}>
                  <Icon name="x" size={12} />
                </button>
              )}
            </label>
            {trimmedSearch && !searchHome && props.accounts.length > 1 && props.onSearchAccount && (
              <AccountPicker accounts={props.accounts} value={props.searchAccount} onChange={props.onSearchAccount} />
            )}
            <button className="r2-ibtn r15-ibtn" onMouseDown={(e) => e.preventDefault()} onClick={closeSearch} {...tipAttrs(t("searchClose"), "Esc")}>
              <Icon name="x" size={14} />
            </button>
          </div>
        ) : (
          <div className="r15-title-block">
            <div className="r15-title-row">
              <button
                className={`r15-title-btn${menuOpen ? " open" : ""}`}
                aria-haspopup="menu"
                aria-expanded={menuOpen}
                onClick={(e) => {
                  e.stopPropagation();
                  setMenuOpen((v) => !v);
                }}
                {...tipAttrs(t("listViewMenu"))}
              >
                <span className="list-title">{props.title}</span>
                <Icon name="chevronDown" size={12} strokeWidth={2} />
              </button>
              {menuOpen && (
                <div className="popover r15-viewmenu" role="menu" onClick={(e) => e.stopPropagation()}>
                  <button role="menuitemradio" aria-checked={!props.unreadOnly} className={`r2-menu-btn r15-vm-item${!props.unreadOnly ? " on" : ""}`} onClick={() => { setMenuOpen(false); if (props.unreadOnly) props.onToggleUnread(); }}>
                    <span className="r15-vm-mark radio" aria-hidden="true">{!props.unreadOnly && <Icon name="check" size={12} strokeWidth={2.5} />}</span>
                    <span className="r15-vm-label">{t("listViewAll")}</span>
                  </button>
                  <button role="menuitemradio" aria-checked={!!props.unreadOnly} className={`r2-menu-btn r15-vm-item${props.unreadOnly ? " on" : ""}`} onClick={() => { setMenuOpen(false); if (!props.unreadOnly) props.onToggleUnread(); }}>
                    <span className="r15-vm-mark radio" aria-hidden="true">{props.unreadOnly && <Icon name="check" size={12} strokeWidth={2.5} />}</span>
                    <span className="r15-vm-label">{t("listViewUnread")}</span>
                  </button>
                  <div className="r2-menu-sep" />
                  <button
                    role="menuitemcheckbox"
                    aria-checked={props.pinnedFirst !== false}
                    className={`r2-menu-btn r15-vm-item${props.pinnedFirst !== false ? " on" : ""}`}
                    onClick={() => {
                      setMenuOpen(false);
                      props.onTogglePinnedFirst?.();
                    }}
                  >
                    <span className={`r15-vm-mark box${props.pinnedFirst !== false ? " checked" : ""}`} aria-hidden="true">
                      {props.pinnedFirst !== false && <Icon name="check" size={10} strokeWidth={3} />}
                    </span>
                    <span className="r15-vm-label">{t("listViewPinnedFirst")}</span>
                  </button>
                </div>
              )}
            </div>
            <div className="list-sub r15-sub" {...tipAttrs(props.subtitle)}>
              {props.subtitle}
            </div>
          </div>
        )}

        <div className="r15-actions" onClick={(e) => e.stopPropagation()}>
          {!showSearch && (
            <button
              role="switch"
              aria-checked={props.unreadOnly}
              className={`r15-switch${props.unreadOnly ? " on" : ""}`}
              onClick={props.onToggleUnread}
              {...tipAttrs(t("listViewUnread"))}
            >
              <span className="r15-switch-knob" aria-hidden="true">
                <Icon name="check" size={8} strokeWidth={3} />
              </span>
            </button>
          )}
          {!showSearch && (
            <button className="r2-ibtn r15-ibtn r40-search" onClick={() => setSearchOpen(true)} {...tipAttrs(t("search"), "/")}>
              <Icon name="search" size={20} />
            </button>
          )}
          {!showSearch && (
            <button className="r2-ibtn r15-ibtn" onClick={props.onCompose} {...tipAttrs(t("compose"), "C")}>
              <Icon name="compose" size={17} />
            </button>
          )}
          {!showSearch && (
            <div className="r15-more-wrap">
              <button
                className={`r2-ibtn r15-ibtn${moreOpen ? " open" : ""}`}
                aria-haspopup="menu"
                aria-expanded={moreOpen}
                onClick={(e) => {
                  e.stopPropagation();
                  setMenuOpen(false);
                  setMoreDateOpen(false);
                  setMoreOpen((v) => !v);
                }}
                {...tipAttrs(t("listMoreMenu"))}
              >
                <Icon name="more" size={17} />
              </button>
              {moreOpen && (
                <div className="popover r15-viewmenu r15-more" role="menu" onClick={(e) => e.stopPropagation()}>
                  <button role="menuitem" className="r2-menu-btn" onClick={() => { setMoreOpen(false); props.onRefresh(); }}>
                    {t("syncNow")}
                  </button>
                  <button role="menuitem" className="r2-menu-btn" onClick={() => { setMoreOpen(false); props.onMarkAllRead(); }}>
                    {t("markAllRead")}
                  </button>
                  <div className="r2-menu-sep" />
                  <button role="menuitem" className="r2-menu-btn" aria-expanded={moreDateOpen} onClick={() => setMoreDateOpen((v) => !v)}>
                    {t("dateArchiveMenu")}
                    <span className="chev">
                      <Icon name={moreDateOpen ? "chevronDown" : "chevronRight"} size={12} />
                    </span>
                  </button>
                  {moreDateOpen && (
                    <div className="r15-viewmenu-date">
                      <DateArchiveMenu
                        onPick={(req) => {
                          setMoreOpen(false);
                          setMoreDateOpen(false);
                          props.onArchiveRange(req);
                        }}
                      />
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>

        {selecting && (
          <div className="batch-bar" role="toolbar">
            <span className="batch-count">{t("selectedCount", { n: selected.size })}</span>
            <BatchBtn icon="check" label={t("toolArchive")} onClick={() => props.onBatch("archive")} />
            <BatchBtn icon="trash" label={t("toolTrash")} onClick={() => props.onBatch("trash")} />
            <BatchBtn icon="mail" label={t("toolMarkRead")} onClick={() => props.onBatch("read")} />
            <BatchBtn icon="eye" label={t("toolMarkUnread")} onClick={() => props.onBatch("unread")} />
            <BatchBtn icon="star" label={t("toolStar")} onClick={() => props.onBatch("star")} />
            <BatchBtn
              icon="clock"
              label={t("toolSnooze")}
              onClick={(e) => props.onBatch("snooze", (e.currentTarget as HTMLElement).getBoundingClientRect())}
            />
            <span className="grow" />
            <button className="link-btn" onClick={props.onClearSelection}>
              {t("clearSelection")}
            </button>
          </div>
        )}
      </header>

      {searchHome ? (
        <div className="list-scroll sx-scroll">
          <SearchHome
            accounts={props.accounts}
            searchAccount={props.searchAccount}
            onSearchAccount={(id) => props.onSearchAccount?.(id)}
            onPick={(q) => props.onSearch(q)}
            onTip={(insert) => {
              // 语法填进顶部搜索框，搜索页保持打开；光标放到末尾，接着输入取值
              props.onSearch(insert);
              window.requestAnimationFrame(() => {
                const el = searchRef.current;
                if (!el) return;
                el.focus();
                el.setSelectionRange(insert.length, insert.length);
              });
            }}
          />
        </div>
      ) : (
      <div className="list-scroll" ref={scrollRef} onScroll={onScroll}>
        {props.loading && items.length === 0 && <Skeleton />}
        {!props.loading && items.length === 0 && props.inboxZero && (
          <div className="empty-state inbox-zero">
            <div className="empty-art zero" aria-hidden="true">
              <Icon name="check" size={34} strokeWidth={2} />
            </div>
            <div className="empty-title">{t("inboxZero")}</div>
            <div className="empty-hint">{t("inboxZeroHint")}</div>
          </div>
        )}
        {!props.loading && items.length === 0 && !props.inboxZero && (
          <div className="empty-state">
            <div className="empty-art" aria-hidden="true">
              <Icon name={props.search ? "search" : "inbox"} size={30} strokeWidth={1.4} />
            </div>
            <div className="empty-title">{props.search ? t("noSearchResults") : props.emptyTitle ?? t("noMessages")}</div>
            <div className="empty-hint">{props.search ? t("noSearchHint") : props.emptyHint ?? t("emptyAllHint")}</div>
          </div>
        )}

        {items.length > 0 && (
          <div className="vlist" style={{ height: total }}>
            {flat.slice(from, to).map((f, i) => {
              const idx = from + i;
              const top = offsets[idx];
              if (f.kind === "header") {
                // 日期分组标题：悬停时右侧出现「全部归档」（置顶组不提供）
                const range = f.key === "pinned" ? null : groupRange(f.key);
                return (
                  <div className="group-label r2-group" key={`h-${f.key}`} style={{ top, height: headerH }}>
                    <span className="group-title">{groupLabel(f.key)}</span>
                    {/* 右侧：计数与悬停出现的「全部归档」按钮同处一格，右对齐、计数同源 */}
                    <span className="group-right">
                      <span className="group-count">{f.count}</span>
                      {range && !props.draftMode && (
                        <button
                          className="group-archive"
                          {...tipAttrs(`${t("dateArchiveAllHint")} · ${f.count}`)}
                          onClick={(e) => {
                            e.stopPropagation();
                            props.onArchiveRange({ range, desc: t("dateArchiveDescGroup", { label: groupLabel(f.key) }) });
                          }}
                        >
                          <Icon name="check" size={12} strokeWidth={2.4} />
                          {t("groupArchiveBtn")}
                        </button>
                      )}
                    </span>
                  </div>
                );
              }
              const m = f.m;
              const isActive = props.activeId === m.id;
              const isSel = selected.has(m.id);
              const who = props.showRecipient && m.to[0] ? addressLabel(m.to[0]) : addressLabel(m.from);
              // 草稿行显示收件人（没有就明确写“未填写”），不要退回成自己的名字
              const draftWho = m.to[0] ? addressLabel(m.to[0]) : t("draftNoRecipient");
              const cls = ["row", isActive && "active", isSel && "selected", !m.seen && "unread", props.leaving.has(m.id) && "leaving"]
                .filter(Boolean)
                .join(" ");
              return (
                <div
                  key={m.id}
                  className={cls}
                  style={{ top, height: rowH }}
                  // 按下即选中（和 macOS 原生列表一样），不等松开：输入框（如草稿编辑器）有焦点时，
                  // 搜狗等输入法会扣住松开事件，等 click 就要点两次（见 click.ts）。
                  // 用 mousedown 不用 pointerdown：松开被扣住时下一次按下不会触发 pointerdown（见 click.ts）
                  onMouseDown={(e) => {
                    if (e.button !== 0 || e.ctrlKey) return; // Ctrl+点按是右键菜单
                    // 行里的按钮（悬停操作、勾选框、图钉）自己处理
                    if (e.target instanceof Element && e.target.closest("button, .row-left, .row-check")) return;
                    if (modKey(e) || e.shiftKey || selecting) props.onRowClick(m, { shift: e.shiftKey, toggle: modKey(e) || !e.shiftKey });
                    else props.onOpen(m);
                  }}
                  onClick={(e) => {
                    // 鼠标点击已在按下时处理；这里只处理键盘 / 辅助功能触发的 click（detail 为 0）
                    if (e.detail !== 0) return;
                    if (selecting) props.onRowClick(m, { shift: false, toggle: true });
                    else props.onOpen(m);
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setCtx({ m, x: e.clientX, y: e.clientY });
                  }}
                  onDoubleClick={() => props.onOpen(m)}
                  data-id={m.id}
                  role="option"
                  aria-selected={isActive}
                >
                  {/* 行最左侧：悬停时竖排 ✓ 归档 / ○ 已读未读 / 🗑 删除 */}
                  <div className="row-left" onClick={(e) => e.stopPropagation()}>
                    {/* 草稿只支持删除：归档/已读对本地草稿没有意义 */}
                    {!props.draftMode && (
                      <>
                        <button className="hover-btn tri" {...tipAttrs(t("qArchive"), "E")} {...pressClick(() => actions.archive(m))}>
                          <Icon name="check" size={14} strokeWidth={2} />
                        </button>
                        <button className="hover-btn tri" {...tipAttrs(m.seen ? t("qMarkUnread") : t("qMarkRead"), "U")} {...pressClick(() => actions.toggleRead(m))}>
                          <Icon name="circle" size={14} strokeWidth={1.8} />
                        </button>
                      </>
                    )}
                    <button className="hover-btn tri" {...tipAttrs(t("qTrash"), "#")} {...pressClick(() => actions.trash(m))}>
                      <Icon name="trash" size={14} strokeWidth={1.8} />
                    </button>
                  </div>
                  <div className="row-check" onClick={(e) => {
                      e.stopPropagation();
                      props.onRowClick(m, { shift: e.shiftKey, toggle: true });
                    }}>
                    <span className={`check${isSel ? " on" : ""}`}>{isSel && <Icon name="check" size={11} strokeWidth={3} />}</span>
                  </div>
                  {!m.seen && !props.draftMode && <span className="r15-unread" aria-hidden="true" />}
                  {props.draftMode && !m.to[0] ? (
                    // 还没填收件人的草稿：实心灰底铅笔，和收件箱的头像同样大小、同样实心
                    <span className="row-avatar draft-avatar" aria-hidden="true">
                      <Icon name="draft" size={14} strokeWidth={1.8} />
                    </span>
                  ) : props.draftMode ? (
                    // 草稿行和收件箱一样显示头像，只是换成收件人的
                    <SenderAvatar
                      className="row-avatar"
                      email={m.to[0].email}
                      initials={initials(draftWho)}
                      color={avatarColor(m.to[0].email)}
                      enabled={props.showSenderIcons !== false}
                    />
                  ) : (
                    <SenderAvatar
                      className="row-avatar"
                      email={m.from.email}
                      initials={initials(who)}
                      color={avatarColor(m.from.email)}
                      enabled={props.showSenderIcons !== false}
                    />
                  )}
                  <div className="row-main">
                    <div className="row-top">
                      <span className="row-from">
                        {/* 草稿行和收件箱一样：第一行就是人名（收件人）。列表本身就是草稿箱，不再逐行写「草稿 ·」 */}
                        {props.draftMode ? (
                          <span className={`row-from-text${m.to[0] ? "" : " row-draft-none"}`}>{draftWho}</span>
                        ) : (
                          <span className="row-from-text">{who}</span>
                        )}
                        {/* 第 20 节：去掉发件人后面的账号色点（用户误以为是未读标记）。未读只看头像左侧蓝点 */}
                      </span>
                      {/* 草稿不是会话，时间旁不再显示会话数，列表更干净 */}
                      <span className="row-time">{formatTime(m.date, lang)}</span>
                    </div>
                    {/* 第 35 节：会话数徽章放在主题行最右侧（草稿列表不显示会话数） */}
                    <div className="row-subject-line">
                      <span className={`row-subject${props.draftMode && !m.subject ? " row-draft-none" : ""}`}>{m.subject || t("noSubject")}</span>
                      {m.threadCount > 1 && !props.draftMode && <span className="thread-count">{m.threadCount}</span>}
                    </div>
                    <div className="row-snippet">{cleanSnippet(m.snippet)}</div>
                  </div>
                  <div className="row-meta">
                    {/* 第 43 节第 3 条：置顶邮件在时间下方显示橙色实心图钉（样式在 r11-fixes.css） */}
                    {m.pinned && (
                      <button
                        className="meta-pin-btn"
                        {...tipAttrs(t("qUnpin"))}
                        onClick={(e) => {
                          e.stopPropagation();
                          actions.togglePin(m);
                        }}
                      >
                        <Icon name="pin" size={17} className="meta-ico pin-on" />
                      </button>
                    )}
                    {m.hasAttachments && <Icon name="paperclip" size={14} className="meta-ico" />}
                    {m.flagged && <Icon name="star" size={14} className="meta-ico star" />}
                    {m.answered && <Icon name="reply" size={14} className="meta-ico" />}
                  </div>
                  {/* 悬停不再换出按钮：置顶用右键菜单；已置顶的橙色图钉留在原位，点它取消置顶 */}
                </div>
              );
            })}
          </div>
        )}

        {props.hasMore && items.length > 0 && <div className="list-more">{props.loadingMore ? t("loadingMore") : ""}</div>}
      </div>
      )}

      {ctx && (
        <RowMenu
          key={`${ctx.m.id}-${ctx.x}-${ctx.y}`}
          m={ctx.m}
          x={ctx.x}
          y={ctx.y}
          folders={props.folders}
          actions={actions}
          draftMode={props.draftMode}
          onClose={() => setCtx(null)}
        />
      )}
    </section>
  );
});

/** 列表头部 ⋯：按日期归档（1 天 / 1 周 / 1 个月 / 指定日期之前） */
function DateArchiveMenu({ onPick }: { onPick: (req: DateArchiveRequest) => void }) {
  const { t } = useT();
  const [pickOpen, setPickOpen] = useState(false);
  const [day, setDay] = useState("");
  const before = beforeDateInput(day);
  return (
    <div className="popover r2-hmenu" role="menu" onClick={(e) => e.stopPropagation()}>
      <div className="r2-hmenu-title">{t("dateArchiveMenu")}</div>
      <button role="menuitem" className="r2-menu-btn" onClick={() => onPick({ range: { before: relativeBefore("day") }, desc: t("dateArchiveDescDay") })}>
        {t("dateArchiveDay")}
      </button>
      <button role="menuitem" className="r2-menu-btn" onClick={() => onPick({ range: { before: relativeBefore("week") }, desc: t("dateArchiveDescWeek") })}>
        {t("dateArchiveWeek")}
      </button>
      <button role="menuitem" className="r2-menu-btn" onClick={() => onPick({ range: { before: relativeBefore("month") }, desc: t("dateArchiveDescMonth") })}>
        {t("dateArchiveMonth")}
      </button>
      <div className="r2-menu-sep" />
      <button role="menuitem" className="r2-menu-btn" aria-expanded={pickOpen} onClick={() => setPickOpen((v) => !v)}>
        {t("dateArchivePick")}
        <span className="chev">
          <Icon name={pickOpen ? "chevronDown" : "chevronRight"} size={12} />
        </span>
      </button>
      {pickOpen && (
        <div className="r2-pick">
          <input type="date" value={day} onChange={(e) => setDay(e.target.value)} aria-label={t("dateArchivePick")} />
          <button
            className="btn primary"
            disabled={before === null}
            onClick={() => before !== null && onPick({ range: { before }, desc: t("dateArchiveDescBefore", { date: day }) })}
          >
            {t("dateArchivePickOk")}
          </button>
        </div>
      )}
    </div>
  );
}

/** 邮件行右键菜单：归档 / 已读未读 / 移到… / 稍后提醒 / 星标 / 置顶 / 拉黑 */
function RowMenu({
  m,
  x,
  y,
  folders,
  actions,
  draftMode,
  onClose,
}: {
  m: MessageSummary;
  x: number;
  y: number;
  folders: Folder[];
  actions: ListActions;
  draftMode?: boolean;
  onClose: () => void;
}) {
  const { t } = useT();
  const [sub, setSub] = useState(false);
  // 鼠标不小心滑出子菜单不立刻收起：离开 500ms 后才关，期间移回来就取消
  const subTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(subTimer.current), []);
  const enterSub = () => {
    window.clearTimeout(subTimer.current);
    setSub(true);
  };
  const leaveSub = () => {
    window.clearTimeout(subTimer.current);
    subTimer.current = window.setTimeout(() => setSub(false), 500);
  };
  // 挂载即打开：其它菜单 / 弹层打开时自动关闭；Esc 与点击外部也关闭
  useExclusivePopup(true, onClose);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    const onOutside = () => onClose();
    window.addEventListener("keydown", onKey);
    window.addEventListener("click", onOutside);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("click", onOutside);
    };
  }, [onClose]);
  // 靠近右边缘时子菜单向左展开
  const flip = x > window.innerWidth - 420;
  const targets = folders.filter((f) => f.accountId === m.accountId && f.id !== m.folderId);
  const run = (fn: () => void) => {
    onClose();
    fn();
  };
  return (
    <div className="popover ctx-menu" style={{ left: x, top: y }} role="menu" onClick={(e) => e.stopPropagation()}>
      {draftMode ? (
        // 本地草稿只支持删除；归档、移动、标记已读等对草稿没有意义
        <button role="menuitem" className="r2-ctx-item" onClick={() => run(() => actions.trash(m))}>
          {t("qTrash")}
        </button>
      ) : (
        <>
          <button role="menuitem" className="r2-ctx-item" onClick={() => run(() => actions.togglePin(m))}>
            {m.pinned ? t("qUnpin") : t("qPin")}
          </button>
          <button role="menuitem" className="r2-ctx-item" onClick={() => run(() => actions.archive(m))}>
            {t("qArchive")}
          </button>
          <button role="menuitem" className="r2-ctx-item" onClick={() => run(() => actions.trash(m))}>
            {t("qTrash")}
          </button>
          <button role="menuitem" className="r2-ctx-item" onClick={() => run(() => actions.toggleRead(m))}>
            {m.seen ? t("qMarkUnread") : t("qMarkRead")}
          </button>
          <div className="r2-ctx-sep" />
          <div className="r2-ctx-sub" onMouseEnter={enterSub} onMouseLeave={leaveSub}>
            <button role="menuitem" className="r2-ctx-item" aria-haspopup="menu" aria-expanded={sub} onClick={() => setSub((v) => !v)}>
              <span>{t("ctxMoveTo")}</span>
              <Icon name="chevronRight" size={12} />
            </button>
            {sub && (
              <div className={`r2-submenu${flip ? " flip" : ""}`} role="menu">
                {targets.length === 0 && <div className="empty">{t("ctxNoFolder")}</div>}
                {targets.map((f) => (
                  <button key={f.id} role="menuitem" onClick={() => run(() => actions.moveTo(m, f.id))}>
                    {folderDisplayName(f, t)}
                  </button>
                ))}
              </div>
            )}
          </div>
          <button role="menuitem" className="r2-ctx-item" onClick={() => run(() => actions.toggleStar(m))}>
            {m.flagged ? t("toolUnstar") : t("toolStar")}
          </button>
          <button
            role="menuitem"
            className="r2-ctx-item"
            onClick={() => run(() => window.dispatchEvent(new CustomEvent<MessageSummary>("mail:create-rule", { detail: m })))}
          >
            {t("ruleCreate")}
          </button>
          <div className="r2-ctx-sep" />
          <button role="menuitem" className="danger" onClick={() => run(() => actions.block(m))}>
            {t("blockSender")}
          </button>
        </>
      )}
    </div>
  );
}

function BatchBtn(props: { icon: IconName; label: string; onClick: (e: MouseEvent) => void }) {
  return (
    <button className="batch-btn" onClick={props.onClick} {...tipAttrs(props.label)}>
      <Icon name={props.icon} size={16} />
    </button>
  );
}

function Skeleton() {
  return (
    <div className="skeleton" aria-busy="true">
      {Array.from({ length: 7 }).map((_, i) => (
        <div className="skel-row" key={i}>
          <div className="skel-line w40" />
          <div className="skel-line w75" />
          <div className="skel-line w90 faint" />
        </div>
      ))}
    </div>
  );
}

