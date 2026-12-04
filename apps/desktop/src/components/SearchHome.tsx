// 搜索页（第三轮 §29）：最近搜索（胶囊，最多 12 条，可清除）、账号筛选下拉、语法贴士。
import { useEffect, useState } from "react";
import type { Account } from "../types";
import { useT } from "../context";
import { SEARCH_TIPS, stripBareSyntax } from "../searchSyntax";
import { Icon } from "./Icon";

const RECENT_KEY = "100mail.recentSearches";
const RECENT_MAX = 12;

export function loadRecentSearches(): string[] {
  try {
    const v = JSON.parse(window.localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string").slice(0, RECENT_MAX) : [];
  } catch {
    return [];
  }
}

/** 记录一次搜索：去重、放到最前，最多保留 12 条。裸语法（如 from:）不记录，只保留有效部分 */
export function pushRecentSearch(q: string) {
  const s = stripBareSyntax(q);
  if (!s) return;
  const list = [s, ...loadRecentSearches().filter((x) => x !== s)].slice(0, RECENT_MAX);
  try {
    window.localStorage.setItem(RECENT_KEY, JSON.stringify(list));
  } catch {
    /* 存储不可用时忽略 */
  }
}

export function clearRecentSearches() {
  try {
    window.localStorage.removeItem(RECENT_KEY);
  } catch {
    /* ignore */
  }
}

/** 账号筛选下拉：「全部账号 ⇕」，点开列出各账号 */
export function AccountPicker({
  accounts,
  value,
  onChange,
}: {
  accounts: Account[];
  value?: string;
  onChange: (id: string | undefined) => void;
}) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);
  const current = accounts.find((a) => a.id === value);
  const label = current ? current.email : t("searchAllAccounts");
  const pick = (id: string | undefined) => {
    setOpen(false);
    onChange(id);
  };
  return (
    <div className="sx-acc" onClick={(e) => e.stopPropagation()}>
      <button
        className={`sx-acc-btn${open ? " open" : ""}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={t("searchAccountLabel")}
        onClick={() => setOpen((v) => !v)}
      >
        <span className="sx-acc-text">{label}</span>
        <Icon name="chevronsUpDown" size={11} strokeWidth={2} />
      </button>
      {open && (
        <div className="popover sx-acc-menu" role="listbox">
          <button role="option" aria-selected={!value} className={`r2-menu-btn sx-acc-item${!value ? " on" : ""}`} onClick={() => pick(undefined)}>
            {t("searchAllAccounts")}
          </button>
          {accounts.map((a) => (
            <button
              key={a.id}
              role="option"
              aria-selected={value === a.id}
              className={`r2-menu-btn sx-acc-item${value === a.id ? " on" : ""}`}
              onClick={() => pick(a.id)}
            >
              {a.email}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function SearchHome({
  accounts,
  searchAccount,
  onSearchAccount,
  onPick,
  onTip,
}: {
  accounts: Account[];
  searchAccount?: string;
  onSearchAccount: (id: string | undefined) => void;
  /** 点最近搜索：直接用这段文字搜索 */
  onPick: (q: string) => void;
  /** 点贴士：把语法填进搜索框 */
  onTip: (insert: string) => void;
}) {
  const { t } = useT();
  const [recent, setRecent] = useState<string[]>(loadRecentSearches);
  return (
    // 按下不抢焦点：点贴士/胶囊时搜索框不失焦，否则空搜索框会被当作「取消搜索」而关闭
    <div className="sx-home" onMouseDown={(e) => e.preventDefault()}>
      <div className="sx-head">
        <span className="sx-title">{t("searchRecent")}</span>
        {accounts.length > 1 && <AccountPicker accounts={accounts} value={searchAccount} onChange={onSearchAccount} />}
      </div>
      {recent.length > 0 ? (
        <>
          <div className="sx-chips">
            {recent.map((q) => (
              <button key={q} className="sx-chip" onClick={() => onPick(q)} title={q}>
                <Icon name="search" size={11} strokeWidth={2} />
                <span>{q}</span>
              </button>
            ))}
          </div>
          <button
            className="sx-clear"
            onClick={() => {
              clearRecentSearches();
              setRecent([]);
            }}
          >
            {t("searchClearRecent")}
          </button>
        </>
      ) : (
        <div className="sx-empty">{t("searchNoRecent")}</div>
      )}
      <div className="sx-title sx-tips-title">{t("searchTips")}</div>
      <ul className="sx-tips">
        {SEARCH_TIPS.map((tip) => (
          <li key={tip.id}>
            <button className="sx-tip" onClick={() => onTip(tip.insert)}>
              <span className={`sx-tip-ico ${tip.tone}`} aria-hidden="true">
                <Icon name={tip.icon} size={13} strokeWidth={1.8} />
              </span>
              <code className="sx-tip-syntax">{tip.syntax}</code>
              <span className="sx-tip-desc">{t(tip.desc)}</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
