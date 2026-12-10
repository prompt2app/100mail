// 写信时的通讯录窗口（LHZP-3542）：左边选来源（最近联系人 / 各邮箱服务器上的通讯录），
// 中间搜索、勾选，右边是已选的人；确定后整体替换这一栏（收件人 / 抄送 / 密送）。
// 打开时先显示本地已有的数据，同时在后台同步（6 小时内同步过的跳过）；「刷新」强制同步。
import { useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import { createPortal } from "react-dom";
import type { Address, AddressBook } from "../types";
import { useT } from "../context";
import { getAddressBook, syncAddressBooks } from "../api";
import { formatDateTime } from "../utils";
import { Icon } from "./Icon";

/** 左侧来源：recent = 最近联系人；其余是账号 id */
type SourceKey = "recent" | string;

const norm = (s: string) => s.trim().toLowerCase();
/** 显示用的名字：和邮箱本身或 @ 前那段一样（QQ 号当名字）时不算名字，只显示邮箱 */
const shownName = (a: Address) => {
  const n = (a.name ?? "").trim();
  if (!n) return "";
  const e = norm(a.email);
  return norm(n) === e || norm(n) === e.split("@")[0] ? "" : n;
};

export function AddressBookDialog(props: { title: string; value: Address[]; onDone: (v: Address[]) => void; onClose: () => void }) {
  const { t, lang } = useT();
  const { onClose } = props;
  const [book, setBook] = useState<AddressBook | null>(null);
  const [source, setSource] = useState<SourceKey | null>(null);
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState<Address[]>(props.value);
  const [syncing, setSyncing] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);

  const reload = async () => {
    const b = await getAddressBook();
    setBook(b);
    // 默认选中第一个有内容的服务器通讯录，没有就选最近联系人
    setSource((cur) => cur ?? b.sources.find((s) => s.contacts.length > 0)?.accountId ?? "recent");
  };

  const sync = async (force: boolean) => {
    setSyncing(true);
    try {
      const n = await syncAddressBooks(force);
      if (n > 0 || force) await reload();
    } catch {
      await reload();
    } finally {
      setSyncing(false);
    }
  };

  // Esc 关窗口：焦点可能不在窗口里（点过列表），所以挂在 window 上，并且只关这个窗口、不关写信窗口
  useEffect(() => {
    const onEsc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      e.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", onEsc, true);
    return () => window.removeEventListener("keydown", onEsc, true);
  }, [onClose]);

  useEffect(() => {
    searchRef.current?.focus();
    void reload().then(() => sync(false));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const pickedSet = useMemo(() => new Set(picked.map((a) => norm(a.email))), [picked]);

  // 当前列表：搜索时跨所有来源找（同一邮箱只出现一次），否则显示所选来源
  const rows: Address[] = useMemo(() => {
    if (!book) return [];
    const q = norm(query);
    const all = (key: SourceKey): Address[] =>
      key === "recent"
        ? book.recent.map((c) => ({ email: c.email, name: c.name ?? undefined }))
        : (book.sources.find((s) => s.accountId === key)?.contacts ?? []);
    if (!q) return source ? all(source) : [];
    const seen = new Set<string>();
    const out: Address[] = [];
    for (const key of [...book.sources.map((s) => s.accountId), "recent"]) {
      for (const a of all(key)) {
        const e = norm(a.email);
        if (seen.has(e)) continue;
        if (e.includes(q) || norm(a.name ?? "").includes(q)) {
          seen.add(e);
          out.push(a);
        }
      }
    }
    return out;
  }, [book, source, query]);

  const toggle = (a: Address) => {
    const e = norm(a.email);
    setPicked((list) => (list.some((x) => norm(x.email) === e) ? list.filter((x) => norm(x.email) !== e) : [...list, a]));
  };
  const allPicked = rows.length > 0 && rows.every((a) => pickedSet.has(norm(a.email)));
  const toggleAll = () => {
    if (allPicked) {
      const drop = new Set(rows.map((a) => norm(a.email)));
      setPicked((list) => list.filter((x) => !drop.has(norm(x.email))));
    } else {
      setPicked((list) => [...list, ...rows.filter((a) => !list.some((x) => norm(x.email) === norm(a.email)))]);
    }
  };

  const current = book?.sources.find((s) => s.accountId === source);
  const lastSynced = book?.sources.reduce<number | null>((m, s) => (s.syncedAt && (!m || s.syncedAt > m) ? s.syncedAt : m), null);

  // 窗口在写信窗口里：键盘事件不要冒泡上去（Esc 只关这个窗口，⌘Enter 不触发发送）
  const onKey = (e: ReactKeyboardEvent) => {
    e.stopPropagation();
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) props.onDone(picked);
    else if (e.key === "Enter" && e.target === searchRef.current && rows.length) {
      e.preventDefault();
      toggle(rows[0]);
      setQuery("");
    }
  };

  let empty = "";
  if (book && !rows.length) {
    if (query.trim()) empty = t("abNoMatch");
    else if (current?.error) empty = t("abSyncFailed", { error: current.error });
    else if (current && !current.syncedAt) empty = syncing ? t("abSyncing") : t("abNotSynced");
    else if (current) empty = t("abEmpty");
    else empty = t("contactsEmptyHint");
  }

  return createPortal(
    <div className="modal-backdrop inner" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="ab-dialog" role="dialog" aria-label={props.title} onKeyDown={onKey}>
        <header className="ab-head">
          <span className="ab-title">{props.title}</span>
          <button className="icon-btn ghost" onClick={onClose} aria-label={t("cancel")}>
            <Icon name="x" size={14} />
          </button>
        </header>
        <div className="ab-body">
          <nav className="ab-sources">
            {book?.sources.map((s) => (
              <button
                key={s.accountId}
                className={`ab-source${!query && source === s.accountId ? " active" : ""}`}
                onClick={() => {
                  setSource(s.accountId);
                  setQuery("");
                }}
                title={s.error ? t("abSyncFailed", { error: s.error }) : t("abServer", { email: s.accountEmail })}
              >
                <span className="ab-source-name">{s.accountEmail}</span>
                <span className="ab-source-n">{s.error ? <Icon name="alert" size={12} /> : s.contacts.length}</span>
              </button>
            ))}
            <button
              className={`ab-source${!query && source === "recent" ? " active" : ""}`}
              onClick={() => {
                setSource("recent");
                setQuery("");
              }}
            >
              <span className="ab-source-name">{t("abRecent")}</span>
              <span className="ab-source-n">{book?.recent.length ?? ""}</span>
            </button>
            {book && book.sources.length === 0 && <p className="ab-hint">{t("abNoServer")}</p>}
          </nav>
          <section className="ab-list-col">
            <div className="ab-search">
              <Icon name="search" size={13} />
              <input ref={searchRef} value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("contactsSearch")} aria-label={t("contactsSearch")} />
            </div>
            <div className="ab-list-head">
              <span>{query.trim() ? t("abSearchResults") : current ? t("abServer", { email: current.accountEmail }) : t("abRecent")}</span>
              {rows.length > 0 && (
                <button className="link-btn" onClick={toggleAll}>
                  {t("abSelectAll")}
                </button>
              )}
            </div>
            <div className="ab-list" role="listbox" aria-multiselectable="true">
              {rows.map((a) => {
                const on = pickedSet.has(norm(a.email));
                return (
                  <div key={a.email} className={`ab-row${on ? " on" : ""}`} role="option" aria-selected={on} onClick={() => toggle(a)}>
                    <span className={`ab-check${on ? " on" : ""}`} aria-hidden="true">
                      {on && <Icon name="check" size={11} strokeWidth={2.6} />}
                    </span>
                    <span className="ab-row-name">{shownName(a) || a.email}</span>
                    {shownName(a) && <span className="ab-row-email">{a.email}</span>}
                  </div>
                );
              })}
              {empty && <div className="ab-empty">{empty}</div>}
            </div>
          </section>
          <aside className="ab-picked">
            <div className="ab-list-head">
              <span>{t("abSelected", { n: picked.length })}</span>
            </div>
            <div className="ab-list">
              {picked.map((a) => (
                <div key={a.email} className="ab-picked-row" title={a.email}>
                  <span className="ab-row-name">{shownName(a) || a.email}</span>
                  <button className="ab-x" onClick={() => toggle(a)} aria-label={`${t("abRemove")} ${a.email}`}>
                    <Icon name="x" size={10} strokeWidth={2.4} />
                  </button>
                </div>
              ))}
              {!picked.length && <div className="ab-empty">{t("abSelectedEmpty")}</div>}
            </div>
          </aside>
        </div>
        <footer className="ab-foot">
          {book && book.sources.length > 0 && (
            <>
              <span className="ab-sync">{syncing ? t("abSyncing") : lastSynced ? t("abSyncedAt", { time: formatDateTime(lastSynced, lang) }) : ""}</span>
              <button className="link-btn" onClick={() => void sync(true)} disabled={syncing}>
                {t("abRefresh")}
              </button>
            </>
          )}
          <span className="grow" />
          <button className="btn small" onClick={onClose}>
            {t("cancel")}
          </button>
          <button className="btn small primary" onClick={() => props.onDone(picked)}>
            {t("confirm")}
          </button>
        </footer>
      </div>
    </div>,
    document.body,
  );
}
