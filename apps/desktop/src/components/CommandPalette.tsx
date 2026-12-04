// 命令面板：⌘K 或阅读区「⋯ 更多 → 全部操作」打开。可搜索全部动作，显示快捷键，↑↓ 选择，回车执行，Esc 关闭。
import { useEffect, useMemo, useRef, useState } from "react";
import { useT } from "../context";
import { useExclusivePopup } from "../popups";
import { folderDisplayName } from "../utils";
import type { Folder, MessageSummary } from "../types";
import { COMMANDS, PALETTE_EVENT, READER_CMD_EVENT } from "../commands";
import { Icon, type IconName } from "./Icon";
import "../styles/command-palette.css";
import { keysLabel } from "../platform";

/** 阅读区专用的命令 id（其余由 App 的 menuActions 执行） */
const READER_IDS = new Set([
  "resend",
  "quick-reply",
  "spam",
  "block-address",
  "block-domain",
  "print",
  "export-pdf",
  "copy-markdown",
  "copy-text",
  "copy-link",
  "export-eml",
  "export-html",
]);

interface Entry {
  id: string;
  label: string;
  icon: IconName;
  keys?: string;
  /** 搜索用的附加文本（如 move 的文件夹名） */
  extra?: string;
}

interface Props {
  /** 当前邮件（阅读区选中项）；没有时隐藏需要邮件的动作 */
  activeSummary?: MessageSummary;
  folders: Folder[];
  /**
   * 执行动作：App 级动作（menuActions）直接执行；其余派发 mail:reader-cmd 由阅读区执行。
   * 这里的默认实现即可满足大部分情况，App 只需把 onRun 交给 runPaletteCommand。
   */
  onRun: (id: string) => void;
}

export function CommandPalette({ activeSummary, folders, onRun }: Props) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const listRef = useRef<HTMLUListElement | null>(null);
  const openRef = useRef(false);
  openRef.current = open;
  const onRunRef = useRef(onRun);
  onRunRef.current = onRun;
  const listLatest = useRef<Entry[]>([]);
  const activeLatest = useRef(0);
  const runLatest = useRef<(id: string) => void>(() => {});
  const close = () => setOpen(false);
  useExclusivePopup(open, close);

  // 打开 / 关闭：⌘K 切换；mail:palette 事件打开
  useEffect(() => {
    const onOpen = () => setOpen(true);
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setOpen((v) => !v);
      }
    };
    // 面板打开时，导航键在捕获阶段拦截，避免触发 App 的列表快捷键
    const onNav = (e: KeyboardEvent) => {
      if (!openRef.current) return;
      const n = listLatest.current.length;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
      } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        if (n) setActive((i) => (i + (e.key === "ArrowDown" ? 1 : -1) + n) % n);
      } else if (e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        const item = listLatest.current[activeLatest.current];
        if (item) runLatest.current(item.id);
      }
    };
    window.addEventListener(PALETTE_EVENT, onOpen);
    window.addEventListener("keydown", onKey);
    window.addEventListener("keydown", onNav, true);
    return () => {
      window.removeEventListener(PALETTE_EVENT, onOpen);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keydown", onNav, true);
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActive(0);
    const id = window.requestAnimationFrame(() => inputRef.current?.focus());
    return () => window.cancelAnimationFrame(id);
  }, [open]);

  const entries = useMemo<Entry[]>(() => {
    const base: Entry[] = COMMANDS.filter((c) => !c.needsMessage || activeSummary).map((c) => ({
      id: c.id,
      label: t(c.label),
      icon: c.icon,
      keys: c.keys,
    }));
    if (activeSummary) {
      for (const f of folders) {
        if (f.accountId !== activeSummary.accountId || f.id === activeSummary.folderId) continue;
        const name = folderDisplayName(f, t);
        base.push({ id: `move:${f.id}`, label: t("cmdMoveTo", { name }), icon: "folder", extra: name });
      }
    }
    return base;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeSummary, folders, t]);

  const list = useMemo(() => {
    const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    if (!terms.length) return entries;
    return entries.filter((e) => {
      const hay = `${e.label} ${e.keys ?? ""} ${e.extra ?? ""} ${e.id}`.toLowerCase();
      return terms.every((term) => hay.includes(term));
    });
  }, [entries, query]);

  // 结果变化时保持选中项在范围内
  useEffect(() => {
    setActive((i) => Math.min(i, Math.max(0, list.length - 1)));
  }, [list.length]);

  // 选中项滚动到可见
  useEffect(() => {
    if (!open) return;
    const el = listRef.current?.querySelector<HTMLElement>(`[data-idx="${active}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [active, open]);

  const runEntry = (id: string) => {
    setOpen(false);
    // 先关闭面板（归还焦点）再执行；阅读区命令经事件交给 Reader，其余交给 App
    if (READER_IDS.has(id) || id.startsWith("move:")) {
      window.dispatchEvent(new CustomEvent(READER_CMD_EVENT, { detail: id }));
    } else {
      onRunRef.current(id);
    }
  };
  listLatest.current = list;
  activeLatest.current = active;
  runLatest.current = runEntry;

  if (!open) return null;

  return (
    <div
      className="cp-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      <div className="cp" role="dialog" aria-modal="true" aria-label={t("rmAllActions")}>
        <div className="cp-search">
          <Icon name="search" size={16} />
          <input
            ref={inputRef}
            value={query}
            role="combobox"
            aria-expanded="true"
            aria-controls="cp-list"
            aria-activedescendant={list[active] ? `cp-opt-${list[active].id}` : undefined}
            placeholder={t("cpPlaceholder")}
            onChange={(e) => {
              setQuery(e.target.value);
              setActive(0);
            }}
          />
          <kbd>esc</kbd>
        </div>
        <ul className="cp-list" id="cp-list" role="listbox" ref={listRef}>
          {list.map((e, i) => (
            <li
              key={e.id}
              id={`cp-opt-${e.id}`}
              data-idx={i}
              role="option"
              aria-selected={i === active}
              className={`cp-item${i === active ? " on" : ""}`}
              onMouseMove={() => setActive(i)}
              onMouseDown={(ev) => {
                ev.preventDefault();
                runEntry(e.id);
              }}
            >
              <span className="cp-ico">
                <Icon name={e.icon} size={16} />
              </span>
              <span className="cp-label">{e.label}</span>
              {e.keys && <kbd>{keysLabel(e.keys)}</kbd>}
            </li>
          ))}
          {list.length === 0 && <li className="cp-empty">{t("cpEmpty")}</li>}
        </ul>
        <div className="cp-foot">{t("cpHint")}</div>
      </div>
    </div>
  );
}
