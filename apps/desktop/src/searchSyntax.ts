// 搜索语法解析（第三轮 §29）。与 crates/mail-core/src/search.rs 保持一致，mock.ts 用它做浏览器内的搜索。
import type { IconName } from "./components/Icon";
import type { TranslationKey } from "./i18n";

export type SearchFilter =
  | { k: "from" | "to" | "cc" | "with" | "subject"; v: string }
  | { k: "attachments" }
  | { k: "in"; v: string }
  | { k: "unread" | "read" | "flagged" }
  | { k: "since" | "before"; t: number };

export interface ParsedSearch {
  /** 自由词与引号短语，每一项都要命中 */
  text: string[];
  filters: SearchFilter[];
}

const KEYS = new Set(["from", "to", "cc", "with", "subject", "has", "in", "is", "since", "before"]);
const DAY = 86_400_000;
/** 日期按东八区零点解释（与后端一致） */
const LOCAL_OFFSET = 8 * 3_600_000;

interface Tok {
  raw: string;
  val: string;
  quotedStart: boolean;
}

function tokenize(input: string): Tok[] {
  const out: Tok[] = [];
  let i = 0;
  const n = input.length;
  while (i < n) {
    while (i < n && /\s/.test(input[i])) i++;
    if (i >= n) break;
    const quotedStart = input[i] === '"';
    let raw = "";
    let val = "";
    let inQuote = false;
    while (i < n) {
      const c = input[i];
      if (/\s/.test(c) && !inQuote) break;
      i++;
      raw += c;
      if (c === '"') inQuote = !inQuote;
      else val += c;
    }
    out.push({ raw, val, quotedStart });
  }
  return out;
}

function daysFromCivil(y: number, m: number, d: number): number {
  const yy = m <= 2 ? y - 1 : y;
  const era = Math.floor(yy / 400);
  const yoe = yy - era * 400;
  const mp = (m + 9) % 12;
  const doy = Math.floor((153 * mp + 2) / 5) + d - 1;
  const doe = yoe * 365 + Math.floor(yoe / 4) - Math.floor(yoe / 100) + doy;
  return era * 146097 + doe - 719468;
}

function daysInMonth(y: number, m: number): number {
  if ([1, 3, 5, 7, 8, 10, 12].includes(m)) return 31;
  if ([4, 6, 9, 11].includes(m)) return 30;
  const leap = (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
  return leap ? 29 : 28;
}

/** 解析 YYYY-MM-DD 或 YYYY/MM/DD，返回东八区当天零点的毫秒数 */
export function parseSearchDate(v: string): number | null {
  const parts = v.trim().split(/[-/]/);
  if (parts.length !== 3) return null;
  const [y, m, d] = parts.map((p) => Number(p));
  if (![y, m, d].every((x) => Number.isInteger(x))) return null;
  if (m < 1 || m > 12 || d < 1 || d > daysInMonth(y, m)) return null;
  return daysFromCivil(y, m, d) * DAY - LOCAL_OFFSET;
}

function normalizeRole(v: string): string {
  const s = v.toLowerCase();
  if (s === "spam" || s === "junk") return "junk";
  if (s === "draft" || s === "drafts") return "drafts";
  if (s === "deleted" || s === "trash") return "trash";
  if (s === "archived" || s === "archive") return "archive";
  return s;
}

function filterFor(key: string, value: string): SearchFilter | null {
  const v = value.trim();
  switch (key) {
    case "from":
    case "to":
    case "cc":
    case "with":
    case "subject":
      return { k: key as "from" | "to" | "cc" | "with" | "subject", v };
    case "has":
      return /^attachments?$/i.test(v) ? { k: "attachments" } : null;
    case "in":
      return { k: "in", v: normalizeRole(v) };
    case "is": {
      const s = v.toLowerCase();
      if (s === "unread") return { k: "unread" };
      if (s === "read") return { k: "read" };
      if (s === "flagged" || s === "starred") return { k: "flagged" };
      return null;
    }
    case "since":
    case "before": {
      const t = parseSearchDate(v);
      return t === null ? null : { k: key as "since" | "before", t };
    }
    default:
      return null;
  }
}

export function parseSearch(input: string, now: number = Date.now()): ParsedSearch {
  const toks = tokenize(input);
  const res: ParsedSearch = { text: [], filters: [] };
  const pushText = (s: string) => {
    const v = s.trim();
    if (v) res.text.push(v);
  };
  for (let i = 0; i < toks.length; i++) {
    const t = toks[i];
    if (!t.quotedStart) {
      const idx = t.raw.indexOf(":");
      if (idx > 0) {
        const key = t.raw.slice(0, idx).toLowerCase();
        if (KEYS.has(key)) {
          const value = t.val.slice(idx + 1);
          if (!value.trim()) continue; // 空取值直接忽略
          const f = filterFor(key, value);
          if (f) res.filters.push(f);
          else pushText(t.val);
          continue;
        }
      }
      if (t.val.toLowerCase() === "last" && i + 1 < toks.length && !toks[i + 1].quotedStart && toks[i + 1].val.toLowerCase() === "week") {
        res.filters.push({ k: "since", t: now - 7 * DAY });
        i++;
        continue;
      }
    }
    pushText(t.val);
  }
  return res;
}

/** 语法提示（搜索页「贴士」）：点一条把 insert 填进搜索框 */
export interface SearchTip {
  id: string;
  syntax: string;
  /** i18n 键（说明文字随界面语言切换） */
  desc: TranslationKey;
  insert: string;
  icon: IconName;
  /** 图标底色：只用蓝、绿、橙、红、青，不用紫 */
  tone: "blue" | "green" | "amber" | "red" | "teal";
}

/** 搜索页「贴士」只列最常用的 5 条；其余语法（to: cc: in: since: "短语"）照样能用 */
export const SEARCH_TIPS: SearchTip[] = [
  { id: "from", syntax: "from:", desc: "tipFrom", insert: "from:", icon: "user", tone: "blue" },
  { id: "subject", syntax: "subject:", desc: "tipSubject", insert: "subject:", icon: "mail", tone: "amber" },
  { id: "attach", syntax: "has: attachments", desc: "tipAttach", insert: "has:attachments", icon: "paperclip", tone: "green" },
  { id: "unread", syntax: "is: unread", desc: "tipUnread", insert: "is:unread", icon: "eye", tone: "red" },
  { id: "lastweek", syntax: "last week", desc: "tipLastWeek", insert: "last week", icon: "clock", tone: "teal" },
];

const BARE_SYNTAX = /^(from|to|cc|with|subject|has|in|is|since|before):$/i;

/** 去掉没有取值的裸语法（如 from:、in:、单独的 "），用于最近搜索：这些不是有效的搜索 */
export function stripBareSyntax(input: string): string {
  return input
    .split(/\s+/)
    .filter((tok) => tok && tok !== '"' && !BARE_SYNTAX.test(tok))
    .join(" ")
    .trim();
}

/**
 * 输入还不构成搜索（只有裸语法，例如刚点了贴士的 from:）：搜索页保持打开，等用户把值填完再出结果。
 */
export function isPendingSearch(input: string): boolean {
  const s = input.trim();
  if (!s) return false;
  const r = parseSearch(s);
  return r.text.length === 0 && r.filters.length === 0;
}
