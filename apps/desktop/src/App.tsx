import { actionForKey } from "./keymap";
import { signatureHtml } from "./signature";
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import * as api from "./api";
import type {
  UpdateInfo,
  Account,
  Attachment,
  ChangedPayload,
  Draft,
  Folder,
  Id,
  ListResult,
  MailboxRef,
  MessageDetail,
  MessageSummary,
  OpenMessagePayload,
  OutboxItem,
  Settings,
  BlockScope,
} from "./types";
import { hiddenFolderKey } from "./types";
import { I18nProvider, ToastProvider, useT, useToast } from "./context";
import type { TranslationKey } from "./i18n";
import { Sidebar } from "./components/Sidebar";
import { MessageList, type DateArchiveRequest, type ListActions } from "./components/MessageList";
import { DateArchiveDialog, type DateArchiveReq } from "./components/DateArchive";
import { TooltipLayer } from "./components/Tooltip";
import { WindowControls } from "./components/WindowControls";
import { Reader, type ReaderActions } from "./components/Reader";
import { Compose, type ComposeInitial } from "./components/Compose";
import { SnoozeMenu } from "./components/Snooze";
import { SettingsPanel } from "./components/Settings";
import { openFeedback } from "./feedback";
import { AddAccount } from "./components/AddAccount";
import { ShortcutsDialog } from "./components/ShortcutsDialog";
import { MENU_IDS, onMenu, setMenuState, type MenuHandlers } from "./menu";
import { PALETTE_EVENT, READER_CMD_EVENT } from "./commands";
import { Toasts, UndoBar } from "./components/Feedback";
import { BlockDialog, type BlockRequest } from "./components/BlockDialog";
import { ContactsPane } from "./components/ContactsPane";
import { UpdateCard } from "./components/UpdateCard";

const SKIP_UPDATE_KEY = "100mail.update.skip";
import { RuleDialog, type RuleRequest } from "./components/RuleDialog";
import { Icon } from "./components/Icon";
import { CommandPalette } from "./components/CommandPalette";
import {
  QUICK_FOCUS_EVENT,
  hasQuickContent,
  quickDraft,
  quickFromDraftHtml,
  quickHtml,
  quickUnchanged,
  type OpenQuick,
  type QuickCtl,
  type QuickState,
} from "./components/QuickReply";
import { installWindowDrag } from "./windowDrag";
import {
  addressLabel,
  formatDateTime,
  formatFullDate,
  fwdSubject,
  quoteBlock,
  reSubject,
  sameAddress,
} from "./utils";

const PAGE = 50;
/** 阅读区命令经 mail:reader-cmd 交给 Reader 执行（打印、导出、拉黑域名等） */
const readerCmd = (id: string) => window.dispatchEvent(new CustomEvent(READER_CMD_EVENT, { detail: id }));
const LAYOUT_KEY = "100mail.layout.v1";
/** 各分类为空时的文案（标题 / 提示）：置顶为空不能说「收件箱已清空」 */
function emptyCopyFor(mb: MailboxRef): [TranslationKey, TranslationKey] {
  if (mb.kind === "pinned") return ["emptyPinned", "emptyPinnedHint"];
  if (mb.kind === "snoozed") return ["emptySnoozed", "emptySnoozedHint"];
  if (mb.kind === "flagged") return ["emptyFlagged", "emptyFlaggedHint"];
  if (mb.kind === "scheduled") return ["emptyScheduled", "emptyScheduledHint"];
  if (mb.kind === "folder") return ["emptyFolder", "emptyFolderHint"];
  if (mb.kind === "everything") return ["noSearchResults", "noSearchHint"];
  switch (mb.role) {
    case "drafts": return ["emptyDrafts", "emptyDraftsHint"];
    case "sent": return ["emptySent", "emptySentHint"];
    case "archive": return ["emptyArchive", "emptyArchiveHint"];
    case "trash": return ["emptyTrash", "emptyTrashHint"];
    case "junk": return ["emptyJunk", "emptyJunkHint"];
    case "all": return ["emptyAll", "emptyAllHint"];
    default: return ["noMessages", "emptyAllHint"];
  }
}
const DEFAULT_SETTINGS: Settings = {
  undoSendSeconds: 0,
  threaded: true,
  loadRemoteImages: "ask",
  theme: "system",
  language: "zh",
  markReadOnOpen: true,
  notifications: true,
  uiScale: "standard",
  blockAction: "trash",
  showSenderIcons: true,
  replyView: "quick",
  hideDockIcon: false,
  autoCheckUpdate: true,
  syncRange: "all",
};

/** 界面大小对应的缩放系数（标准档即第 9 节尺寸表；小 ×0.92、大 ×1.12），与 global.css 的 --ui-scale 一致 */
export const UI_SCALE_FACTOR: Record<Settings["uiScale"], number> = { small: 0.92, standard: 1, large: 1.12 };

interface Layout {
  sb: number;
  ls: number;
  /** 侧栏是否收起（记住，下次启动保持） */
  sbHidden?: boolean;
}

function loadLayout(): Layout {
  try {
    const v = JSON.parse(localStorage.getItem(LAYOUT_KEY) ?? "null");
    if (v && typeof v.sb === "number" && typeof v.ls === "number") return v;
  } catch {
    /* ignore */
  }
  return { sb: 240, ls: 360, sbHidden: false };
}

// ---------------------------------------------------------------------------
// 根：加载设置 → 主题 → i18n
// ---------------------------------------------------------------------------
export default function App() {
  const [settings, setSettingsState] = useState<Settings | null>(null);

  useEffect(() => {
    api
      .getSettings()
      .then(setSettingsState)
      .catch(() => setSettingsState(DEFAULT_SETTINGS));
  }, []);

  const theme = settings?.theme ?? "system";
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const dark = theme === "dark" || (theme === "system" && mq.matches);
      const root = document.documentElement;
      if (root.dataset.theme && root.dataset.theme !== (dark ? "dark" : "light")) {
        // 切换主题时整体颜色 150ms 过渡（只在切换瞬间开启，避免影响平时的悬停等过渡）
        root.classList.add("theme-anim");
        window.setTimeout(() => root.classList.remove("theme-anim"), 200);
      }
      root.dataset.theme = dark ? "dark" : "light";
    };
    apply();
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [theme]);

  const scale = settings?.uiScale ?? "standard";
  useEffect(() => {
    document.documentElement.dataset.scale = scale;
  }, [scale]);

  const persist = useCallback((s: Settings) => {
    setSettingsState(s);
    api.setSettings(s).catch(() => {});
  }, []);

  if (!settings) {
    return (
      <div className="boot">
        <img src="/logo.svg" alt="" width={56} height={56} />
      </div>
    );
  }

  return (
    <I18nProvider lang={settings.language}>
      <ToastProvider>
        <Workspace settings={settings} onSettings={persist} />
      </ToastProvider>
    </I18nProvider>
  );
}

function isTyping(el: EventTarget | null) {
  const node = el as HTMLElement | null;
  if (!node) return false;
  const tag = node.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || node.isContentEditable;
}

/** 100mail 上传的草稿在服务器上的 Message-ID 是 `{本地草稿id}@100mail.draft`；
 *  其它客户端建的草稿没有本地记录，退回消息 id。 */
function draftIdOf(m: MessageDetail): Id {
  const suffix = "@100mail.draft";
  const mid = m.messageIdHeader ?? "";
  return mid.endsWith(suffix) ? mid.slice(0, -suffix.length) : m.id;
}

function hasOpenOverlay(...flags: boolean[]) {
  return flags.some(Boolean);
}

function Workspace({ settings, onSettings }: { settings: Settings; onSettings: (s: Settings) => void }) {
  const { t, lang } = useT();
  const toast = useToast();

  const [accounts, setAccounts] = useState<Account[]>([]);
  const [folders, setFolders] = useState<Folder[]>([]);
  const [snoozedCount, setSnoozedCount] = useState(0);
  const [outbox, setOutbox] = useState<OutboxItem[]>([]);
  const [mailbox, setMailbox] = useState<MailboxRef>({ kind: "role", role: "inbox" });
  /** 正在播放收起动画的行 id */
  const [leaving, setLeaving] = useState<Set<Id>>(new Set());
  const [blockReq, setBlockReq] = useState<BlockRequest | null>(null);
  // 第 38 节：收件规则弹窗（阅读区「⋯ → 创建规则」、列表右键「创建规则…」经 mail:create-rule 事件打开）
  const [ruleReq, setRuleReq] = useState<RuleRequest | null>(null);
  /** 按日期归档的确认框（统计完数量后打开） */
  const [dateReq, setDateReq] = useState<(DateArchiveReq & { mailbox: MailboxRef }) | null>(null);
  const [search, setSearch] = useState("");
  /** 搜索页的账号筛选（undefined = 全部账号） */
  const [searchAccount, setSearchAccount] = useState<string | undefined>(undefined);
  const [unreadOnly, setUnreadOnly] = useState(false);
  // 列表视图「置顶在前」（默认开，记在本机 localStorage）
  const [pinnedFirst, setPinnedFirst] = useState(() => {
    try {
      return localStorage.getItem("100mail.pinnedFirst") !== "0";
    } catch {
      return true;
    }
  });
  useEffect(() => {
    try {
      localStorage.setItem("100mail.pinnedFirst", pinnedFirst ? "1" : "0");
    } catch {
      /* 隐私模式等情况下忽略 */
    }
  }, [pinnedFirst]);
  const [list, setList] = useState<ListResult & { loaded: boolean }>({ items: [], total: 0, loaded: false });
  // 头部计数用的「邮件数」（非会话数）：与按日期归档的计数口径一致（第三轮验收 3）
  const [msgTotal, setMsgTotal] = useState(0);
  const [loadingMore, setLoadingMore] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [activeId, setActiveId] = useState<Id | undefined>();
  const [activeSummary, setActiveSummary] = useState<MessageSummary | undefined>();
  const [thread, setThread] = useState<MessageDetail[] | null>(null);
  const [threadLoading, setThreadLoading] = useState(false);
  const [threadError, setThreadError] = useState<string | undefined>();
  const [remoteHtml, setRemoteHtml] = useState<Record<Id, string>>({});
  const [compose, setCompose] = useState<ComposeInitial | null>(null);
  // 快速回复小窗（round2 第 42 节）：内容由小窗组件持有，这里只存打开状态与取快照的句柄
  const [quick, setQuick] = useState<OpenQuick | null>(null);
  const quickHandle = useRef<(() => QuickState) | null>(null);
  const quickKeySeq = useRef(0);
  // 草稿箱里打开的草稿：在阅读区里用和写信窗口一样的表单编辑（发件账号、收件人联想、抄送、主题、格式栏）
  const [draftEditor, setDraftEditor] = useState<{ key: number; initial: ComposeInitial; draftId: Id; threadId: Id } | null>(null);
  /** 嵌入的写信表单的内容快照：有改动返回草稿，没改动返回 null */
  const draftSnap = useRef<(() => Draft | null) | null>(null);
  const quickSending = useRef(false);
  /** 可撤回的邮件队列：每封一条撤回条，各自倒计时 */
  const [undos, setUndos] = useState<{ item: OutboxItem; scheduled: boolean; totalMs: number }[]>([]);
  /** 阅读区重试计数：递增即重新加载会话 */
  const [reloadNonce, setReloadNonce] = useState(0);
  const [snoozeMenu, setSnoozeMenu] = useState<{ ids: MessageSummary[]; rect: DOMRect } | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  // 通讯录：打开时中间和右边两栏换成联系人列表 / 详情
  const [contactsOpen, setContactsOpen] = useState(false);
  // 新版本提醒：启动 15 秒后、之后每 12 小时查一次；跳过的版本不再提示（菜单「检查更新」仍会显示）
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [addOpen, setAddOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [layout, setLayout] = useState<Layout>(loadLayout);
  const [syncing, setSyncing] = useState(false);

  const searchRef = useRef<HTMLInputElement | null>(null);
  const reqSeq = useRef(0);
  const chordG = useRef(false);
  const chordTimer = useRef<number | undefined>(undefined);
  const refreshTimer = useRef<number | undefined>(undefined);
  const listRef = useRef(list);
  listRef.current = list;
  const selectedRef = useRef(selected);
  selectedRef.current = selected;

  // ---------------- 数据加载 ----------------
  const refreshFolders = useCallback(async () => {
    try {
      const [fs, snoozed, ob] = await Promise.all([
        api.listFolders(),
        api.listMessages({ mailbox: { kind: "snoozed" }, offset: 0, limit: 1, threaded: false }),
        api.listOutbox(),
      ]);
      setFolders(fs);
      setSnoozedCount(snoozed.total);
      setOutbox(ob.filter((x) => x.status !== "sent"));
    } catch (e) {
      toast.push(t("loadFailed", { e: String(e) }), "error");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 搜索时范围是全部邮件（第三轮 §29），可按账号筛选；否则是当前视图
  const qMailbox = useMemo<MailboxRef>(
    () => (search.trim() ? { kind: "everything", accountId: searchAccount } : mailbox),
    [mailbox, search, searchAccount],
  );

  const fetchPage = useCallback(
    async (offset: number, limit: number = PAGE) => {
      return api.listMessages({
        mailbox: qMailbox,
        search: search.trim() || undefined,
        unreadOnly: unreadOnly || undefined,
        offset,
        limit,
        threaded: settings.threaded,
      });
    },
    [qMailbox, search, unreadOnly, settings.threaded],
  );

  const refreshList = useCallback(async (): Promise<MessageSummary[] | undefined> => {
    if (mailbox.kind === "scheduled") {
      setList({ items: [], total: 0, loaded: true });
      setMsgTotal(0);
      return [];
    }
    const seq = ++reqSeq.current;
    try {
      // 保留已经「加载更多」载入的条数，刷新不能把滚动位置截回第一页
      const want = Math.max(PAGE, listRef.current.items.length);
      const [res, msgs] = await Promise.all([
        fetchPage(0, want),
        api.listMessages({
          mailbox: qMailbox,
          search: search.trim() || undefined,
          unreadOnly: unreadOnly || undefined,
          offset: 0,
          limit: 1,
          threaded: false,
        }),
      ]);
      if (seq !== reqSeq.current) return;
      setList({ items: res.items, total: res.total, loaded: true });
      setMsgTotal(msgs.total);
      // 清理已经不在列表里的选中项，否则会残留「选择模式」
      const visible = new Set(res.items.map((x) => x.id));
      setSelected((prev) => {
        const next = new Set([...prev].filter((id) => visible.has(id)));
        return next.size === prev.size ? prev : next;
      });
      setActiveSummary((prev) => (prev ? res.items.find((x) => x.id === prev.id) ?? prev : prev));
      return res.items;
    } catch (e) {
      if (seq === reqSeq.current) {
        setList((l) => ({ ...l, loaded: true }));
        toast.push(t("loadFailed", { e: String(e) }), "error");
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fetchPage, mailbox.kind, qMailbox]);

  // 切换视图 / 搜索 / 过滤 时重新加载（搜索防抖）
  const firstLoad = useRef(true);
  useEffect(() => {
    const delay = firstLoad.current ? 0 : search ? 180 : 0;
    firstLoad.current = false;
    const timer = window.setTimeout(() => {
      setSelected(new Set());
      void refreshList();
    }, delay);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mailbox, search, searchAccount, unreadOnly, settings.threaded]);

  const loadMore = useCallback(async () => {
    if (loadingMore || list.items.length >= list.total || mailbox.kind === "scheduled") return;
    setLoadingMore(true);
    // 记下发起时的查询代数：期间若刷新或切换了视图，丢弃这页，避免把旧视图的邮件拼进新列表
    const gen = reqSeq.current;
    try {
      const res = await fetchPage(list.items.length);
      if (gen !== reqSeq.current) return;
      setList((l) => {
        const seen = new Set(l.items.map((x) => x.id));
        return { ...l, items: [...l.items, ...res.items.filter((x) => !seen.has(x.id))], total: res.total };
      });
    } catch (e) {
      toast.push(t("loadFailed", { e: String(e) }), "error");
    } finally {
      setLoadingMore(false);
    }
  }, [fetchPage, list.items.length, list.total, loadingMore, mailbox.kind, t, toast]);

  const refreshAccounts = useCallback(async () => {
    try {
      setAccounts(await api.listAccounts());
    } catch (e) {
      toast.push(String(e), "error");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    void refreshAccounts();
    void refreshFolders();
  }, [refreshAccounts, refreshFolders]);

  // 事件回调里始终调用最新的刷新函数（避免闭包里拿到旧视图的 mailbox）
  const refreshListRef = useRef(refreshList);
  refreshListRef.current = refreshList;
  const refreshFoldersRef = useRef(refreshFolders);
  refreshFoldersRef.current = refreshFolders;

  // 发送结果单独订阅、只装一次：放在下面那个依赖列表的 effect 里时，列表一刷新（发信后正好要刷新）就会重新订阅，
  // Tauri 的 listen 是异步的，「已发出」事件正好落在重新订阅的空当里就丢了——成功提示时有时无、发送中的状态栏不消失
  const tRef = useRef(t);
  tRef.current = t;
  const toastRef = useRef(toast);
  toastRef.current = toast;
  // 已有结果（发出 / 撤回）的邮件：直接发送时结果可能比 sendMail 返回还早到，那时就不再加「正在发送」状态栏
  const finishedSends = useRef(new Set<string>());
  useEffect(
    () =>
      api.onOutbox((item) => {
        if (item.status === "sent" || item.status === "cancelled") finishedSends.current.add(item.id);
        if (item.status === "cancelled") {
          // 撤回不是发送失败：直接从发件箱和撤回条移除，不弹提示
          setOutbox((list) => list.filter((x) => x.id !== item.id));
          setUndos((us) => us.filter((u) => u.item.id !== item.id));
          return;
        }
        setOutbox((list) => {
          const rest = list.filter((x) => x.id !== item.id);
          return item.status === "sent" ? rest : [...rest, item];
        });
        if (item.status === "sent") {
          setUndos((us) => us.filter((u) => u.item.id !== item.id));
          toastRef.current.push(tRef.current("sendSucceeded"), "success", undefined, 2600);
          void refreshFoldersRef.current();
        } else if (item.status === "failed") {
          setUndos((us) => us.map((u) => (u.item.id === item.id ? { ...u, item } : u)));
          toastRef.current.push(tRef.current("sendFailed", { e: item.error ?? "" }), "error", {
            label: tRef.current("retrySend"),
            run: () => api.retrySend(item.id).catch((e) => toastRef.current.push(String(e), "error")),
          }, 0);
        } else {
          setUndos((us) => us.map((u) => (u.item.id === item.id ? { ...u, item } : u)));
        }
      }),
    [],
  );

  // ---------------- 事件订阅 ----------------
  useEffect(() => {
    // 合并短时间内的多次变更事件；不在 effect 清理时取消，否则重新订阅会吞掉已排队的刷新（已发送邮件不出现）
    const scheduleRefresh = () => {
      window.clearTimeout(refreshTimer.current);
      refreshTimer.current = window.setTimeout(() => {
        void refreshFoldersRef.current();
        void refreshListRef.current();
        // 打开中的会话也要重新拉取：草稿发出、被删除后，阅读区里的草稿卡片要跟着消失
        setReloadNonce((n) => n + 1);
      }, 120);
    };
    const offs = [
      api.onAccounts((accs) => {
        setAccounts(accs);
        void refreshFolders();
      }),
      api.onChanged((_p: ChangedPayload) => scheduleRefresh()),
      api.onNewMail((p) => {
        const acc = accounts.find((a) => a.id === p.accountId);
        if (settings.notifications) {
          toast.push(t("newMailToast", { n: p.count, a: acc?.displayName ?? "" }), "info", {
            label: t("all"),
            run: () => {
              setMailbox({ kind: "role", role: "inbox" });
            },
          });
        }
        scheduleRefresh();
      }),
      api.onOpFailed((p) => toast.push(t("opFailed", { e: p.message }), "error")),
      api.onBlocked((p) => {
        toast.push(t("blockedToast", { n: p.count }), "info", undefined, 3200);
        scheduleRefresh();
      }),
    ];
    return () => {
      offs.forEach((off) => off());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refreshFolders, refreshList, settings.notifications, accounts.length]);

  useEffect(() => () => window.clearTimeout(refreshTimer.current), []);

  // ---------------- 阅读区：加载会话 ----------------
  useEffect(() => {
    if (!activeId || !activeSummary) {
      setThread(null);
      return;
    }
    let cancelled = false;
    setThreadLoading(true);
    setThreadError(undefined);
    // 关闭「按会话显示邮件」后，阅读区也只显示打开的这一封，不再把同一会话的其它邮件拼在一起
    const load = settings.threaded
      ? api.getThread(activeSummary.threadId)
      : api.getMessage(activeSummary.id).then((m) => [m]);
    load
      .then((msgs) => {
        if (!cancelled) setThread(msgs.length ? msgs : null);
      })
      .catch((e) => {
        if (!cancelled) setThreadError(String(e));
      })
      .finally(() => {
        if (!cancelled) setThreadLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeId, activeSummary?.threadId, activeSummary?.id, reloadNonce, settings.threaded]);

  // ---------------- 列表操作 ----------------
  const patchItems = (ids: Id[], patch: Partial<MessageSummary>) => {
    const set = new Set(ids);
    setList((l) => ({ ...l, items: l.items.map((x) => (set.has(x.id) ? { ...x, ...patch } : x)) }));
    setActiveSummary((a) => (a && set.has(a.id) ? { ...a, ...patch } : a));
  };

  const removeItems = (ids: Id[]) => {
    const set = new Set(ids);
    setList((l) => {
      const removed = l.items.filter((x) => set.has(x.id)).length;
      return { ...l, items: l.items.filter((x) => !set.has(x.id)), total: Math.max(0, l.total - removed) };
    });
    setMsgTotal((n) => Math.max(0, n - ids.length));
    setSelected((s) => {
      const next = new Set(s);
      ids.forEach((id) => next.delete(id));
      return next;
    });
  };

  /** 会话视图下，行的操作作用于整个会话（同一文件夹内的邮件）；关闭会话视图时只作用于这一封。 */
  const expandIds = async (items: MessageSummary[]): Promise<Id[]> => {
    const out = new Set<Id>();
    // 关闭「按会话显示」后列表是一封一行，操作也只应作用于这一行；
    // 否则删/移一封会让同一会话里的其它邮件（比如同一封邮件的两份副本）跟着一起动。
    if (!settings.threaded) {
      items.forEach((m) => out.add(m.id));
      return [...out];
    }
    await Promise.all(
      items.map(async (m) => {
        if (m.threadCount > 1) {
          try {
            const msgs = await api.getThread(m.threadId);
            msgs.filter((x) => x.folderId === m.folderId).forEach((x) => out.add(x.id));
            out.add(m.id);
            return;
          } catch {
            /* fall through */
          }
        }
        out.add(m.id);
      }),
    );
    return [...out];
  };

  const selectedItems = (): MessageSummary[] => {
    const sel = selectedRef.current;
    if (sel.size) return listRef.current.items.filter((x) => sel.has(x.id));
    return [];
  };

  /** 当前作用对象：多选 > 阅读的邮件 */
  const targets = (): MessageSummary[] => {
    const s = selectedItems();
    if (s.length) return s;
    if (activeSummary) return [activeSummary];
    return [];
  };

  const nextAfter = (ids: Id[]): MessageSummary | undefined => {
    const items = listRef.current.items;
    const idx = items.findIndex((x) => x.id === activeId);
    if (idx < 0 || !ids.includes(activeId!)) return undefined;
    return items.slice(idx + 1).find((x) => !ids.includes(x.id)) ?? items.slice(0, idx).reverse().find((x) => !ids.includes(x.id));
  };

  const afterRemove = (ids: Id[], removed?: MessageSummary[]) => {
    // 正在编辑的草稿被删除/移走/归档：直接丢弃编辑内容，不能走 closeQuick 的自动保存，
    // 否则刚删掉的草稿会被编辑器又存回服务器，看起来就是“删了又回来”。
    const draftsFolder = activeSummary && folders.find((f) => f.id === activeSummary.folderId)?.role === "drafts";
    const editedDraftRemoved =
      quick?.seed.kind === "draft" &&
      draftsFolder &&
      (ids.includes(activeId ?? "") ||
        (settings.threaded && !!removed?.some((x) => x.threadId === activeSummary?.threadId)));
    if (editedDraftRemoved) {
      quickHandle.current = null;
      setQuick(null);
    }
    if (draftEditor && draftsFolder && ids.includes(activeId ?? "")) {
      draftSnap.current = null;
      setDraftEditor(null);
    }
    if (activeId && ids.includes(activeId)) {
      // 草稿箱里删掉一封草稿后不要自动打开下一封（下一封可能内容一样，看起来像“删了又回来”），
      // 直接回到「选择一封邮件开始阅读」。
      if (draftsFolder) {
        setActiveId(undefined);
        setActiveSummary(undefined);
        return;
      }
      const next = nextAfter(ids);
      if (next) openMessage(next);
      else {
        setActiveId(undefined);
        setActiveSummary(undefined);
      }
    }
  };

  /** 本地草稿只支持删除/编辑/发送：归档、移动、标记已读等对草稿没有意义 */
  const allLocalDrafts = (items: MessageSummary[]) => items.length > 0 && items.every((m) => m.id.startsWith("local:"));

  const doArchive = async (items: MessageSummary[]) => {
    if (!items.length || allLocalDrafts(items)) return;
    // 先播放收起动画并选中下一封，再展开会话（展开可能要下载整段会话的正文，不能让界面等待）
    const top = items.map((x) => x.id);
    afterRemove(top, items);
    setLeaving((prev) => new Set([...prev, ...top]));
    window.setTimeout(() => {
      removeItems(top);
      setLeaving((prev) => new Set([...prev].filter((id) => !top.includes(id))));
    }, 220);
    try {
      const ids = await expandIds(items);
      await api.archive(ids);
      void refreshFolders();
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
      void refreshList();
    }
  };

  const doBlock = (items: MessageSummary[], scope?: BlockScope) => {
    if (!items.length) return;
    setBlockReq({ ids: items.map((x) => x.id), accountId: items[0].accountId, from: addressLabel(items[0].from), initialScope: scope });
  };

  /** 新建规则并处理了已收到的邮件后刷新列表：正在看的邮件被规则移走时，像归档一样打开下一封，
   *  否则阅读区还停在已经不在这里的邮件上，会提示「邮件不存在或已删除」。 */
  const refreshAfterRule = async () => {
    const before = listRef.current.items;
    const cur = activeId;
    const items = await refreshList();
    if (!items || !cur || items.some((x) => x.id === cur)) return;
    const idx = before.findIndex((x) => x.id === cur);
    const still = new Set(items.map((x) => x.id));
    const next =
      idx < 0
        ? undefined
        : before.slice(idx + 1).find((x) => still.has(x.id)) ?? before.slice(0, idx).reverse().find((x) => still.has(x.id));
    const target = next && items.find((x) => x.id === next.id);
    if (target) openMessage(target);
    else {
      setActiveId(undefined);
      setActiveSummary(undefined);
    }
  };

  const afterBlock = (ids: Id[]) => {
    // 拉黑时勾选了「处理已有邮件」：从列表移除这些邮件
    const set = new Set(ids);
    if (activeId && set.has(activeId)) {
      setActiveId(undefined);
      setActiveSummary(undefined);
    }
    removeItems(ids.filter((id) => listRef.current.items.some((x) => x.id === id)));
    void refreshFolders();
    void refreshList();
  };

  const doTrash = async (items: MessageSummary[]) => {
    if (!items.length) return;
    const top = items.map((x) => x.id);
    afterRemove(top, items);
    removeItems(top);
    try {
      const ids = await expandIds(items);
      await api.trash(ids);
      toast.push(t("toolTrash"), "info", undefined, 2000);
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
      void refreshList();
    }
  };

  const doSpam = async (items: MessageSummary[]) => {
    if (!items.length || allLocalDrafts(items)) return;
    const top = items.map((x) => x.id);
    afterRemove(top, items);
    removeItems(top);
    try {
      const ids = await expandIds(items);
      await api.markSpam(ids);
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
      void refreshList();
    }
  };

  const doSnooze = async (items: MessageSummary[], until: number | undefined) => {
    if (!items.length || allLocalDrafts(items)) return;
    const top = items.map((x) => x.id);
    if (until) {
      afterRemove(top, items);
      removeItems(top);
      try {
        const ids = await expandIds(items);
        await api.snooze(ids, until);
        toast.push(`${t("snoozedToast")} · ${formatDateTime(until, lang)}`, "success");
        void refreshFolders();
      } catch (e) {
        toast.push(t("opFailed", { e: String(e) }), "error");
        void refreshList();
      }
    } else {
      try {
        const ids = await expandIds(items);
        await api.unsnooze(ids);
        void refreshList();
        void refreshFolders();
      } catch (e) {
        toast.push(t("opFailed", { e: String(e) }), "error");
      }
    }
  };

  const doToggleStar = async (items: MessageSummary[]) => {
    if (!items.length || allLocalDrafts(items)) return;
    const want = !items[0].flagged;
    patchItems(items.map((x) => x.id), { flagged: want });
    try {
      await api.setFlagged(items.map((x) => x.id), want);
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
      void refreshList();
    }
  };

  const doTogglePin = async (items: MessageSummary[]) => {
    if (!items.length || allLocalDrafts(items)) return;
    const want = !items[0].pinned;
    // 会话的置顶状态是「任一邮件置顶」，所以要对整个会话（同文件夹）统一设置
    const ids = await expandIds(items);
    patchItems(ids, { pinned: want });
    try {
      await api.setPinned(ids, want);
      void refreshList();
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
      void refreshList();
    }
  };

  const doSetSeen = async (items: MessageSummary[], seen: boolean) => {
    if (!items.length || allLocalDrafts(items)) return;
    const ids = await expandIds(items);
    patchItems(ids, { seen });
    try {
      await api.setSeen(ids, seen);
      void refreshFolders();
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
    }
  };

  const doMove = async (items: MessageSummary[], folderId: Id) => {
    if (!items.length || allLocalDrafts(items)) return;
    const top = items.map((x) => x.id);
    afterRemove(top, items);
    removeItems(top);
    try {
      const ids = await expandIds(items);
      await api.moveMessages(ids, folderId);
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
      void refreshList();
    }
  };

  /** 按日期归档：先统计数量（范围是当前视图，含未加载的邮件）→ 确认框 → 执行后出撤销条 */
  const requestArchiveByDate = async (req: DateArchiveRequest) => {
    api.frontendLog(`click:archive-by-date-ask ${req.desc} after=${req.range.after ?? "-"} before=${req.range.before ?? "-"}`);
    try {
      const c = await api.countByDate(mailbox, req.range, true);
      if (c.count === 0) {
        toast.push(t("dateArchiveNone"), "info", undefined, 2600);
        return;
      }
      setDateReq({ mailbox, range: req.range, desc: req.desc, count: c.count, skippedPinned: c.skippedPinned });
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
    }
  };

  const confirmArchiveByDate = async () => {
    const req = dateReq;
    if (!req) return;
    setDateReq(null);
    api.frontendLog(`click:archive-by-date ${req.desc} after=${req.range.after ?? "-"} before=${req.range.before ?? "-"} count=${req.count}`);
    // 和单封归档一样先从列表拿掉：正在看的那封在范围里就换到下一封，
    // 否则阅读区还拿着已移走的旧 id 重新加载，报「邮件不存在或已删除」
    const inRange = (m: MessageSummary) =>
      !m.pinned && (req.range.after === undefined || m.date >= req.range.after) && (req.range.before === undefined || m.date < req.range.before);
    const gone = listRef.current.items.filter(inRange);
    const goneIds = gone.map((m) => m.id);
    if (goneIds.length) {
      afterRemove(goneIds, gone);
      removeItems(goneIds);
    }
    try {
      const r = await api.archiveByDate(req.mailbox, req.range, true);
      api.frontendLog(`archive-by-date done moved=${r.moved}`);
      if (r.moved > 0) toast.push(t("archivedLabel", { n: r.moved }), "success", undefined, 2600);
      else toast.push(t("dateArchiveNone"), "info", undefined, 2600);
      void refreshList();
      void refreshFolders();
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
      void refreshList();
    }
  };

  // ---------------- 打开邮件 ----------------
  const openMessage = (m: MessageSummary) => {
    const folder = folders.find((f) => f.id === m.folderId);
    api.frontendLog(`click:open ${m.id} folder=${m.folderId} role=${folder?.role ?? "?"} thread=${m.threadId}`);
    if (folder?.role === "drafts") {
      void openDraft(m.id);
      return;
    }
    setActiveId(m.id);
    setActiveSummary(m);
    if (settings.markReadOnOpen && !m.seen) {
      patchItems([m.id], { seen: true });
      // 会话里的其它未读（含重复副本）一起标已读，否则侧栏还留着未读数
      expandIds([m])
        .then((ids) => api.setSeen(ids, true))
        .then(() => refreshFolders())
        .catch(() => {});
    }
  };

  // 点系统通知（后端已显示主窗口）：切到统一收件箱（已在能看到这封信的视图里则不动），清掉搜索和未读过滤，再打开正文
  const openFromNotification = async (p: OpenMessagePayload) => {
    setSearch("");
    setUnreadOnly(false);
    setMailbox((cur) =>
      cur.kind === "role" && cur.role === "inbox" && (!cur.accountId || cur.accountId === p.accountId)
        ? cur
        : { kind: "role", role: "inbox" },
    );
    try {
      openMessage(await api.getMessage(p.messageId));
    } catch (e) {
      api.frontendLog(`打开通知邮件失败：${String(e)}`);
      toast.push(t("loadFailed", { e: String(e) }), "error");
    }
  };
  const openFromNotificationRef = useRef(openFromNotification);
  openFromNotificationRef.current = openFromNotification;
  useEffect(() => api.onOpenMessage((p) => void openFromNotificationRef.current(p)), []);

  const openDraft = async (id: Id) => {
    try {
      const m = await api.getMessage(id);
      api.frontendLog(`click:draft-loaded ${id} draftId=${draftIdOf(m)} thread=${m.threadId} quick=${quick?.seed.draftId ?? "-"}`);
      // 100mail 上传的草稿带本地草稿 id：本地记录才是准的（服务器副本可能带旧的占位收件人）
      const localId = draftIdOf(m);
      const local = localId !== m.id ? await api.getDraft(localId).catch(() => null) : null;
      // 草稿不再弹中间写信窗口：选中它，用阅读区右侧的回复编辑器打开
      setActiveId(id);
      setActiveSummary(listRef.current.items.find((x) => x.id === id) ?? m);
      openDraftEditor(m, local);
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
    }
  };

  // ---------------- 发送 / 撤回 ----------------
  /** 草稿箱打开草稿：阅读区里换成写信表单。切到别的草稿前，上一封有改动就先保存 */
  const openDraftEditor = (m: MessageDetail, local: Draft | null) => {
    const draftId = draftIdOf(m);
    if (draftEditor?.draftId === draftId) return;
    // 服务器草稿的附件不能还原成本地文件：明确提示。本地草稿的附件路径都还在，不提示。
    if (!local && !m.id.startsWith("local:") && m.attachments.some((a) => !a.inline)) {
      toast.push(t("draftAttachmentsLost"), "info", undefined, 7000);
    }
    if (quick) closeQuick();
    if (draftEditor) closeDraftEditor();
    const draft: Draft = {
      id: draftId,
      accountId: local?.accountId ?? m.accountId,
      to: local ? local.to : m.to,
      cc: local ? local.cc : m.cc,
      bcc: local ? local.bcc : m.bcc,
      subject: local?.subject ?? m.subject,
      html: local?.html ?? m.html ?? "",
      text: local ? local.text : m.text,
      attachments: local?.attachments ?? [],
      inReplyTo: local?.inReplyTo ?? m.inReplyTo,
      references: local?.references ?? m.references,
      replyToMessageId: local?.replyToMessageId ?? replyOriginOf(m),
    };
    setDraftEditor({
      key: ++quickKeySeq.current,
      // prebuilt：草稿正文已含签名与引用，原样放进编辑器
      initial: { mode: "draft", draft, bodyHtml: draft.html, prebuilt: true },
      draftId,
      threadId: m.threadId,
    });
  };

  /** 关闭嵌入的草稿编辑：有改动就保存（和快速回复小窗「关闭即保存」一致） */
  const closeDraftEditor = () => {
    const snap = draftSnap.current?.() ?? null;
    draftSnap.current = null;
    setDraftEditor(null);
    if (!snap) return;
    api
      .saveDraft(snap)
      .then(() => {
        void refreshFolders();
        void refreshList();
      })
      .catch((e) => toast.push(t("opFailed", { e: String(e) }), "error"));
  };

  const sendDraft = async (draft: Draft, sendAt?: number): Promise<boolean> => {
    try {
      const item = await api.sendMail(draft, sendAt);
      const scheduled = sendAt !== undefined && sendAt - Date.now() > 60_000;
      setCompose(null);
      if (scheduled || settings.undoSendSeconds > 0) {
        setUndos((us) => [...us, { item, scheduled, totalMs: settings.undoSendSeconds * 1000 }]);
      } else {
        // 直接发送（没有撤回时间）：底部显示「正在发送…」，发出后换成「邮件已发出」提示，失败时变成可重发的错误条
        if (!finishedSends.current.has(item.id)) {
          setUndos((us) =>
            us.some((u) => u.item.id === item.id) ? us : [...us, { item: { ...item, status: "sending" }, scheduled: false, totalMs: 0 }],
          );
        }
        // 兜底：两分钟还没收到结果（比如事件丢了）就收起，失败的留着
        window.setTimeout(
          () => setUndos((us) => us.filter((u) => !(u.item.id === item.id && u.item.status === "sending"))),
          120_000,
        );
      }
      if (scheduled) {
        // 定时发送只是一条确认，6 秒后自动收起，避免挡住阅读区按钮；失败状态由定时发送列表显示
        window.setTimeout(() => setUndos((us) => us.filter((u) => !(u.item.id === item.id && u.item.status !== "failed"))), 6000);
      }
      setOutbox((l) => [...l.filter((x) => x.id !== item.id), item]);
      if (scheduled) toast.push(t("scheduledFor", { t: formatDateTime(item.sendAt, lang) }), "success");
      void refreshList();
      return true;
    } catch (e) {
      toast.push(t("sendFailed", { e: String(e) }), "error");
      return false;
    }
  };

  const undoSend = async (id: Id) => {
    try {
      const draft = await api.cancelSend(id);
      setUndos((us) => us.filter((u) => u.item.id !== id));
      setCompose({ mode: "draft", draft, bodyHtml: draft.html });
      void refreshFolders();
    } catch (e) {
      toast.push(`${t("undoFailed")}：${String(e)}`, "error");
      setUndos((us) => us.filter((u) => u.item.id !== id));
    }
  };

  // ---------------- 写信入口 ----------------
  const defaultAccountId = (): Id => {
    if (mailbox.kind === "folder") {
      const f = folders.find((x) => x.id === mailbox.folderId);
      if (f) return f.accountId;
    }
    if ((mailbox.kind === "role" || mailbox.kind === "pinned") && mailbox.accountId) return mailbox.accountId;
    if (activeSummary) return activeSummary.accountId;
    return accounts[0]?.id ?? "";
  };

  const openCompose = () => {
    if (!accounts.length) {
      setAddOpen(true);
      return;
    }
    setCompose({
      mode: "new",
      bodyHtml: "",
      draft: { accountId: defaultAccountId(), to: [], cc: [], bcc: [], subject: "", html: "", attachments: [], references: [] },
    });
  };

  /** 第 15 节「重新发送」：已发送邮件用原内容、原收件人打开新写信窗口（主题不加 Fwd:） */
  const openResend = (m: MessageDetail) => {
    setCompose({
      mode: "new",
      bodyHtml: m.html ?? "",
      forwardedAttachments: m.attachments as Attachment[],
      draft: {
        accountId: m.accountId,
        to: m.to,
        cc: m.cc,
        bcc: m.bcc,
        subject: m.subject,
        html: "",
        attachments: [],
        references: [],
        forwardAttachmentsFrom: m.attachments.length ? m.id : undefined,
      },
    });
  };

  // ---------------- 快速回复小窗（round2 第 42 节）----------------
  const draftFolderIds = useMemo(() => new Set(folders.filter((f) => f.role === "drafts").map((f) => f.id)), [folders]);

  /** 回复 / 快速回复以「会话里最新一封非草稿邮件」为准：草稿不是对方来信 */
  const latestDetail = (): MessageDetail | undefined => {
    if (!thread) return undefined;
    for (let i = thread.length - 1; i >= 0; i--) if (!draftFolderIds.has(thread[i].folderId)) return thread[i];
    return undefined;
  };

  /** 回复目标：会话里最新的「对方来信」。最新一封是自己发的就往上找，
   *  避免回复自己刚发出去的那封（收件人变成自己）。整个会话都是自己发的才退回最新一封。 */
  const replyTarget = (): MessageDetail | undefined => {
    if (!thread) return undefined;
    const mine = new Set(accounts.map((a) => a.email.toLowerCase()));
    let latest: MessageDetail | undefined;
    for (let i = thread.length - 1; i >= 0; i--) {
      const t = thread[i];
      if (draftFolderIds.has(t.folderId)) continue;
      if (!mine.has(t.from.email.toLowerCase())) return t;
      latest ??= t;
    }
    return latest;
  };

  /** 回复 / 回复全部 / 转发的小窗初始内容（收件人、主题、引用、签名沿用原来的规则） */
  const seedReply = (kind: "reply" | "reply-all" | "forward", m: MessageDetail): QuickState => {
    const mine = accounts.map((a) => a.email.toLowerCase());
    const fwd = kind === "forward";
    const reply = m.replyTo.length ? m.replyTo : [m.from];
    const ccAll =
      kind === "reply-all"
        ? [...m.to, ...m.cc].filter((a) => !mine.includes(a.email.toLowerCase()) && !reply.some((r) => sameAddress(r, a)))
        : [];
    const sig = signatureHtml(accounts.find((a) => a.id === m.accountId)?.signature ?? "");
    return {
      kind,
      threadId: m.threadId,
      sig,
      text: "",
      tail: `<div class="signature">${sig}</div>${quoteBlock(addressLabel(m.from), formatFullDate(m.date, lang), m.html ?? "", m.text, lang)}`,
      base: {
        accountId: m.accountId,
        to: fwd ? [] : reply,
        cc: fwd ? [] : ccAll,
        bcc: [],
        subject: fwd ? fwdSubject(m.subject) : reSubject(m.subject),
        html: "",
        attachments: [],
        inReplyTo: fwd ? undefined : m.messageIdHeader,
        references: fwd ? [] : [...m.references, ...(m.messageIdHeader ? [m.messageIdHeader] : [])],
        replyToMessageId: fwd ? undefined : m.id,
        forwardAttachmentsFrom: fwd && m.attachments.length ? m.id : undefined,
      },
      forwardedAttachments: fwd ? m.attachments : undefined,
    };
  };

  /** 草稿回复的原邮件：同一会话里 messageIdHeader 与草稿的 inReplyTo 相同的那封（用于发送时归入会话、标记已回复） */
  const replyOriginOf = (m: MessageDetail): Id | undefined =>
    m.inReplyTo ? thread?.find((x) => !draftFolderIds.has(x.folderId) && x.messageIdHeader === m.inReplyTo)?.id : undefined;

  /** 编辑已有草稿：正文文字放进小窗，签名与引用原样保留 */
  const seedDraftEdit = (m: MessageDetail): QuickState => {
    const { text, html, tail } = quickFromDraftHtml(m.html ?? "", m.text ?? "");
    const localId = draftIdOf(m);
    return {
      kind: "draft",
      threadId: m.threadId,
      draftId: localId,
      text,
      html,
      tail,
      base: {
        accountId: m.accountId,
        to: m.to,
        cc: m.cc,
        bcc: m.bcc,
        subject: m.subject,
        html: "",
        attachments: [],
        inReplyTo: m.inReplyTo,
        references: m.references,
        replyToMessageId: replyOriginOf(m),
      },
    };
  };

  /** 打开小窗（回复 / 回复全部 / 转发 / 工具栏快速回复 / 快捷键 r a f）；已经打开时只把焦点放回正文 */
  const openQuickFor = (kind: "reply" | "reply-all" | "forward") => {
    // 转发取最新一封；回复/回复全部取最新的对方来信（否则刚发完再按 r 会回复自己）
    const m = kind === "forward" ? latestDetail() : replyTarget();
    if (!m) return;
    if (quick) {
      window.dispatchEvent(new Event(QUICK_FOCUS_EVENT));
      return;
    }
    const seed = seedReply(kind, m);
    // 设置 → 回复邮件默认打开方式 = 写信窗口：直接打开完整写信窗口（与小窗「弹出」得到的一样）
    if (settings?.replyView === "window") {
      setCompose({
        mode: kind === "forward" ? "forward" : "reply",
        draft: quickDraft(seed),
        bodyHtml: quickHtml(seed),
        prebuilt: true,
        forwardedAttachments: seed.forwardedAttachments,
      });
      return;
    }
    setQuick({ key: ++quickKeySeq.current, seed });
  };

  /** 保存小窗草稿：新回复没写内容不存；编辑已有草稿没改动也不存（否则一开一关就多一份副本） */
  const saveQuickDraft = async (q: QuickState) => {
    if (!q.draftId && !hasQuickContent(q)) return;
    if (q.draftId && quick && quickUnchanged(q, quick.seed)) return;
    try {
      await api.saveDraft(quickDraft(q));
      void refreshFolders();
      void refreshList();
      setReloadNonce((n) => n + 1);
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
    }
  };

  /** 关闭小窗并存草稿（✕、Esc、切换会话、关闭阅读都走这里） */
  const closeQuick = () => {
    const snap = quickHandle.current?.();
    quickHandle.current = null;
    setQuick(null);
    if (snap) void saveQuickDraft(snap);
  };

  /** ⌘↵ / 纸飞机：直接发送（复用 sendDraft，无撤回等待以外的额外确认） */
  const sendQuickNow = async () => {
    const q = quickHandle.current?.();
    if (!q || quickSending.current) return;
    if (q.base.to.length === 0) {
      toast.push(t("noRecipient"), "error");
      return;
    }
    quickSending.current = true;
    try {
      const ok = await sendDraft(quickDraft(q));
      if (ok) {
        quickHandle.current = null;
        setQuick(null);
        void refreshFolders();
        setReloadNonce((n) => n + 1);
      }
    } finally {
      quickSending.current = false;
    }
  };

  /** 弹出到独立写信窗口（现有 Compose），带上已写内容；正文已含签名与引用，原样放入 */
  const popOutQuick = () => {
    const q = quickHandle.current?.();
    if (!q) return;
    quickHandle.current = null;
    setQuick(null);
    setCompose({
      mode: q.kind === "draft" ? "draft" : q.kind === "forward" ? "forward" : "reply",
      draft: quickDraft(q),
      bodyHtml: quickHtml(q),
      prebuilt: true,
      forwardedAttachments: q.forwardedAttachments,
    });
  };

  /** 会话里的草稿卡片：编辑 = 在小窗里继续写 */
  const editDraftCard = (m: MessageDetail) => {
    if (quick?.seed.draftId === draftIdOf(m)) {
      api.frontendLog(`click:draft-same ${draftIdOf(m)}（小窗已是这封，只聚焦）`);
      window.dispatchEvent(new Event(QUICK_FOCUS_EVENT));
      return;
    }
    // 服务器草稿的附件不能还原成本地文件：明确提示。本地草稿的附件路径都还在，不提示。
    if (!m.id.startsWith("local:") && m.attachments.some((a) => !a.inline)) {
      toast.push(t("draftAttachmentsLost"), "info", undefined, 7000);
    }
    if (quick) closeQuick();
    setQuick({ key: ++quickKeySeq.current, seed: seedDraftEdit(m) });
  };

  /** 草稿卡片「发送」：小窗正在编辑这封草稿时，就发小窗里的最新内容 */
  const sendDraftCard = async (m: MessageDetail) => {
    if (quick?.seed.draftId === draftIdOf(m)) return sendQuickNow();
    const id = draftIdOf(m);
    // 本地草稿以 drafts 表为准（带附件路径、最新的收件人和正文）
    const local = await api.getDraft(id).catch(() => null);
    // 旧版同步下来的服务器草稿：附件无法还原，改为在小窗里编辑后再发
    if (!local && m.attachments.some((a) => !a.inline)) return editDraftCard(m);
    const draft: Draft = local ?? {
      id,
      accountId: m.accountId,
      to: m.to,
      cc: m.cc,
      bcc: m.bcc,
      subject: m.subject,
      html: m.html ?? "",
      text: m.text,
      attachments: [],
      inReplyTo: m.inReplyTo,
      references: m.references,
      replyToMessageId: replyOriginOf(m),
    };
    if (draft.to.length === 0) {
      toast.push(t("noRecipient"), "error");
      return;
    }
    const ok = await sendDraft({
      ...draft,
      id,
      replyToMessageId: draft.replyToMessageId ?? replyOriginOf(m),
    });
    if (ok) {
      void refreshFolders();
      setReloadNonce((n) => n + 1);
    }
  };

  /** 草稿卡片「删除」：直接删除草稿（与草稿箱里的删除一致） */
  const deleteDraftCard = async (m: MessageDetail) => {
    const id = draftIdOf(m);
    // 同一封草稿的编辑器（可能是另一份服务器副本）先丢掉，绝不能随后又被自动保存回去
    if (quick?.seed.kind === "draft" && (quick.seed.draftId === id || quick.seed.threadId === m.threadId)) {
      quickHandle.current = null;
      setQuick(null);
    }
    try {
      if (id !== m.id) {
        await api.deleteDraft(id);
      } else {
        // 其它客户端建的草稿没有本地记录：直接删除服务器上的这一封
        await api.trash([m.id]);
      }
      if (activeId === m.id) {
        setActiveId(undefined);
        setActiveSummary(undefined);
      }
      void refreshFolders();
      void refreshList();
      setReloadNonce((n) => n + 1);
    } catch (e) {
      toast.push(t("opFailed", { e: String(e) }), "error");
    }
  };

  // 切换到别的会话（或关闭阅读）时，小窗自动存草稿并关闭
  useEffect(() => {
    if (quick && quick.seed.threadId !== activeSummary?.threadId) {
      api.frontendLog(`click:quick-auto-close seed=${quick.seed.threadId} active=${activeSummary?.threadId ?? "-"}`);
      closeQuick();
    }
    if (draftEditor && draftEditor.threadId !== activeSummary?.threadId) closeDraftEditor();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeSummary?.threadId]);

  const quickCtl: QuickCtl = {
    open: quick,
    handle: quickHandle,
    close: closeQuick,
    send: () => void sendQuickNow(),
    popOut: popOutQuick,
    expanded: settings?.replyView === "expanded",
  };

  // ---------------- 阅读区动作 ----------------
  const activeDetailTargets = (): MessageSummary[] => (activeSummary ? [activeSummary] : []);

  const readerActions: ReaderActions = {
    archive: () => doArchive(activeDetailTargets()),
    trash: () => doTrash(activeDetailTargets()),
    snooze: (rect) => activeSummary && setSnoozeMenu({ ids: [activeSummary], rect }),
    toggleStar: () => doToggleStar(activeDetailTargets()),
    togglePin: () => doTogglePin(activeDetailTargets()),
    markUnread: () => doSetSeen(activeDetailTargets(), false),
    toggleRead: () => activeSummary && doSetSeen([activeSummary], !activeSummary.seen),
    close: () => {
      setActiveId(undefined);
      setActiveSummary(undefined);
    },
    moveTo: (folderId) => doMove(activeDetailTargets(), folderId),
    spam: () => doSpam(activeDetailTargets()),
    block: (scope) => doBlock(activeDetailTargets(), scope),
    reply: (all) => openQuickFor(all ? "reply-all" : "reply"),
    forward: () => openQuickFor("forward"),
    resend: () => {
      const m = latestDetail();
      if (m) openResend(m);
    },
    openLink: (url) => {
      api.openLink(url).catch((e) => toast.push(String(e), "error"));
    },
    openAttachment: (msgId, att) => {
      api
        .openAttachment(msgId, att.id)
        .then(() => toast.push(t("attachmentOpened"), "success", undefined, 2200))
        .catch((e) => toast.push(String(e), "error"));
    },
    saveAttachment: async (msgId, att) => {
      try {
        const dest = await api.pickSavePath(att.filename);
        if (!dest) return;
        await api.saveAttachment(msgId, att.id, dest);
        toast.push(t("attachmentSaved"), "success", undefined, 2200);
      } catch (e) {
        toast.push(String(e), "error");
      }
    },
    loadRemote: async (msgId) => {
      try {
        const html = await api.loadRemoteImages(msgId);
        setRemoteHtml((r) => ({ ...r, [msgId]: html }));
      } catch (e) {
        toast.push(String(e), "error");
      }
    },
    alwaysLoadRemote: async (msgId) => {
      onSettings({ ...settings, loadRemoteImages: "always" });
      try {
        const html = await api.loadRemoteImages(msgId);
        setRemoteHtml((r) => ({ ...r, [msgId]: html }));
      } catch (e) {
        toast.push(String(e), "error");
      }
    },
    editDraft: (m) => editDraftCard(m),
    sendDraft: (m) => void sendDraftCard(m),
    deleteDraft: (m) => void deleteDraftCard(m),
    unsnooze: () => doSnooze(activeDetailTargets(), undefined),
  };

  const listActions: ListActions = {
    archive: (m) => doArchive([m]),
    trash: (m) => doTrash([m]),
    snooze: (m, rect) => setSnoozeMenu({ ids: [m], rect }),
    togglePin: (m) => doTogglePin([m]),
    toggleStar: (m) => doToggleStar([m]),
    toggleRead: (m) => doSetSeen([m], !m.seen),
    block: (m) => doBlock([m]),
    moveTo: (m, folderId) => void doMove([m], folderId),
  };

  const onRowClick = (m: MessageSummary, mods: { shift: boolean; toggle: boolean }) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (mods.shift && (selectedRef.current.size || activeId)) {
        const items = listRef.current.items;
        const anchor = items.findIndex((x) => x.id === (activeId ?? [...prev].slice(-1)[0]));
        const cur = items.findIndex((x) => x.id === m.id);
        if (anchor >= 0 && cur >= 0) {
          const [a, b] = anchor < cur ? [anchor, cur] : [cur, anchor];
          for (let i = a; i <= b; i++) next.add(items[i].id);
        } else next.add(m.id);
      } else if (mods.toggle) {
        // 普通点击只是打开邮件（当前项），第一次 ⌘ 多选时把当前项一并选中
        if (next.size === 0 && activeId && activeId !== m.id) next.add(activeId);
        if (next.has(m.id)) next.delete(m.id);
        else next.add(m.id);
      }
      return next;
    });
  };

  const batch = (action: "archive" | "trash" | "read" | "unread" | "star" | "snooze", rect?: DOMRect) => {
    const items = selectedItems();
    if (!items.length) return;
    if (action === "archive") void doArchive(items);
    else if (action === "trash") void doTrash(items);
    else if (action === "read") void doSetSeen(items, true);
    else if (action === "unread") void doSetSeen(items, false);
    else if (action === "star") void doToggleStar(items);
    else if (action === "snooze" && rect) setSnoozeMenu({ ids: items, rect });
  };

  // ---------------- 键盘快捷键 ----------------
  const overlayOpen = hasOpenOverlay(!!compose, settingsOpen, addOpen, !!snoozeMenu, !!blockReq || !!ruleReq, !!dateReq, shortcutsOpen);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (overlayOpen) return;
      if (e.metaKey && e.key === ",") {
        e.preventDefault();
        setSettingsOpen(true);
        return;
      }
      if (e.metaKey && e.shiftKey && e.key.toLowerCase() === "l") {
        e.preventDefault();
        toggleTheme();
        return;
      }
      if (e.metaKey && !e.altKey && !e.ctrlKey && (e.key === "=" || e.key === "+" || e.key === "-" || e.key === "0")) {
        e.preventDefault();
        const order: Settings["uiScale"][] = ["small", "standard", "large"];
        const cur = order.indexOf(settings.uiScale);
        const next = e.key === "0" ? "standard" : e.key === "-" ? order[Math.max(0, cur - 1)] : order[Math.min(2, cur + 1)];
        if (next !== settings.uiScale) onSettings({ ...settings, uiScale: next });
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (isTyping(e.target)) {
        if (e.key === "Escape") (e.target as HTMLElement).blur();
        return;
      }
      const items = listRef.current.items;
      const idx = items.findIndex((x) => x.id === activeId);
      const key = e.key;

      if (chordG.current) {
        chordG.current = false;
        window.clearTimeout(chordTimer.current);
        if (key === "i") {
          e.preventDefault();
          setMailbox({ kind: "role", role: "inbox" });
        }
        return;
      }

      const move = (next: MessageSummary | undefined) => {
        if (next) openMessage(next);
      };
      // ↑ / ↓ 固定为上一封 / 下一封（和 Spark 一样，不占用可自定义的 J / K），直接打开显示正文。
      // 不带 Shift：Shift+方向键留给系统（如阅读区选中文字）
      const arrow = !e.shiftKey && (key === "ArrowDown" ? "next" : key === "ArrowUp" ? "prev" : null);
      switch (arrow || (actionForKey(key) ?? key)) {
        case "next":
          e.preventDefault();
          move(items[Math.min(items.length - 1, idx + 1)] ?? items[0]);
          break;
        case "prev":
          e.preventDefault();
          move(items[Math.max(0, idx - 1)] ?? items[0]);
          break;
        case "open":
          if (!activeSummary && items[0]) openMessage(items[0]);
          break;
        case "archive":
          void doArchive(targets());
          break;
        case "block":
          doBlock(targets());
          break;
        case "delete":
          e.preventDefault();
          void doTrash(targets());
          break;
        case "star":
          void doToggleStar(targets());
          break;
        case "help":
          setShortcutsOpen(true);
          break;
        case "pin":
          void doTogglePin(targets());
          break;
        case "unread":
          if (activeSummary) void doSetSeen([activeSummary], !activeSummary.seen);
          break;
        case "snooze":
          if (activeSummary) {
            const el = document.querySelector<HTMLElement>(`[data-id="${activeSummary.id}"]`);
            const rect = el?.getBoundingClientRect() ?? new DOMRect(window.innerWidth / 2, 120, 0, 0);
            setSnoozeMenu({ ids: targets(), rect });
          }
          break;
        case "reply":
          // 不能让快捷键字符落进刚打开的小窗正文里
          e.preventDefault();
          readerActions.reply(false);
          break;
        case "replyAll":
          e.preventDefault();
          readerActions.reply(true);
          break;
        case "forward":
          e.preventDefault();
          readerActions.forward();
          break;
        case "compose":
          e.preventDefault();
          openCompose();
          break;
        case "search":
          e.preventDefault();
          // 列表头部的搜索收成图标：由 MessageList 监听此事件展开并聚焦
          window.dispatchEvent(new Event("mail:search"));
          break;
        case "g":
          chordG.current = true;
          window.clearTimeout(chordTimer.current);
          chordTimer.current = window.setTimeout(() => (chordG.current = false), 900);
          break;
        case "Escape":
          if (selectedRef.current.size) setSelected(new Set());
          break;
        default:
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  // ---------------- 布局拖拽 ----------------
  /**
   * 拖动分栏：
   * - 拖动中只改 .workspace 上的 CSS 变量（每帧一次），不重渲染整个界面，松手再写回 state；
   * - 指针捕获 + 拖动期间屏蔽正文 iframe 的鼠标事件，鼠标划过阅读区也不会「卡住」。
   */
  const startDrag = (edge: "sb" | "ls") => (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const handle = e.currentTarget;
    const ws = handle.closest<HTMLElement>(".workspace");
    if (!ws) return;
    handle.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const start = layout[edge];
    const clamp = (v: number) => (edge === "sb" ? Math.min(340, Math.max(180, v)) : Math.min(640, Math.max(280, v)));
    let value = start;
    let raf = 0;
    document.body.classList.add("col-resizing");
    handle.classList.add("dragging");
    const move = (ev: PointerEvent) => {
      value = clamp(start + ev.clientX - startX);
      if (!raf)
        raf = requestAnimationFrame(() => {
          raf = 0;
          ws.style.setProperty(`--${edge}`, `${value}px`);
        });
    };
    const up = () => {
      cancelAnimationFrame(raf);
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      document.body.classList.remove("col-resizing");
      handle.classList.remove("dragging");
      setLayout((l) => {
        const next = { ...l, [edge]: value };
        localStorage.setItem(LAYOUT_KEY, JSON.stringify(next));
        return next;
      });
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  };

  const autoCheckUpdate = settings.autoCheckUpdate !== false;
  useEffect(() => {
    if (!autoCheckUpdate) return;
    const run = () =>
      api
        .checkUpdate()
        .then((i) => {
          if (i.newer && localStorage.getItem(SKIP_UPDATE_KEY) !== i.latest) setUpdate(i);
        })
        .catch(() => {});
    const first = window.setTimeout(run, 15_000);
    const every = window.setInterval(run, 12 * 3600_000);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(every);
    };
  }, [autoCheckUpdate]);
  // 菜单「检查更新」：手动检查，结果用提示条告诉用户
  useEffect(
    () =>
      api.onCheckUpdate(() => {
        api
          .checkUpdate()
          .then((i) => {
            if (i.newer) setUpdate(i);
            else toastRef.current.push(tRef.current("updateLatest", { v: i.current }));
          })
          .catch((e) => toastRef.current.push(tRef.current("updateCheckFailed", { e: String(e) }), "error"));
      }),
    [],
  );

  // 第 8 轮 (4)：窗口拖动兜底（点过邮件正文 iframe 后仍能拖动顶部空白，见 windowDrag.ts）
  useEffect(() => installWindowDrag(), []);

  // 第 38 节：阅读区与列表的「创建规则」都通过这个窗口事件打开规则弹窗
  useEffect(() => {
    const onCreate = (e: Event) => {
      const m = (e as CustomEvent<MessageSummary>).detail;
      setRuleReq({ message: { accountId: m.accountId, from: m.from, subject: m.subject } });
    };
    window.addEventListener("mail:create-rule", onCreate);
    return () => window.removeEventListener("mail:create-rule", onCreate);
  }, []);

  // ---------------- 派生数据 ----------------
  // 第 37 节：停用账号的侧栏、角标、写信发件人都不含它（聚合视图与搜索由后端排除）
  const activeAccounts = useMemo(() => accounts.filter((a) => a.enabled), [accounts]);
  const activeFolders = useMemo(() => {
    const on = new Set(activeAccounts.map((a) => a.id));
    return folders.filter((f) => on.has(f.accountId));
  }, [folders, activeAccounts]);
  const unreadTotal = useMemo(() => activeFolders.filter((f) => f.role === "inbox").reduce((n, f) => n + f.unread, 0), [activeFolders]);
  // 第 32 节：程序坞图标角标 = 所有收件箱未读总数（0 时清除）。新邮件到达 / 读过邮件后 folders 刷新，角标跟着变
  useEffect(() => {
    if (!api.isTauri()) return;
    // 走 Rust 命令设置并写日志（原先前端直接调用，失败被吞掉，看不出原因）
    api.frontendLog(`角标：未读 ${unreadTotal}`);
    api.setDockBadge(unreadTotal).catch((e) => api.frontendLog(`程序坞角标设置失败：${String(e)}`));
  }, [unreadTotal]);
  const scheduledCount = outbox.filter((x) => x.status !== "sent" && x.sendAt - Date.now() > 60_000).length;
  const outboxFailed = outbox.filter((x) => x.status === "failed");
  const hasAccounts = accounts.length > 0;
  const syncingNow = syncing || accounts.some((a) => a.status === "syncing");

  const toggleTheme = () => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const isDark = settings.theme === "dark" || (settings.theme === "system" && mq.matches);
    onSettings({ ...settings, theme: isDark ? "light" : "dark" });
  };
  const isDarkNow = settings.theme === "dark" || (settings.theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);

  const listTitle = (() => {
    switch (mailbox.kind) {
      case "role": {
        const base = mailbox.role === "inbox" ? "unified" : mailbox.role === "sent" ? "sent" : mailbox.role === "drafts" ? "drafts" : mailbox.role === "archive" ? "archive" : mailbox.role === "junk" ? "junk" : "trash";
          // 主标题只放视图名；账号信息放副标题（第 14 节），单账号视图绝不显示「统一」
        return t(base);
      }
      case "pinned":
        return t("pinned");
      case "snoozed":
        return t("snoozed");
      case "flagged":
        return t("flagged");
      case "scheduled":
        return t("scheduled");
      case "everything":
        return t("search_results");
      case "folder":
        return folders.find((f) => f.id === mailbox.folderId)?.name ?? "";
    }
  })();

  const listSubtitle = (() => {
    const accId =
      mailbox.kind === "role" || mailbox.kind === "pinned"
        ? mailbox.accountId
        : mailbox.kind === "folder"
          ? folders.find((f) => f.id === mailbox.folderId)?.accountId
          : undefined;
    const scope = accId
      ? (accounts.find((a) => a.id === accId)?.email ?? "")
      : accounts.length === 1
        ? accounts[0].email
        : t("allAccounts");
    if (!list.loaded) return scope;
    const count = t("countUnit", { n: msgTotal });
    return scope ? `${scope} · ${count}` : count;
  })();

  const showRecipient = (mailbox.kind === "role" && (mailbox.role === "sent" || mailbox.role === "drafts"))
    || (mailbox.kind === "folder" && folders.find((f) => f.id === mailbox.folderId)?.role === "sent");

  const setSidebarHidden = (hidden: boolean) => {
    setLayout((l) => {
      const next = { ...l, sbHidden: hidden };
      localStorage.setItem(LAYOUT_KEY, JSON.stringify(next));
      return next;
    });
  };

  const doSync = async (accountId?: string) => {
    setSyncing(true);
    try {
      await api.syncNow(accountId);
    } catch (e) {
      toast.push(String(e), "error");
    } finally {
      window.setTimeout(() => setSyncing(false), 900);
    }
  };

  /** ⋯ 菜单「全部设为已读」：当前视图（当前文件夹/统一视图，含搜索条件）里的未读邮件全部标为已读，不受分页限制 */
  const markAllRead = async () => {
    try {
      const n = await api.markAllRead(qMailbox, search.trim() || undefined);
      if (n > 0) toast.push(t("markAllReadDone", { n }), "success", undefined, 2200);
      void refreshList();
      void refreshFolders();
    } catch (e) {
      toast.push(String(e), "error");
    }
  };

  // ---------------- 原生菜单（src/menu.ts，第 14 节）----------------
  // 订阅只挂一次；回调经 ref 取每次渲染的最新闭包（settings、选中项等），避免拿到旧值。
  const menuActions = useRef<MenuHandlers>({});
  const goMailbox = (m: MailboxRef) => {
    setMailbox(m);
    setActiveId(undefined);
    setActiveSummary(undefined);
  };
  const stepScale = (dir: 1 | -1 | 0) => {
    const order: Settings["uiScale"][] = ["small", "standard", "large"];
    const cur = order.indexOf(settings.uiScale);
    const next = dir === 0 ? "standard" : order[Math.min(2, Math.max(0, cur + dir))];
    if (next !== settings.uiScale) onSettings({ ...settings, uiScale: next });
  };
  // 菜单动作作用于「选中项，没有选中则为当前邮件」，与快捷键一致
  const onTargets = (fn: (items: MessageSummary[]) => unknown) => () => {
    const items = targets();
    if (items.length) void fn(items);
  };
  menuActions.current = {
    settings: () => setSettingsOpen(true),
    compose: () => openCompose(),
    "add-account": () => setAddOpen(true),
    sync: () => void doSync(),
    // 列表搜索由 MessageList 监听 mail:search 展开并聚焦
    find: () => window.dispatchEvent(new Event("mail:search")),
    reply: () => readerActions.reply(false),
    "reply-all": () => readerActions.reply(true),
    forward: () => readerActions.forward(),
    archive: onTargets((items) => doArchive(items)),
    delete: onTargets((items) => doTrash(items)),
    "mark-unread": onTargets((items) => doSetSeen(items, false)),
    pin: onTargets((items) => doTogglePin(items)),
    star: onTargets((items) => void doToggleStar(items)),
    snooze: onTargets((items) => {
      const el = activeId ? document.querySelector<HTMLElement>(`[data-id="${activeId}"]`) : null;
      setSnoozeMenu({ ids: items, rect: el?.getBoundingClientRect() ?? new DOMRect(window.innerWidth / 2, 120, 0, 0) });
    }),
    "block-sender": onTargets((items) => doBlock(items)),
    "toggle-theme": () => toggleTheme(),
    "zoom-in": () => stepScale(1),
    "zoom-out": () => stepScale(-1),
    "zoom-reset": () => stepScale(0),
    "toggle-sidebar": () => setSidebarHidden(!layout.sbHidden),
    shortcuts: () => setShortcutsOpen(true),
    "feedback-sdk": () => void openFeedback(settings),
    accounts: () => setSettingsOpen(true),
    "command-palette": () => window.dispatchEvent(new Event(PALETTE_EVENT)),
    print: () => readerCmd("print"),
    "export-eml": () => readerCmd("export-eml"),
    "export-pdf": () => readerCmd("export-pdf"),
    "export-html": () => readerCmd("export-html"),
    "view-unread": () => setUnreadOnly((v) => !v),
    "view-threaded": () => onSettings({ ...settings, threaded: !settings.threaded }),
    "go-inbox": () => goMailbox({ kind: "role", role: "inbox" }),
    "go-pinned": () => goMailbox({ kind: "pinned" }),
    "go-drafts": () => goMailbox({ kind: "role", role: "drafts" }),
    "go-sent": () => goMailbox({ kind: "role", role: "sent" }),
    "go-archive": () => goMailbox({ kind: "role", role: "archive" }),
    "go-snoozed": () => goMailbox({ kind: "snoozed" }),
    "go-spam": () => goMailbox({ kind: "role", role: "junk" }),
    "go-trash": () => goMailbox({ kind: "role", role: "trash" }),
    // 按日期归档的范围选择在列表头部的 ⌄ 菜单里，由 MessageList 监听此事件打开
    "archive-by-date": () => window.dispatchEvent(new Event("mail:archive-by-date")),
    "block-domain": () => readerCmd("block-domain"),
    "mark-spam": () => readerCmd("spam"),
    // 移到…需要文件夹列表：打开命令面板，面板里「移动到…」动态项按当前账号生成
    "move-to": () => window.dispatchEvent(new Event(PALETTE_EVENT)),
  };
  useEffect(() => {
    const handlers = Object.fromEntries(MENU_IDS.map((id) => [id, () => menuActions.current[id]?.()])) as MenuHandlers;
    return onMenu(handlers);
  }, []);
  // 「信息」菜单的 enabled 状态随是否有当前邮件变化
  useEffect(() => {
    void setMenuState(!!activeSummary);
  }, [activeSummary]);

  const readerSummary = activeSummary;

  return (
    <div className="app">
      <div
        className={`workspace${layout.sbHidden ? " sb-hidden" : ""}`}
        style={{ ["--sb" as string]: `${layout.sbHidden ? 0 : layout.sb}px`, ["--ls" as string]: `${layout.ls}px` }}
      >
        <Sidebar
          accounts={activeAccounts}
          folders={activeFolders}
          mailbox={mailbox}
          counts={{ unread: unreadTotal, snoozed: snoozedCount, scheduled: scheduledCount }}
          notice={
            update ? (
              <UpdateCard
                info={update}
                onClose={() => setUpdate(null)}
                onSkip={() => {
                  localStorage.setItem(SKIP_UPDATE_KEY, update.latest);
                  setUpdate(null);
                }}
              />
            ) : undefined
          }
          contactsActive={contactsOpen}
          onContacts={() => setContactsOpen(true)}
          onSelect={(m) => {
            setContactsOpen(false);
            setMailbox(m);
            setActiveId(undefined);
            setActiveSummary(undefined);
          }}
          onSettings={() => setSettingsOpen(true)}
          onSync={() => void doSync()}
          onSyncAccount={(id) => void doSync(id)}
          onHide={() => setSidebarHidden(true)}
          hidden={!!layout.sbHidden}
          syncing={syncingNow}
          dark={isDarkNow}
          onToggleTheme={toggleTheme}
          hiddenNav={settings.hiddenNav}
          onShowHidden={() => {
            onSettings({ ...settings, hiddenNav: [] });
            toast.push(t("showHiddenDone"), "success", undefined, 2200);
          }}
          onFolderDeleted={(f) => {
            toast.push(t("deleteFolderDone", { name: f.name }), "success", undefined, 2600);
            if (mailbox.kind === "folder" && mailbox.folderId === f.id) {
              setMailbox({ kind: "role", role: "inbox" });
              setActiveId(undefined);
              setActiveSummary(undefined);
            }
            void refreshFolders();
          }}
          onHideNav={(key, name) => {
            const cur = settings.hiddenNav ?? [];
            if (!cur.includes(key)) onSettings({ ...settings, hiddenNav: [...cur, key] });
            toast.push(t("hiddenFromSidebar", { name }), "info", undefined, 3200);
          }}
        />

        {contactsOpen ? (
          <ContactsPane
            showSenderIcons={settings.showSenderIcons}
            onToast={(msg, kind) => toast.push(msg, kind)}
            onCompose={(to) => {
              if (!accounts.length) return setAddOpen(true);
              setCompose({
                mode: "new",
                bodyHtml: "",
                draft: { accountId: defaultAccountId(), to: [{ email: to.email, name: to.name }], cc: [], bcc: [], subject: "", html: "", attachments: [], references: [] },
              });
            }}
            onShowMail={(email) => {
              // 往来邮件：关掉通讯录，用 with: 搜索（发件人 / 收件人 / 抄送里有他）
              setContactsOpen(false);
              setActiveId(undefined);
              setActiveSummary(undefined);
              setSearch(`with:${email}`);
            }}
          />
        ) : (
        <>
        {mailbox.kind === "scheduled" ? (
          <OutboxPane
            items={outbox.filter((x) => x.status !== "sent")}
            onCancel={async (id) => {
              try {
                const draft = await api.cancelSend(id);
                setCompose({ mode: "draft", draft, bodyHtml: draft.html });
                void refreshFolders();
              } catch (e) {
                toast.push(`${t("undoFailed")}：${String(e)}`, "error");
              }
            }}
            onRetry={(id) => api.retrySend(id).catch((e) => toast.push(String(e), "error"))}
            failedCount={outboxFailed.length}
          />
        ) : (
          <MessageList
            title={listTitle}
            subtitle={listSubtitle}
            folders={folders}
            onArchiveRange={(r) => void requestArchiveByDate(r)}
            items={list.items}
            total={list.total}
            loading={!list.loaded}
            loadingMore={loadingMore}
            hasMore={list.items.length < list.total}
            activeId={activeId}
            selected={selected}
            accounts={accounts}
            showRecipient={showRecipient}
            draftMode={mailbox.kind === "role" && mailbox.role === "drafts"}
            search={search}
            searchAccount={searchAccount}
            onSearchAccount={setSearchAccount}
            unreadOnly={unreadOnly}
            actions={listActions}
            onSearch={setSearch}
            onToggleUnread={() => setUnreadOnly((v) => !v)}
            pinnedFirst={pinnedFirst}
            onTogglePinnedFirst={() => setPinnedFirst((v) => !v)}
            onOpen={openMessage}
            onRowClick={onRowClick}
            onLoadMore={loadMore}
            onClearSelection={() => setSelected(new Set())}
            onBatch={batch}
            onRefresh={() => void doSync()}
            onMarkAllRead={() => void markAllRead()}
            searchRef={searchRef}
            emptyTitle={t(emptyCopyFor(mailbox)[0])}
            emptyHint={!hasAccounts ? t("noAccountBody") : t(emptyCopyFor(mailbox)[1])}
            leaving={leaving}
            scale={UI_SCALE_FACTOR[settings.uiScale]}
            inboxZero={mailbox.kind === "role" && mailbox.role === "inbox" && !search && !unreadOnly}
            onCompose={openCompose}
            sidebarHidden={!!layout.sbHidden}
            onShowSidebar={() => setSidebarHidden(false)}
            showSenderIcons={settings.showSenderIcons}
          />
        )}

        <Reader
          summary={readerSummary}
          thread={thread}
          loading={threadLoading}
          error={threadError}
          accounts={accounts}
          folders={folders}
          remoteHtml={remoteHtml}
          dark={isDarkNow}
          actions={readerActions}
          quick={quickCtl}
          draftPane={
            draftEditor ? (
              <Compose
                key={draftEditor.key}
                embedded
                snapshot={draftSnap}
                accounts={activeAccounts}
                initial={draftEditor.initial}
                undoSeconds={settings.undoSendSeconds}
                onClose={closeDraftEditor}
                onSend={async (d, at) => {
                  const ok = await sendDraft(d, at);
                  if (ok) {
                    draftSnap.current = null;
                    setDraftEditor(null);
                    void refreshFolders();
                    setReloadNonce((n) => n + 1);
                  }
                  return ok;
                }}
                onDraftSaved={() => {
                  void refreshFolders();
                  void refreshList();
                }}
                onError={(msg) => toast.push(msg, "error")}
              />
            ) : null
          }
          onRetry={() => setReloadNonce((n) => n + 1)}
          lang={lang}
        />
        </>
        )}

        {!layout.sbHidden && <Resizer onPointerDown={startDrag("sb")} style={{ left: `calc(var(--sb) - 5px)` }} label="sidebar" />}
        <Resizer onPointerDown={startDrag("ls")} style={{ left: `calc(var(--sb) + var(--ls) - 5px)` }} label="list" />

        {!hasAccounts && (
          <div className="welcome">
            <img src="/logo.svg" alt="" width={64} height={64} />
            <h2>{t("noAccountTitle")}</h2>
            <p>{t("noAccountBody")}</p>
            <button className="btn primary" onClick={() => setAddOpen(true)}>
              {t("addAccount")}
            </button>
          </div>
        )}
      </div>

      {dateReq && (
        <DateArchiveDialog req={dateReq} onCancel={() => setDateReq(null)} onConfirm={() => void confirmArchiveByDate()} />
      )}

      {ruleReq && (
        <RuleDialog
          req={ruleReq}
          accounts={activeAccounts}
          // 侧栏里隐藏了的文件夹，新建规则时也不列出来
          folders={folders.filter((f) => !(settings.hiddenNav ?? []).includes(hiddenFolderKey(f.id)))}
          onClose={() => setRuleReq(null)}
          onDone={() => {
            setRuleReq(null);
            void refreshFolders();
            void refreshAfterRule();
          }}
          onError={(m) => toast.push(m, "error")}
          onSuccess={(m) => toast.push(m, "success", undefined, 2600)}
        />
      )}

      {blockReq && (
        <BlockDialog
          req={blockReq}
          accounts={accounts}
          blockAction={settings.blockAction}
          onClose={() => setBlockReq(null)}
          onDone={(ids) => {
            setBlockReq(null);
            afterBlock(ids);
          }}
          onError={(m) => toast.push(m, "error")}
          onSuccess={(m) => toast.push(m, "success", undefined, 2600)}
        />
      )}

      {undos.map((u, i) => (
        <UndoBar
          key={u.item.id}
          offset={i}
          item={u.item}
          scheduled={u.scheduled}
          totalMs={u.totalMs}
          onUndo={() => void undoSend(u.item.id)}
          onRetry={() => api.retrySend(u.item.id)}
          onDismiss={() => setUndos((us) => us.filter((x) => x.item.id !== u.item.id))}
        />
      ))}

      {compose && (
        <Compose
          accounts={activeAccounts}
          initial={compose}
          undoSeconds={settings.undoSendSeconds}
          onClose={() => {
            setCompose(null);
            void refreshList();
          }}
          onSend={sendDraft}
          onDraftSaved={() => void refreshFolders()}
          onError={(msg) => toast.push(msg, "error")}
        />
      )}

      {snoozeMenu && (
        <SnoozeMenu
          rect={snoozeMenu.rect}
          onClose={() => setSnoozeMenu(null)}
          onPick={(until) => {
            const ids = snoozeMenu.ids;
            setSnoozeMenu(null);
            void doSnooze(ids, until);
          }}
        />
      )}

      {settingsOpen && (
        <SettingsPanel
          accounts={accounts}
          folders={folders}
          settings={settings}
          onSettings={onSettings}
          onRefreshLists={() => {
            void refreshList();
            void refreshFolders();
          }}
          onAccountsChanged={refreshAccounts}
          onAddAccount={() => {
            setSettingsOpen(false);
            setAddOpen(true);
          }}
          onClose={() => setSettingsOpen(false)}
          onError={(m) => toast.push(m, "error")}
          onSuccess={(m) => toast.push(m, "success", undefined, 2200)}
        />
      )}

      {addOpen && (
        <AddAccount
          onClose={() => setAddOpen(false)}
          onDone={() => {
            void refreshAccounts();
            void refreshFolders();
          }}
          onError={(m) => toast.push(m, "error")}
        />
      )}

      {shortcutsOpen && <ShortcutsDialog onClose={() => setShortcutsOpen(false)} />}

      <CommandPalette
        activeSummary={activeSummary}
        folders={folders}
        onRun={(id) => (menuActions.current as Record<string, (() => void) | undefined>)[id]?.()}
      />
      <Toasts />
      <TooltipLayer />
      <WindowControls />
    </div>
  );
}

function Resizer({ onPointerDown, style, label }: { onPointerDown: (e: ReactPointerEvent<HTMLDivElement>) => void; style: CSSProperties; label: string }) {
  return <div className="resizer" role="separator" aria-label={label} aria-orientation="vertical" style={style} onPointerDown={onPointerDown} />;
}

function OutboxPane({
  items,
  onCancel,
  onRetry,
  failedCount,
}: {
  items: OutboxItem[];
  onCancel: (id: Id) => void;
  onRetry: (id: Id) => void;
  failedCount: number;
}) {
  const { t, lang } = useT();
  const sorted = [...items].sort((a, b) => a.sendAt - b.sendAt);
  return (
    <section className="list-pane">
      <header className="list-head drag-host">
        <div className="drag-strip" data-tauri-drag-region aria-hidden="true" />
        <div className="list-title-row">
          <h2 className="list-title">{t("scheduled")}</h2>
          <span className="list-count">{items.length || ""}</span>
          {failedCount > 0 && <span className="fail-pill">{t("outboxFailed")} {failedCount}</span>}
        </div>
      </header>
      <div className="list-scroll">
        {sorted.length === 0 && (
          <div className="empty-state">
            <div className="empty-art" aria-hidden="true">
              <Icon name="calendar" size={30} strokeWidth={1.4} />
            </div>
            <div className="empty-title">{t("emptyScheduled")}</div>
            <div className="empty-hint">{t("emptyScheduledHint")}</div>
          </div>
        )}
        {sorted.map((it) => (
          <div className="row outbox-row" key={it.id}>
            <div className="row-dot" />
            <div className="row-main">
              <div className="row-top">
                <span className="row-from-text">{it.draft.to.map(addressLabel).join(", ") || "—"}</span>
                <span className="row-time">{formatDateTime(it.sendAt, lang)}</span>
              </div>
              <div className="row-subject">{it.draft.subject || t("noSubject")}</div>
              <div className="row-snippet">
                {it.status === "failed" ? <span className="err-text">{it.error}</span> : t("pendingScheduled")}
              </div>
            </div>
            <div className="outbox-actions">
              {it.status === "failed" && (
                <button className="btn small" onClick={() => onRetry(it.id)}>
                  {t("retrySend")}
                </button>
              )}
              <button className="btn small" onClick={() => onCancel(it.id)}>
                {t("cancelSchedule")}
              </button>
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}
