import type { Address, MessageSummary } from "./types";
import { LOCALE_OF, type Lang, type TranslationKey } from "./i18n";

/** 文件夹显示名：系统文件夹按角色取中文/英文文案，自定义文件夹用服务器上的名字 */
export function folderDisplayName(f: { role: string; name: string }, t: (k: TranslationKey) => string): string {
  switch (f.role) {
    case "inbox": return t("unified");
    case "sent": return t("sent");
    case "drafts": return t("drafts");
    case "archive": return t("archive");
    case "trash": return t("trash");
    case "junk": return t("junk");
    case "all": return t("allMail");
    default: return f.name;
  }
}

export const MIN = 60_000;
export const HOUR = 60 * MIN;

export function addressLabel(a: Address): string {
  return a.name && a.name.trim() ? a.name : a.email;
}

export function addressList(list: Address[]): string {
  return list.map(addressLabel).join(", ");
}

export function parseAddressInput(raw: string): Address | null {
  const s = raw.trim();
  if (!s) return null;
  const m = s.match(/^(.*?)<([^>]+)>$/);
  if (m) return { name: m[1].trim().replace(/^"|"$/g, "") || undefined, email: m[2].trim() };
  return { email: s };
}

export function isEmail(s: string): boolean {
  return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(s);
}

export function sameAddress(a: Address, b: Address): boolean {
  return a.email.toLowerCase() === b.email.toLowerCase();
}

export function initials(name: string): string {
  const t = name.trim();
  if (!t) return "?";
  if (/[一-鿿]/.test(t)) return t.slice(0, 1);
  const parts = t.split(/\s+/);
  return ((parts[0]?.[0] ?? "") + (parts[1]?.[0] ?? "")).toUpperCase() || t[0].toUpperCase();
}

/**
 * 头像底色（r6 §第 7/15 节）：只从蓝 / 青 / 绿 / 橙 / 红 / 琥珀 / 橄榄 色相里选，
 * 不含紫与蓝紫（约 225°–330°）；饱和度统一 56%，同一地址永远同色。
 */
const AVATAR_HUES = [205, 178, 152, 30, 4, 42, 96, 190];
export function avatarColor(s: string): string {
  const h = AVATAR_HUES[avatarHue(s) % AVATAR_HUES.length];
  return `hsl(${h} 56% 46%)`;
}

export function avatarHue(s: string): number {
  let h = 0;
  for (const ch of s) h = (h * 31 + ch.charCodeAt(0)) % 360;
  return h;
}

export function formatSize(bytes: number): string {
  if (!bytes) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** 今天 / 昨天 / 明天（日期函数不拿 t()，这里放一份小表）。 */
const REL_DAY: Record<Lang, { today: string; yesterday: string; tomorrow: string }> = {
  zh: { today: "今天", yesterday: "昨天", tomorrow: "明天" },
  en: { today: "Today", yesterday: "Yesterday", tomorrow: "Tomorrow" },
  ja: { today: "今日", yesterday: "昨日", tomorrow: "明日" },
  ko: { today: "오늘", yesterday: "어제", tomorrow: "내일" },
};

/** 月日：中文 12月4日，其它语言按各自区域格式（英文 Dec 4、日语 12月4日、韩语 12월 4일）。 */
function monthDay(d: Date, lang: Lang): string {
  if (lang === "zh") return `${d.getMonth() + 1}月${d.getDate()}日`;
  return d.toLocaleDateString(LOCALE_OF[lang], { month: "short", day: "numeric" });
}

export function formatTime(ts: number, lang: Lang): string {
  const d = new Date(ts);
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  if (sameDay) return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  const yesterday = new Date(now.getTime() - 24 * HOUR);
  if (d.toDateString() === yesterday.toDateString()) return REL_DAY[lang].yesterday;
  if (d.getFullYear() === now.getFullYear()) return monthDay(d, lang);
  if (lang === "zh" || lang === "ja") return `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()}`;
  return d.toLocaleDateString(LOCALE_OF[lang], { year: "numeric", month: "short", day: "numeric" });
}

export function formatDateTime(ts: number, lang: Lang): string {
  const d = new Date(ts);
  const now = new Date();
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (d.toDateString() === now.toDateString()) return `${REL_DAY[lang].today} ${hm}`;
  const tomorrow = new Date(now.getTime() + 24 * HOUR);
  if (d.toDateString() === tomorrow.toDateString()) return `${REL_DAY[lang].tomorrow} ${hm}`;
  return `${monthDay(d, lang)} ${hm}`;
}

export function formatFullDate(ts: number, lang: Lang): string {
  const d = new Date(ts);
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (lang === "zh" || lang === "ja") return `${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日 ${hm}`;
  if (lang === "ko") return `${d.getFullYear()}년 ${d.getMonth() + 1}월 ${d.getDate()}일 ${hm}`;
  return d.toLocaleString("en-US", { year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

// ---- 分组：今天 / 昨天 / 本周 / 更早 ----
export type DateGroup = "today" | "yesterday" | "week" | "earlier";

export function dateGroupOf(ts: number, now = new Date()): DateGroup {
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  if (ts >= startOfToday) return "today";
  if (ts >= startOfToday - 24 * HOUR) return "yesterday";
  // 本周：周一为一周起点
  const dow = (now.getDay() + 6) % 7; // 0 = 周一
  const startOfWeek = startOfToday - dow * 24 * HOUR;
  if (ts >= startOfWeek) return "week";
  return "earlier";
}

export interface ListGroup {
  key: string; // pinned | today | yesterday | week | earlier
  items: MessageSummary[];
}

/** 列表分组：`pinnedFirst` 为真时置顶邮件单独成组放最前；为假时置顶邮件按日期混在各组里（视图「置顶在前」关闭） */
export function groupMessages(items: MessageSummary[], pinnedLabelKey = "pinned", pinnedFirst = true): ListGroup[] {
  const groups: ListGroup[] = [];
  const now = new Date();
  const pinned = pinnedFirst ? items.filter((m) => m.pinned) : [];
  const rest = pinnedFirst ? items.filter((m) => !m.pinned) : items;
  if (pinned.length) groups.push({ key: pinnedLabelKey, items: pinned });
  const order: DateGroup[] = ["today", "yesterday", "week", "earlier"];
  for (const g of order) {
    const arr = rest.filter((m) => dateGroupOf(m.date, now) === g);
    if (arr.length) groups.push({ key: g, items: arr });
  }
  return groups;
}

// ---- 稍后提醒 / 定时发送 时间计算 ----
export type TimeOption = "h3" | "tonight19" | "tomorrow8" | "weekend" | "monday8" | "h1" | "today18";

export function timeFor(option: TimeOption, now = new Date()): number {
  const at = (days: number, h: number, m = 0) => {
    const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, h, m, 0, 0);
    return d.getTime();
  };
  switch (option) {
    case "h1":
      return now.getTime() + HOUR;
    case "h3":
      return now.getTime() + 3 * HOUR;
    case "today18": {
      const t = at(0, 18);
      return t > now.getTime() ? t : at(1, 18);
    }
    case "tonight19": {
      const t = at(0, 19);
      return t > now.getTime() ? t : at(1, 19);
    }
    case "tomorrow8":
      return at(1, 8);
    case "weekend": {
      const dow = now.getDay(); // 0 周日 .. 6 周六
      const daysToSat = (6 - dow + 7) % 7 || 7;
      return at(daysToSat, 8);
    }
    case "monday8": {
      const dow = now.getDay();
      const daysToMon = ((1 - dow + 7) % 7) || 7;
      return at(daysToMon, 8);
    }
  }
}

/** 把 datetime-local 字符串（YYYY-MM-DDTHH:mm）转成时间戳 */
export function parseLocalDateTime(v: string): number | null {
  if (!v) return null;
  const t = new Date(v).getTime();
  return Number.isNaN(t) ? null : t;
}

export function toLocalInputValue(ts: number): string {
  const d = new Date(ts);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function clamp(n: number, min: number, max: number) {
  return Math.min(max, Math.max(min, n));
}

export function stripTags(html: string): string {
  return html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();
}

export function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

const UNSAFE_TAGS = "script,style,iframe,object,embed,form,noscript,frame,frameset,link,meta,base";

/**
 * 第二层清洗：主窗口会把 HTML 直接插入 DOM（写信区、引用），而主窗口拥有全部 IPC 权限，
 * 所以不能只依赖后端 ammonia。这里去掉脚本类标签、on* 事件属性、javascript: 链接与 style 里的 url()/expression。
 */
export function safeHtml(html: string): string {
  if (typeof DOMParser === "undefined") return "";
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html");
  doc.body.querySelectorAll(UNSAFE_TAGS).forEach((el) => el.remove());
  doc.body.querySelectorAll("*").forEach((el) => {
    for (const attr of Array.from(el.attributes)) {
      const name = attr.name.toLowerCase();
      const v = attr.value.replace(/\s/g, "").toLowerCase();
      const badUrl = (name === "href" || name === "src" || name === "action" || name === "xlink:href") && /^(javascript|vbscript):/.test(v);
      const badStyle = name === "style" && /url\(|expression\(|javascript:|@import|behavior/.test(v);
      if (name.startsWith("on") || badUrl || badStyle) el.removeAttribute(attr.name);
    }
  });
  return doc.body.innerHTML;
}

/** 回复/转发时的引用块（lang 决定引用头的语言） */
export function quoteBlock(fromLabel: string, dateLabel: string, html: string, text?: string, lang: Lang = "zh"): string {
  const raw = html && html.trim() ? html : `<p>${escapeHtml(text ?? "").replace(/\n/g, "<br>")}</p>`;
  const body = safeHtml(raw);
  const dl = escapeHtml(dateLabel);
  const fl = escapeHtml(fromLabel);
  const head = {
    zh: `${dl} ${fl} 写道：`,
    en: `On ${dl}, ${fl} wrote:`,
    ja: `${dl}、${fl} さんは書きました：`,
    ko: `${dl}에 ${fl} 님이 작성:`,
  }[lang];
  return `<br><br><div class="quote-meta" style="color:#888;font-size:12px">${head}</div><blockquote style="margin:8px 0 0 0;padding-left:12px;border-left:2px solid #c7c7cc;color:#555">${body}</blockquote>`;
}

export function reSubject(subject: string): string {
  return /^\s*(re|回复)[:：]/i.test(subject) ? subject : `Re: ${subject}`;
}

export function fwdSubject(subject: string): string {
  return /^\s*(fwd?|转发)[:：]/i.test(subject) ? subject : `Fwd: ${subject}`;
}
