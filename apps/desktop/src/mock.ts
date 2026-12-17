// 浏览器里（无 Tauri）使用的内存假后端。命令语义与 DESIGN.md 一致，
// 改动都真的生效：标记、归档、发送进 outbox 后倒计时变 sent、撤回、稍后提醒、搜索、联系人补全，并模拟事件推送。
import type { CliAccess, CliStatus, Contact } from "./types";
import type {
  MailRule,
  RuleAction,
  RuleConditions,
  RuleSaveResult,
  BlockAction,
  BlockImportResult,
  BlockLogEntry,
  BlockPreview,
  BlockRule,
  BlockScope,
  DateCount,
  DateRange,
  MailboxRef,
  MoveResult,
  OAuthPayload,
  Account,
  AddAccountInput,
  Address,
  ChangedPayload,
  Draft,
  Folder,
  FolderRole,
  Id,
  ListQuery,
  ListResult,
  MessageDetail,
  MessageSummary,
  NewMailPayload,
  OpFailedPayload,
  OutboxItem,
  ProviderPreset,
  Settings,
} from "./types";
import { parseSearch } from "./searchSyntax";

const MIN = 60_000;
const DAY = 24 * 60 * MIN;

// ---------------------------------------------------------------------------
// 事件总线
// ---------------------------------------------------------------------------
type Handler = (payload: unknown) => void;
const listeners = new Map<string, Set<Handler>>();

function emit(event: string, payload: unknown) {
  listeners.get(event)?.forEach((h) => {
    try {
      h(payload);
    } catch (e) {
      console.error(e);
    }
  });
}

export function mockListen<T>(event: string, handler: (payload: T) => void): () => void {
  const set = listeners.get(event) ?? new Set<Handler>();
  set.add(handler as Handler);
  listeners.set(event, set);
  return () => set.delete(handler as Handler);
}

// ---------------------------------------------------------------------------
// 服务商预设
// ---------------------------------------------------------------------------
const PRESETS: ProviderPreset[] = [
  {
    id: "qq",
    name: "QQ 邮箱",
    domains: ["qq.com", "foxmail.com"],
    imap: { host: "imap.qq.com", port: 993, security: "tls" },
    smtp: { host: "smtp.qq.com", port: 465, security: "tls" },
    helpUrl: "https://wx.mail.qq.com/",
    authHint: "在 QQ 邮箱「设置 → 账户」里开启 IMAP/SMTP 服务，按提示发送短信后获得 16 位授权码。",
  },
  {
    id: "163",
    name: "网易 163 邮箱",
    domains: ["163.com"],
    imap: { host: "imap.163.com", port: 993, security: "tls" },
    smtp: { host: "smtp.163.com", port: 465, security: "tls" },
    helpUrl: "https://mail.163.com/",
    authHint: "在网页版「设置 → POP3/SMTP/IMAP」中开启服务，并设置客户端授权密码。",
  },
  {
    id: "126",
    name: "网易 126 邮箱",
    domains: ["126.com"],
    imap: { host: "imap.126.com", port: 993, security: "tls" },
    smtp: { host: "smtp.126.com", port: 465, security: "tls" },
    helpUrl: "https://mail.126.com/",
    authHint: "在网页版「设置 → POP3/SMTP/IMAP」中开启服务，并设置客户端授权密码。",
  },
  {
    id: "yeah",
    name: "Yeah 邮箱",
    domains: ["yeah.net"],
    imap: { host: "imap.yeah.net", port: 993, security: "tls" },
    smtp: { host: "smtp.yeah.net", port: 465, security: "tls" },
    authHint: "与 163 邮箱相同，在网页版设置中开启 IMAP/SMTP 并获取客户端授权密码。",
  },
  {
    id: "exmail",
    name: "腾讯企业邮",
    domains: ["exmail.qq.com"],
    imap: { host: "imap.exmail.qq.com", port: 993, security: "tls" },
    smtp: { host: "smtp.exmail.qq.com", port: 465, security: "tls" },
    authHint: "在企业邮箱「设置 → 邮箱绑定 → 客户端专用密码」中生成密码。",
  },
  {
    id: "aliyun",
    name: "阿里企业邮箱",
    domains: ["aliyun-corp.com"],
    imap: { host: "imap.qiye.aliyun.com", port: 993, security: "tls" },
    smtp: { host: "smtp.qiye.aliyun.com", port: 465, security: "tls" },
    authHint: "在企业邮箱设置中开启 IMAP/SMTP，并使用客户端专用密码登录。",
  },
  {
    id: "sina",
    name: "新浪邮箱",
    domains: ["sina.com", "sina.cn"],
    imap: { host: "imap.sina.com", port: 993, security: "tls" },
    smtp: { host: "smtp.sina.com", port: 465, security: "tls" },
    authHint: "在邮箱设置中开启 IMAP/SMTP 服务，并生成客户端授权码。",
  },
  {
    id: "gmail",
    name: "Gmail",
    domains: ["gmail.com", "googlemail.com"],
    imap: { host: "imap.gmail.com", port: 993, security: "tls" },
    smtp: { host: "smtp.gmail.com", port: 465, security: "tls" },
    oauthProvider: "gmail",
    helpUrl: "https://support.google.com/accounts/answer/185833",
    authHint: "需开启两步验证，然后在 Google 账号中生成「应用专用密码」，填入这里的授权码位置。",
  },
  {
    id: "outlook",
    name: "Outlook / Hotmail",
    domains: ["outlook.com", "hotmail.com", "live.com", "msn.com"],
    imap: { host: "outlook.office365.com", port: 993, security: "tls" },
    smtp: { host: "smtp.office365.com", port: 587, security: "starttls" },
    helpUrl: "https://support.microsoft.com/",
    authHint: "若账号开启了两步验证，请在账户安全页面生成应用密码；个人账号可能需要 OAuth 授权。",
  },
  {
    id: "icloud",
    name: "iCloud 邮件",
    domains: ["icloud.com", "me.com", "mac.com"],
    imap: { host: "imap.mail.me.com", port: 993, security: "tls" },
    smtp: { host: "smtp.mail.me.com", port: 587, security: "starttls" },
    helpUrl: "https://support.apple.com/102525",
    authHint: "在 Apple ID 账户页面生成「App 专用密码」，用它代替登录密码。",
  },
  {
    id: "yahoo",
    name: "Yahoo Mail",
    domains: ["yahoo.com", "yahoo.com.cn"],
    imap: { host: "imap.mail.yahoo.com", port: 993, security: "tls" },
    smtp: { host: "smtp.mail.yahoo.com", port: 465, security: "tls" },
    helpUrl: "https://help.yahoo.com/kb/SLN15241.html",
    authHint: "在账户安全设置中生成应用专用密码。",
  },
];

// ---------------------------------------------------------------------------
// 状态
// ---------------------------------------------------------------------------
const ACC_QQ = "acc-qq";
const ACC_GM = "acc-gmail";

let accounts: Account[] = [
  {
    id: ACC_QQ,
    email: "linwei@example.com",
    displayName: "林微",
    color: "#3B82F6",
    imap: { host: "imap.qq.com", port: 993, security: "tls" },
    smtp: { host: "smtp.qq.com", port: 465, security: "tls" },
    username: "linwei@example.com",
    signature: "<p>—<br>林微 · 独立设计师<br>linwei.studio</p>",
    authType: "password",
    status: "ok",
    lastSyncAt: Date.now() - 2 * MIN,
    enabled: true,
  },
  {
    id: ACC_GM,
    email: "wei.lin@example.org",
    displayName: "Wei Lin",
    color: "#0EA5A4",
    imap: { host: "imap.gmail.com", port: 993, security: "tls" },
    smtp: { host: "smtp.gmail.com", port: 465, security: "tls" },
    username: "wei.lin@example.org",
    signature: "<p>Best,<br>Wei</p>",
    authType: "oauth2",
    status: "ok",
    lastSyncAt: Date.now() - 4 * MIN,
    enabled: true,
  },
];

const SPECIAL: Record<string, { name: string; role: FolderRole; path: string }[]> = {
  [ACC_QQ]: [
    { name: "收件箱", role: "inbox", path: "INBOX" },
    { name: "已发送", role: "sent", path: "Sent Messages" },
    { name: "草稿箱", role: "drafts", path: "Drafts" },
    { name: "归档", role: "archive", path: "Archive" },
    { name: "已删除", role: "trash", path: "Deleted Messages" },
    { name: "垃圾邮件", role: "junk", path: "Junk" },
    { name: "项目资料", role: "other", path: "Projects" },
    // 第 43 节演示：多个自定义文件夹，用来看「更多」里按账号分组
    { name: "订阅邮件", role: "other", path: "Newsletters" },
    { name: "漏洞库", role: "other", path: "Bugs" },
    { name: "报价单", role: "other", path: "Quotes" },
  ],
  [ACC_GM]: [
    { name: "Inbox", role: "inbox", path: "INBOX" },
    { name: "Sent", role: "sent", path: "[Gmail]/Sent Mail" },
    { name: "Drafts", role: "drafts", path: "[Gmail]/Drafts" },
    { name: "All Mail", role: "all", path: "[Gmail]/All Mail" },
    { name: "Trash", role: "trash", path: "[Gmail]/Trash" },
    { name: "Spam", role: "junk", path: "[Gmail]/Spam" },
    { name: "Design Refs", role: "other", path: "Design Refs" },
    // 第 43 节演示：多个自定义文件夹，用来看「更多」里按账号分组
    { name: "Receipts", role: "other", path: "Receipts" },
    { name: "Client Work", role: "other", path: "Client Work" },
  ],
};

let folders: Folder[] = [];
function buildFolders(accountId: Id) {
  const specs = SPECIAL[accountId] ?? [
    { name: "INBOX", role: "inbox" as const, path: "INBOX" },
    { name: "Sent", role: "sent" as const, path: "Sent" },
    { name: "Drafts", role: "drafts" as const, path: "Drafts" },
    { name: "Archive", role: "archive" as const, path: "Archive" },
    { name: "Trash", role: "trash" as const, path: "Trash" },
    { name: "Junk", role: "junk" as const, path: "Junk" },
  ];
  for (const s of specs) {
    folders.push({
      id: `${accountId}/${s.role}${s.role === "other" ? "-" + s.path : ""}`,
      accountId,
      name: s.name,
      path: s.path,
      role: s.role,
      unread: 0,
      total: 0,
    });
  }
}
buildFolders(ACC_QQ);
buildFolders(ACC_GM);

interface Msg extends MessageDetail {
  /** 远程图片被拦截前的 html（图片 src 为 data-blocked-src） */
  blockedRemote?: boolean;
}
let messages: Msg[] = [];
const fullHtmlCache = new Map<Id, string>();
let outbox: OutboxItem[] = [];
const SETTINGS_KEY = "100mail.settings.mock";
const CLI_KEY = "100mail.cli.mock";
let mockCliInstalled = false;
let cliAccess: CliAccess = loadMockCliAccess();
function loadMockCliAccess(): CliAccess {
  try {
    const raw = localStorage.getItem(CLI_KEY);
    if (raw) return { enabled: false, accounts: [], level: "read", ...JSON.parse(raw) };
  } catch {
    /* 忽略损坏的假数据 */
  }
  return { enabled: false, accounts: [], level: "read" };
}
function mockCliStatus(): CliStatus {
  return {
    bundled: true,
    binaryPath: "/Applications/100mail.app/Contents/Resources/bin/100mail",
    linkPath: "~/.local/bin/100mail",
    installed: mockCliInstalled,
    inPath: false,
    example: "100mail list --unread --limit 5",
  };
}
const DEFAULT_MOCK_SETTINGS: Settings = {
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
/** 浏览器下没有 Rust 端的 kv 存储，设置（主题、界面大小等）存 localStorage，刷新后保持 */
function loadMockSettings(): Settings {
  try {
    const v = JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? "null");
    if (v && typeof v === "object") return { ...DEFAULT_MOCK_SETTINGS, ...v };
  } catch {
    /* ignore */
  }
  return { ...DEFAULT_MOCK_SETTINGS };
}
let settings: Settings = loadMockSettings();

let seq = 1000;
const newId = (p: string) => `${p}-${(seq++).toString(36)}`;

// ---------------------------------------------------------------------------
// 工具
// ---------------------------------------------------------------------------
function esc(s: string) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

// 发件人品牌图标（演示用）：简化的几何品牌标，不是官方商标图形。键为域名（含子域名匹配）。
const SENDER_BRANDS: Record<string, string> = {
  "github.com":
    '<rect width="64" height="64" rx="14" fill="#24292f"/><circle cx="32" cy="30" r="17" fill="#fff"/><circle cx="26" cy="29" r="4" fill="#24292f"/><circle cx="38" cy="29" r="4" fill="#24292f"/><path d="M24 40q8 6 16 0" stroke="#24292f" stroke-width="3" fill="none" stroke-linecap="round"/>',
  "google.com":
    '<rect width="64" height="64" rx="14" fill="#fff" stroke="#e8e9ea"/><text x="32" y="44" text-anchor="middle" font-family="Arial,sans-serif" font-size="34" font-weight="700"><tspan fill="#4285f4">G</tspan></text>',
  "linear.app":
    '<rect width="64" height="64" rx="14" fill="#5e6ad2"/><path d="M18 40L40 18M22 46L46 22M14 34L30 50" stroke="#fff" stroke-width="4" stroke-linecap="round"/>',
  "medium.com":
    '<rect width="64" height="64" rx="14" fill="#000"/><ellipse cx="22" cy="32" rx="8" ry="11" fill="#fff"/><ellipse cx="40" cy="32" rx="4.5" ry="11" fill="#fff"/><rect x="47" y="21" width="3" height="22" fill="#fff"/>',
  "dropbox.com":
    '<rect width="64" height="64" rx="14" fill="#0061ff"/><path d="M32 16l-12 8 12 8-12 8 12 8 12-8-12-8 12-8-12-8z" fill="#fff"/>',
};

/** 品牌域名 → data URL；未知域名返回 null（界面回退首字母头像） */
function senderIconFor(domain: string): string | null {
  const d = domain.trim().toLowerCase();
  const key = Object.keys(SENDER_BRANDS).find((k) => d === k || d.endsWith(`.${k}`));
  if (!key) return null;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">${SENDER_BRANDS[key]}</svg>`;
  return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`;
}

export function stripHtml(html: string): string {
  return html
    .replace(/<style[\s\S]*?<\/style>/gi, "")
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(/<\/(p|div|tr|h\d|li)>/gi, "\n")
    .replace(/<[^>]+>/g, "")
    .replace(/&nbsp;/g, " ")
    .replace(/&amp;/g, "&")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/\s+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function snippetOf(text: string): string {
  return text.replace(/\s+/g, " ").trim().slice(0, 120);
}

function bannerSvg(seedColor: string, title: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="600" height="240" viewBox="0 0 600 240">
<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${seedColor}"/><stop offset="1" stop-color="#1f2124"/></linearGradient></defs>
<rect width="600" height="240" fill="url(#g)"/>
<circle cx="520" cy="40" r="90" fill="#ffffff" fill-opacity=".12"/>
<circle cx="90" cy="220" r="120" fill="#ffffff" fill-opacity=".08"/>
<text x="40" y="120" font-family="sans-serif" font-size="40" font-weight="700" fill="#fff">${esc(title)}</text>
<text x="40" y="168" font-family="sans-serif" font-size="18" fill="#fff" fill-opacity=".8">Limited time · 限时活动</text>
</svg>`;
  return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
}

const BANNER_COLORS = ["#3B82F6", "#F97316", "#0EA5E9", "#10B981", "#EC4899"];

function wrapHtml(paragraphs: string[]): string {
  const body = paragraphs.map((p) => `<p style="margin:0 0 12px">${p}</p>`).join("");
  return `<div style="font-family:-apple-system,'PingFang SC',sans-serif;font-size:14px;line-height:1.75;color:#000">${body}</div>`;
}

function textToParas(text: string): string[] {
  return text.split(/\n+/).map((l) => esc(l));
}

// ---------------------------------------------------------------------------
// 种子邮件
// ---------------------------------------------------------------------------
interface Seed {
  a: "qq" | "gm";
  f: FolderRole | "proj";
  from?: [string, string];
  to?: [string, string];
  subj: string;
  ago: number; // 分钟
  flags?: string; // u 未读 s 星标 p 置顶 a 已回复
  thread?: string;
  text?: string;
  html?: string; // 完整 html（可含 {{banner}} 占位）
  att?: [string, number][];
  banner?: { text: string; color: number }; // 营销邮件：远程图片横幅
  snooze?: number; // 分钟后回到收件箱
  plain?: boolean; // 只有纯文本正文（不生成 html），比如 Markdown 写的邮件
}

const ME_QQ: [string, string] = ["林微", "linwei@example.com"];
const ME_GM: [string, string] = ["Wei Lin", "wei.lin@example.org"];

const SEEDS: Seed[] = [
  // ---- QQ 收件箱 ----
  { a: "qq", f: "inbox", from: ["王若溪", "ruoxi.wang@bytecraft.cn"], subj: "周五设计评审：请准备三版首页方案", ago: 4, flags: "up", thread: "t-review",
    text: "微，\n周五下午 2 点的评审会，请把首页的三版方案放到共享盘里。\n重点看一下信息层级，产品那边希望首屏就能看到「一键导入」入口。\n谢谢！\n—— 若溪" },
  { a: "qq", f: "inbox", from: ["王若溪", "ruoxi.wang@bytecraft.cn"], subj: "Re: 周五设计评审：请准备三版首页方案", ago: 48, thread: "t-review",
    text: "补充一下：客户那边可能会问到暗色模式，最好准备一张对比图。" },
  { a: "qq", f: "inbox", from: ["微信支付", "service@pay.weixin.qq.com"], subj: "您的账单已生成：11 月消费汇总", ago: 35, flags: "u",
    html: wrapHtml(["您好，您 11 月共产生 23 笔交易，合计 ¥2,814.50。", "<b>餐饮</b> ¥862.00 · <b>交通</b> ¥318.40 · <b>购物</b> ¥1,634.10", "点击下方查看明细，或在「账单」中导出 Excel。"]),
    text: "您好，您 11 月共产生 23 笔交易，合计 ¥2,814.50。\n餐饮 ¥862.00 · 交通 ¥318.40 · 购物 ¥1,634.10\n点击下方查看明细，或在「账单」中导出 Excel。" },
  { a: "qq", f: "inbox", from: ["GitHub", "noreply@github.com"], subj: "[prompt2app] Issue #482: 导出 PDF 时字体缺失", ago: 22, flags: "u",
    text: "@chenyu 在 #482 中留言：\n\n导出的 PDF 中中文字体显示为方框，macOS 13 以上复现。\n\n查看 Issue: https://github.com/example/prompt2app/issues/482" },
  { a: "qq", f: "inbox", from: ["陈昱", "chenyu@bytecraft.cn"], subj: "明天的排期能帮我确认一下吗", ago: 85, flags: "s",
    text: "嗨，明天 10 点的需求对齐我可能会晚 15 分钟，你那边先开始可以吗？\n另外把「导入」那张卡片的文案也帮我看下。" },
  { a: "qq", f: "inbox", from: ["周子航", "zihang@bytecraft.cn"], subj: "【周报】第 49 周 · 导入导出模块", ago: 150, flags: "u", plain: true,
    text: "# 第 49 周周报\n\n大家好，本周进展如下：\n\n## 已完成\n- **一键导入**上线，见 [PR #128](https://github.com/example/prompt2app/pull/128)\n- 修复 `export_pdf` 中文字体显示方框\n  - macOS 13 以上复现，已加回退字体\n- [x] 暗色模式对比图\n- [ ] 导出 Excel 的列宽自适应\n\n## 进度\n\n| 模块 | 状态 | 负责人 |\n|:---|:---:|---:|\n| 导入 | ✅ 已上线 | 子航 |\n| 导出 | 进行中 | 若溪 |\n\n> 下周一前请把评审意见回复到 Issue 里。\n\n```bash\npnpm build && pnpm test\n```\n\n---\n谢谢！\n子航" },
  { a: "qq", f: "inbox", from: ["京东物流", "noreply@jdl.com"], subj: "您的包裹已签收，感谢使用京东物流", ago: 190,
    text: "您的包裹（运单号 JD0088213907）已于 14:22 签收，签收人：本人。如有疑问请联系客服。" },
  { a: "qq", f: "inbox", from: ["Ada Park", "ada@northwind.io"], subj: "Invitation: Design sync — Thu 10:30", ago: 260, flags: "p",
    text: "Hi Wei,\n\nYou're invited to the weekly design sync on Thursday at 10:30 (Shanghai). Agenda: onboarding copy, empty states, and the export flow.\n\nSee you there,\nAda" },
  { a: "qq", f: "inbox", from: ["云图设计", "hello@yuntu.design"], subj: "【限时 5 折】年终字体包大促，只到周日", ago: 300, flags: "u", banner: { text: "年终字体大促", color: 0 },
    html: "", text: "年终字体大促，全场 5 折，活动截止周日 23:59。\n点击查看所有字体包与字重组合。" },
  { a: "qq", f: "inbox", from: ["财务部 · 李芳", "lifang@bytecraft.cn"], subj: "11 月报销单审批通过（附件：报销明细.xlsx）", ago: 420, flags: "a",
    att: [["报销明细-11月.xlsx", 48213], ["发票汇总.pdf", 512033]],
    text: "微，你的 11 月报销已审批通过，预计 3 个工作日内到账。明细见附件，有问题随时找我。" },
  { a: "qq", f: "inbox", from: ["Dropbox", "no-reply@dropbox.com"], subj: "你的空间即将用满", ago: 600, flags: "",
    text: "你的 Dropbox 已使用 92%。升级套餐或清理旧文件，避免同步暂停。" },
  { a: "qq", f: "inbox", from: ["Sophie Laurent", "sophie@atelier-lu.fr"], subj: "Fwd: Brand guidelines v4 — feedback needed", ago: 760, flags: "u", att: [["brand-guidelines-v4.pdf", 4210000], ["logo-variants.zip", 9830000]],
    text: "Hello Wei,\n\nPlease find the v4 brand guidelines attached, including the logo variants. Could you review section 3 (colour) before Monday?\n\nMerci,\nSophie" },
  { a: "qq", f: "inbox", from: ["小红书创作服务", "service@xiaohongshu.com"], subj: "你的笔记获得了 1,200 次曝光", ago: 1100,
    text: "你发布的《字体排版小技巧》本周获得 1,200 次曝光、86 次收藏。继续保持！" },
  { a: "qq", f: "inbox", from: ["阿里云", "noreply@service.aliyun.com"], subj: "域名 linwei.studio 将于 30 天后到期", ago: 1500, flags: "s",
    text: "您注册的域名 linwei.studio 将于 2026-12-31 到期，请及时续费，避免网站无法访问。" },
  { a: "qq", f: "inbox", from: ["Notion", "team@mail.notion.so"], subj: "Weekly digest: 3 pages edited by your team", ago: 2200,
    text: "本周你的团队编辑了 3 个页面：「产品路线图」「面试题库」「发布清单」。" },
  { a: "qq", f: "inbox", from: ["Ada Park", "ada@northwind.io"], subj: "Northwind 合作方案（草稿，请先看一下）", ago: 2900, flags: "u", thread: "t-northwind",
    text: "Wei，我整理了合作方案的初稿，主要是分成比例和里程碑。你看完给我一些意见，我们再拉客户。" },
  { a: "qq", f: "inbox", from: ["王若溪", "ruoxi.wang@bytecraft.cn"], subj: "下周一的站会改到 10:00 了", ago: 3300, snooze: 24 * 60,
    text: "各位，下周一站会改到 10:00，会议室 B。麻烦大家提前把昨天的进展写到看板上。" },
  { a: "qq", f: "inbox", from: ["张磊", "zhanglei@bytecraft.cn"], subj: "接口文档 v2 已更新，请注意鉴权字段变化", ago: 3900, flags: "s", thread: "t-api",
    text: "v2 接口文档已经更新，主要变化是鉴权从 header 改成了 Bearer，老字段保留到 1 月底。" },
  { a: "qq", f: "inbox", from: ["张磊", "zhanglei@bytecraft.cn"], subj: "Re: 接口文档 v2 已更新，请注意鉴权字段变化", ago: 3700, thread: "t-api",
    text: "确认收到，前端这边会在本周五前切换到新鉴权。" },
  { a: "qq", f: "inbox", from: ["张磊", "zhanglei@bytecraft.cn"], subj: "Re: 接口文档 v2 已更新，请注意鉴权字段变化", ago: 3500, flags: "u", thread: "t-api",
    text: "好的，切换之后记得在测试环境跑一遍登录回归，有问题直接在群里@我。" },
  { a: "qq", f: "inbox", from: ["Stripe", "receipts@stripe.com"], subj: "Receipt from Northwind Labs — $48.00", ago: 4800,
    text: "Thanks for your payment of $48.00 to Northwind Labs. Receipt #1042-8831." },
  { a: "qq", f: "inbox", from: ["读书会", "club@readers.cn"], subj: "本周共读：《设计的隐形规则》第三章", ago: 5600, flags: "s",
    text: "本周我们读第三章「留白与节奏」，周四晚 8 点线上分享。欢迎带上你的读书笔记。" },
  { a: "qq", f: "inbox", from: ["Mona Kim", "mona@kimlab.kr"], subj: "Hi from Seoul — coffee next time I'm in Shanghai?", ago: 9000,
    text: "Hi Wei! I'll be in Shanghai the second week of December. Would love to grab coffee and see the new studio." },
  { a: "qq", f: "inbox", from: ["体检中心", "checkup@hospital.cn"], subj: "体检报告已出，请登录查询", ago: 2 * 60 * 24, flags: "u",
    text: "您的年度体检报告已出具，请登录公众号「健康档案」查询。如有异常指标，我们的医生会电话与您联系。" },
  // ---- Gmail 收件箱 ----
  { a: "gm", f: "inbox", from: ["Figma", "no-reply@figma.com"], subj: "Wei, your team shared 'Onboarding v3' with you", ago: 12, flags: "u",
    text: "Priya Shah shared 'Onboarding v3' with you. Open the file to leave comments." },
  { a: "gm", f: "inbox", from: ["Priya Shah", "priya@northwind.io"], subj: "Re: Northwind pricing tiers", ago: 58, flags: "up", thread: "t-pricing",
    text: "Pricing tiers look good. One concern: the enterprise tier needs SSO in the base price, or we'll lose the deal. Thoughts?" },  { a: "gm", f: "inbox", from: ["Priya Shah", "priya@northwind.io"], subj: "Re: Northwind pricing tiers", ago: 30, flags: "u", thread: "t-pricing",
    text: "SSO in base, got it. I'll update the deck tonight and send it before the call tomorrow." },
  { a: "gm", f: "inbox", from: ["Medium Daily Digest", "noreply@medium.com"], subj: "Your daily digest: 'Why calm software wins'", ago: 180, banner: { text: "Daily Digest", color: 1 },
    text: "Top stories picked for you today: Why calm software wins, The return of the sidebar, Designing for the second screen." },
  { a: "gm", f: "inbox", from: ["Linear", "notifications@linear.app"], subj: "[100mail] MAIL-17 assigned to you", ago: 340, flags: "u",
    text: "Lin Zhao assigned MAIL-17 'Snooze picker keyboard support' to you. Priority: High." },
  { a: "gm", f: "inbox", from: ["Google", "no-reply@accounts.google.com"], subj: "Security alert: new sign-in on Mac", ago: 480,
    text: "A new sign-in was detected on a Mac device in Shanghai. If this was you, no action is needed." },
  { a: "gm", f: "inbox", from: ["Ruby Chen", "ruby@studio-hue.com"], subj: "Portfolio review slot — Dec 9?", ago: 900, flags: "s",
    text: "Hey Wei, would you be up for reviewing my portfolio on December 9th? I can do any time after 3pm." },
  { a: "gm", f: "inbox", from: ["Substack", "hi@substack.com"], subj: "New from Design Notes: 'Typography in six sentences'", ago: 1300, banner: { text: "Design Notes", color: 2 },
    text: "A short field guide to type: contrast, rhythm, and the quiet power of a good line height." },
  { a: "gm", f: "inbox", from: ["Amazon.com", "auto-confirm@amazon.com"], subj: "Your order has shipped", ago: 1800, banner: { text: "Shipped", color: 3 },
    text: "Your order #114-5520091 has shipped and should arrive Thursday. Track your package in the Amazon app." },
  { a: "gm", f: "inbox", from: ["Lin Zhao", "lin.zhao@northwind.io"], subj: "Launch checklist for next week", ago: 2500, flags: "u", att: [["launch-checklist.md", 6120]],
    text: "Hi Wei, the launch checklist is attached. Items 4 and 7 still need an owner. Can you take 4?" },
  { a: "gm", f: "inbox", from: ["Cloudflare", "noreply@cloudflare.com"], subj: "Your Workers usage report for November", ago: 3100,
    text: "Your Workers usage for November: 1.2M requests, 0 errors. Thanks for building with us." },
  { a: "gm", f: "inbox", from: ["Ryan Ito", "ryan@kiwi-dev.jp"], subj: "Typefaces you might like for the Japanese build", ago: 4100, flags: "u", att: [["jp-fonts-preview.png", 820340]],
    text: "Attached are a few Japanese typefaces I tested in the build. The third one looks the cleanest at 14px." },
  { a: "gm", f: "inbox", from: ["Spotify", "no-reply@spotify.com"], subj: "Your 2026 listening recap is ready", ago: 6200, banner: { text: "2026 Recap", color: 4 },
    text: "You listened to 412 hours of music this year. See your top artists and genres." },
  { a: "gm", f: "inbox", from: ["Patagonia", "news@patagonia.com"], subj: "Winter layers are here — 20% off for members", ago: 7000, banner: { text: "Winter Layers", color: 0 },
    text: "Stay warm this season. Members get 20% off the full winter collection through Sunday." },  // ---- 已发送 ----
  { a: "qq", f: "sent", from: ME_QQ, to: ["", "ruoxi.wang@bytecraft.cn"], subj: "Re: 周五设计评审：请准备三版首页方案", ago: 52,
    text: "收到，三版都会放到共享盘，另外暗色对比图我今晚补上。" },
  { a: "qq", f: "sent", from: ME_QQ, to: ["", "lifang@bytecraft.cn"], subj: "报销材料已补齐", ago: 900,
    text: "李芳你好，发票原件已经寄到前台，电子版都在附件里，麻烦确认一下。" },
  { a: "qq", f: "sent", from: ME_QQ, to: ["", "sophie@atelier-lu.fr"], subj: "Re: Brand guidelines v4 — feedback needed", ago: 4000,
    text: "Hi Sophie, thanks for the guidelines. Section 3 looks good; I'll send colour notes by Monday." },
  { a: "gm", f: "sent", from: ME_GM, to: ["", "priya@northwind.io"], subj: "Re: Northwind pricing tiers", ago: 110,
    text: "Agreed on SSO in the base tier. I'll update the deck and send it before the call." },
  { a: "gm", f: "sent", from: ME_GM, to: ["", "ruby@studio-hue.com"], subj: "Re: Portfolio review slot — Dec 9?", ago: 1000,
    text: "Dec 9 works for me — 4pm at the studio? I'll send the calendar invite." },
  // ---- 草稿 ----
  { a: "qq", f: "drafts", from: ME_QQ, to: ["", "ada@northwind.io"], subj: "合作方案补充说明（未完成）", ago: 30,
    text: "Ada，关于分成比例我想再确认一下两个数字……" },
  { a: "gm", f: "drafts", from: ME_GM, to: ["", "lin.zhao@northwind.io"], subj: "Launch checklist owners", ago: 200,
    text: "Lin, here's my proposal for owners: item 4 to me, item 7 to Priya." },
  { a: "qq", f: "drafts", from: ME_QQ, to: ["", "zhanglei@bytecraft.cn"], subj: "Re: 接口文档 v2 鉴权字段", ago: 75, thread: "t-draft-api",
    text: "张磊，鉴权字段我这边改好了，还差一个回调地址……" },
  { a: "qq", f: "drafts", from: ME_QQ, to: ["", "zhanglei@bytecraft.cn"], subj: "Re: 接口文档 v2 鉴权字段", ago: 140, thread: "t-draft-api",
    text: "（上一版草稿）张磊，鉴权字段……" },
  { a: "gm", f: "sent", from: ME_GM, to: ["", "hello@studio-hue.com"], subj: "Re: Typography sketches", ago: 8100,
    text: "Thanks Hue team, the sketches look great. Can we lock the display face this week?" },
  // ---- 归档 ----
  { a: "qq", f: "archive", from: ["滴滴出行", "noreply@didiglobal.com"], subj: "11 月出行报告", ago: 6000,
    text: "11 月你共出行 18 次，主要集中在工作日上班时段。" },
  { a: "qq", f: "archive", from: ["Ada Park", "ada@northwind.io"], subj: "Kickoff notes (Oct)", ago: 9800,
    text: "Kickoff notes: scope, timeline, owners. Full doc linked in the notion page." },
  { a: "gm", f: "archive", from: ["GitHub", "noreply@github.com"], subj: "[prompt2app] PR #311 merged", ago: 12000,
    text: "Lin Zhao merged 'feat: sidebar collapse' into main." },
  // ---- 垃圾 ----
  { a: "qq", f: "junk", from: ["限时福利", "promo@xyz-deal.biz"], subj: "恭喜您中奖！立即领取 iPhone", ago: 2000,
    text: "您已被选为幸运用户，点击链接领取大奖。" },
  // ---- 废纸篓 ----
  { a: "qq", f: "trash", from: ["Hotel Hub", "booking@hotelhub.com"], subj: "Booking cancelled", ago: 4500,
    text: "Your booking has been cancelled. No charge applied." },
  { a: "gm", f: "trash", from: ["Tinder", "noreply@tinder.com"], subj: "You have new matches", ago: 5000, text: "You have 3 new matches." },
  // ---- 项目资料 ----
  { a: "qq", f: "proj", from: ["林微", "linwei@example.com"], to: ["", "design@bytecraft.cn"], subj: "设计规范 v3.2（PDF）", ago: 7200, att: [["设计规范-v3.2.pdf", 2894112]],
    text: "设计规范更新到 v3.2，主要改动在色彩与间距。" },
  { a: "qq", f: "proj", from: ["王若溪", "ruoxi.wang@bytecraft.cn"], subj: "用户访谈纪要 · 第 4 批", ago: 7500,
    text: "本批 6 位用户，共同痛点：找不到历史附件、稍后提醒不够灵活。" },
  { a: "gm", f: "proj", from: ["Wei Lin", "wei.lin@example.org"], subj: "Typography tokens (JSON)", ago: 7600, att: [["tokens.json", 12334]],
    text: "Tokens exported. Base font: 14px / 1.5, display: 28px / 1.2." },
];

function makeMessage(s0: Seed, index: number): Msg {
  const s = s0;
  const accountId = s.a === "qq" ? ACC_QQ : ACC_GM;
  const roleTarget: FolderRole | "proj" = s.f;
  let folder: Folder | undefined;
  if (roleTarget === "proj") folder = folders.find((x) => x.accountId === accountId && x.role === "other");
  else folder = folders.find((x) => x.accountId === accountId && (x.role === roleTarget || (roleTarget === "archive" && x.role === "all")));
  if (!folder) throw new Error("no folder for seed " + s.subj);

  const id = `m${index}`;
  const isSent = roleTarget === "sent";
  const fromTuple = (s.from ?? ["", ""]) as [string, string];
  const from: Address = { name: fromTuple[0], email: fromTuple[1] };
  const toList: Address[] = s.to && s.to[1] ? [{ name: s.to[0] || undefined, email: s.to[1] }] : [];
  const date = Date.now() - s.ago * MIN;
  const flags = s.flags ?? "";

  // 正文
  let text = s.text ?? "";
  let html = s.html ?? "";
  let remoteHtml = "";
  let hasRemote = false;
  if (s.banner) {
    hasRemote = true;
    const color = BANNER_COLORS[s.banner.color % BANNER_COLORS.length];
    const headline = s.banner.text;
    const ps = textToParas(text || s.subj);
    const inner = `<img src="https://img.cdn-mail.example/${id}/banner.png" alt="${esc(headline)}" width="600" style="display:block;width:100%;max-width:600px;height:auto;border:0">`;
    const body = wrapHtml(ps);
    // 远程图片占位（DESIGN：默认替换为 data-blocked-src，阻止加载）
    html = `<div style="max-width:600px;margin:0 auto;font-family:-apple-system,sans-serif">${inner
      .replace('src="https://img.cdn-mail.example/' + id + '/banner.png"', `data-blocked-src="${bannerSvg(color, headline)}"`)}${body}</div>`;
    remoteHtml = `<div style="max-width:600px;margin:0 auto;font-family:-apple-system,sans-serif">${inner.replace(
      'src="https://img.cdn-mail.example/' + id + '/banner.png"',
      `src="${bannerSvg(color, headline)}"`,
    )}${body}</div>`;
    fullHtmlCache.set(id, remoteHtml);
  } else if (!html && text && s.plain) {
    // 和后端 text_to_html 一样：纯文本转义后把换行换成 <br>
    html = `<div>${esc(text).replace(/\n/g, "<br>")}</div>`;
  } else if (!html && text) {
    html = wrapHtml(textToParas(text));
  } else if (html && !text) {
    text = stripHtml(html);
  }
  if (!s.banner && html) fullHtmlCache.set(id, html);
  if (!text && html) text = stripHtml(html);

  // 线程
  const threadId = s.thread ? `th-${s.thread}` : id;

  const attachments = (s.att ?? []).map(([filename, size], i) => ({
    id: `${id}-att${i}`,
    filename,
    mimeType: guessMime(filename),
    size,
    inline: false,
  }));

  const detail: Msg = {
    id,
    accountId,
    folderId: folder.id,
    threadId,
    subject: s.subj,
    from,
    // 收件人只存地址、不存中文显示名：界面按语言显示「我 / Me」（Reader 里 isMe 判断）
    to: isSent ? toList : toList.length ? toList : [{ email: accountId === ACC_QQ ? ME_QQ[1] : ME_GM[1] }],
    cc: [],
    date,
    snippet: snippetOf(text),
    seen: isSent || !flags.includes("u"),
    flagged: flags.includes("s"),
    pinned: flags.includes("p"),
    answered: flags.includes("a") || (isSent && s.subj.startsWith("Re:")),
    hasAttachments: attachments.length > 0,
    snoozeUntil: s.snooze ? Date.now() + s.snooze * MIN : undefined,
    threadCount: 1,
    replyTo: [],
    bcc: [],
    messageIdHeader: `<${id}@mock.100mail.local>`,
    inReplyTo: undefined,
    references: [],
    html: s.banner ? blockedVersion(html) : html,
    text,
    hasRemoteImages: hasRemote,
    attachments,
  };
  if (s.banner) detail.html = html;
  if (roleTarget === "drafts") detail.seen = true;
  return detail;
}

function blockedVersion(html: string): string {
  return html; // 默认 html 已是「远程图片被拦截」形态
}

function guessMime(name: string): string {
  const ext = name.split(".").pop()?.toLowerCase() ?? "";
  const map: Record<string, string> = {
    pdf: "application/pdf",
    xlsx: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    zip: "application/zip",
    png: "image/png",
    md: "text/markdown",
    json: "application/json",
  };
  return map[ext] ?? "application/octet-stream";
}

function seedMessages() {
  messages = SEEDS.map((s, i) => makeMessage(s, i + 1));
  // 线程计数（同一会话的邮件数，跨文件夹）
  for (const m of messages) {
    m.threadCount = messages.filter((x) => x.threadId === m.threadId && x.accountId === m.accountId).length;
  }
  // 线程里的 replyTo / references 与 inReplyTo，仅演示
  for (const m of messages) {
    const prev = messages.find((x) => x.threadId === m.threadId && x.id !== m.id && x.date < m.date);
    if (prev) {
      m.inReplyTo = prev.messageIdHeader;
      m.references = [prev.messageIdHeader!];
    }
  }
  refreshCounts();
}

function refreshCounts() {
  for (const f of folders) {
    const inF = messages.filter((m) => m.folderId === f.id);
    f.total = inF.length;
    f.unread = inF.filter((m) => !m.seen && !m.snoozeUntil).length;
  }
}

seedMessages();

// ---------------------------------------------------------------------------
// 查询 / 过滤
// ---------------------------------------------------------------------------
function summaryOf(m: Msg): MessageSummary {
  const { html: _h, text: _t, replyTo: _r, bcc: _b, messageIdHeader: _mi, inReplyTo: _ir, references: _rf, hasRemoteImages: _hr, attachments: _a, ...rest } = m;
  void _h; void _t; void _r; void _b; void _mi; void _ir; void _rf; void _hr; void _a;
  return { ...rest };
}

function detailOf(m: Msg): MessageDetail {
  const full = { ...m };
  if (settings.loadRemoteImages === "always" && m.hasRemoteImages) {
    full.html = fullHtmlCache.get(m.id) ?? m.html;
    full.hasRemoteImages = false;
  }
  return full;
}

/** 第 37 节：停用账号的邮件不出现在任何列表、搜索、按日期统计里（与后端 build_filter 一致） */
function accountEnabled(id: Id): boolean {
  return accounts.find((a) => a.id === id)?.enabled !== false;
}

function inMailbox(m: Msg, mb: ListQuery["mailbox"]): boolean {
  if (!accountEnabled(m.accountId)) return false;
  switch (mb.kind) {
    case "role": {
      const f = folders.find((x) => x.id === m.folderId);
      if (!f || (f.role !== mb.role && !(mb.role === "archive" && f.role === "all"))) return false;
      if (mb.accountId && m.accountId !== mb.accountId) return false;
      return !m.snoozeUntil;
    }
    case "folder":
      return m.folderId === mb.folderId && !m.snoozeUntil;
    case "pinned":
      return m.pinned && !isTrash(m) && (!mb.accountId || m.accountId === mb.accountId);
    case "snoozed":
      return !!m.snoozeUntil;
    case "flagged":
      return m.flagged && !isTrash(m);
    case "scheduled":
      return false;
    case "everything":
      return !mb.accountId || m.accountId === mb.accountId;
  }
}

/** 搜索语法（与后端 search.rs 一致）：文本词命中主题/正文，from/to/cc 等按字段匹配 */
function matchSearch(m: Msg, input: string): boolean {
  const p = parseSearch(input);
  const lower = (x: string) => x.toLowerCase();
  const addrText = (a: { name?: string | null; email: string }) => lower(`${a.name ?? ""} ${a.email}`);
  const body = lower(`${m.subject}\n${m.text ?? ""}`);
  const fromText = addrText(m.from);
  for (const term of p.text) {
    const needle = lower(term);
    // 和后端一致：标题、正文，或发件人 / 收件人的名字、邮箱
    const hit = body.includes(needle) || fromText.includes(needle) || m.to.some((a) => addrText(a).includes(needle));
    if (!hit) return false;
  }
  for (const f of p.filters) {
    switch (f.k) {
      case "from":
        if (!fromText.includes(lower(f.v))) return false;
        break;
      case "to":
        if (!m.to.some((a) => addrText(a).includes(lower(f.v)))) return false;
        break;
      case "cc":
        if (!m.cc.some((a) => addrText(a).includes(lower(f.v)))) return false;
        break;
      case "with":
        if (![m.from, ...m.to, ...m.cc].some((a) => lower(a.email).includes(lower(f.v)))) return false;
        break;
      case "subject":
        if (!lower(m.subject).includes(lower(f.v))) return false;
        break;
      case "attachments":
        if (!m.hasAttachments) return false;
        break;
      case "in":
        if (folders.find((x) => x.id === m.folderId)?.role !== f.v) return false;
        break;
      case "unread":
        if (m.seen) return false;
        break;
      case "read":
        if (!m.seen) return false;
        break;
      case "flagged":
        if (!m.flagged) return false;
        break;
      case "since":
        if (m.date < f.t) return false;
        break;
      case "before":
        if (m.date >= f.t) return false;
        break;
    }
  }
  return true;
}

function isTrash(m: Msg) {
  return folders.find((x) => x.id === m.folderId)?.role === "trash";
}

function sortMessages(list: Msg[]) {
  return list.sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.date - a.date);
}

function listMessages(q: ListQuery): ListResult {
  let pool = messages.filter((m) => inMailbox(m, q.mailbox));
  if (q.unreadOnly) pool = pool.filter((m) => !m.seen);
  if (q.search?.trim()) {
    const input = q.search.trim();
    pool = pool.filter((m) => matchSearch(m, input));
  }
  let items: Msg[];
  if (q.threaded) {
    const byThread = new Map<string, Msg[]>();
    for (const m of pool) {
      const arr = byThread.get(m.threadId) ?? [];
      arr.push(m);
      byThread.set(m.threadId, arr);
    }
    items = [...byThread.values()].map((arr) => {
      const latest = [...arr].sort((a, b) => b.date - a.date)[0];
      const pinned = arr.some((x) => x.pinned);
      return { ...latest, pinned, threadCount: arr.length, seen: arr.every((x) => x.seen) };
    });
  } else {
    items = pool.map((m) => ({ ...m, threadCount: 1 }));
  }
  sortMessages(items);
  const total = items.length;
  const page = items.slice(q.offset, q.offset + q.limit).map(summaryOf);
  return { items: page, total };
}

function findMsg(id: Id): Msg {
  const m = messages.find((x) => x.id === id);
  if (!m) throw new Error("邮件不存在或已被删除");
  return m;
}

function touched(ids: Id[]): ChangedPayload[] {
  const byAcc = new Map<Id, Set<Id>>();
  for (const id of ids) {
    const m = messages.find((x) => x.id === id);
    if (!m) continue;
    const s = byAcc.get(m.accountId) ?? new Set<Id>();
    s.add(m.folderId);
    byAcc.set(m.accountId, s);
  }
  return [...byAcc.entries()].map(([accountId, s]) => ({ accountId, folderIds: [...s] }));
}

function notifyChanged(ids: Id[], extraFolderIds: Id[] = []) {
  refreshCounts();
  for (const p of touched(ids)) {
    emit("mail://changed", { ...p, folderIds: [...p.folderIds, ...extraFolderIds] });
  }
}

function roleFolder(accountId: Id, role: FolderRole): Folder | undefined {
  const list = folders.filter((f) => f.accountId === accountId);
  if (role === "archive") return list.find((f) => f.role === "archive") ?? list.find((f) => f.role === "all");
  return list.find((f) => f.role === role);
}

/** 第二轮：归档目标。没有 archive/all 时在「服务器」上创建「归档」（modified UTF-7 名 &X1JoYw-） */
function ensureArchive(accountId: Id): Folder {
  const found = roleFolder(accountId, "archive");
  if (found) return found;
  const f: Folder = { id: `${accountId}/archive-created`, accountId, name: "归档", path: "&X1JoYw-", role: "archive", unread: 0, total: 0 };
  folders.push(f);
  emit("mail://changed", { accountId, folderIds: [f.id] });
  return f;
}

function isArchiveFolder(folderId: Id): boolean {
  const f = folders.find((x) => x.id === folderId);
  return f?.role === "archive" || f?.role === "all";
}

// 归档撤销记录：token → 每封邮件的原文件夹，60 秒有效
const undoStore = new Map<Id, { at: number; items: { id: Id; from: Id }[] }>();

/** 第三轮：按日期归档的候选集（当前视图 + 日期范围；排除稍后提醒与已在归档目标里的邮件，与 DESIGN.md 一致） */
function rangeArgs(args: Args): DateRange {
  return {
    after: typeof args.after === "number" ? args.after : undefined,
    before: typeof args.before === "number" ? args.before : undefined,
  };
}

// ---------------------------------------------------------------------------
// 第 38 节：收件规则（浏览器里的假实现，匹配与校验和后端 rules.rs 一致）
// ---------------------------------------------------------------------------
let mailRules: MailRule[] = [];

function normalizeMockConditions(c: RuleConditions): RuleConditions {
  const fa = c.fromAddress?.trim().toLowerCase() || undefined;
  const fd = c.fromDomain?.trim().replace(/^@/, "").toLowerCase() || undefined;
  const sj = c.subjectContains?.trim() || undefined;
  if (fa && !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(fa)) throw new Error("发件人地址格式不对，应写作 name@xx.com");
  if (fd && !/^[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(fd)) throw new Error("域名格式不对，应写作 xx.com");
  if (!fa && !fd && !sj) throw new Error("请至少填写一个条件");
  return { fromAddress: fa, fromDomain: fd, subjectContains: sj };
}

function mailRuleMatches(c: RuleConditions, m: Msg): boolean {
  const email = m.from.email.trim().toLowerCase();
  if (c.fromAddress && email !== c.fromAddress) return false;
  if (c.fromDomain) {
    const dom = email.split("@")[1] ?? "";
    if (!(dom === c.fromDomain || dom.endsWith("." + c.fromDomain))) return false;
  }
  if (c.subjectContains && !m.subject.toLowerCase().includes(c.subjectContains.toLowerCase())) return false;
  return true;
}

/** 按路径找文件夹，没有就在「服务器」上创建（演示用，不编码名字） */
function folderByPathOrCreate(accountId: Id, path: string): Folder {
  const found = folders.find((f) => f.accountId === accountId && f.path === path);
  if (found) return found;
  const f: Folder = { id: `${accountId}/other-${path}`, accountId, name: path, path, role: "other", unread: 0, total: 0 };
  folders.push(f);
  emit("mail://changed", { accountId, folderIds: [f.id] });
  return f;
}

/** 规则动作：新文件夹名先在涉及的账号里创建，存成 folder */
function resolveMockAction(action: RuleAction, accountId?: Id): RuleAction {
  if (action.kind === "newFolder") {
    const name = action.name.trim();
    if (!name) throw new Error("请输入新文件夹的名字");
    const targets = accountId ? [accountId] : accounts.filter((a) => a.enabled).map((a) => a.id);
    for (const id of targets) folderByPathOrCreate(id, name);
    return { kind: "folder", path: name };
  }
  if (action.kind === "folder") {
    if (!action.path.trim()) throw new Error("请选择要移到的文件夹");
    if (action.path.trim().toUpperCase() === "INBOX") throw new Error("不能移到收件箱本身");
  }
  return action;
}

function applyRuleAction(rule: MailRule, m: Msg) {
  const a = rule.action;
  switch (a.kind) {
    case "markRead":
      m.seen = true;
      break;
    case "archive":
      m.folderId = ensureArchive(m.accountId).id;
      break;
    case "trash":
      m.folderId = roleFolder(m.accountId, "trash")?.id ?? m.folderId;
      break;
    case "folder":
      m.folderId = folderByPathOrCreate(m.accountId, a.path).id;
      break;
    default:
      break;
  }
}

/** 「同时处理已收到的」：收件箱里现有的符合条件邮件；返回处理的封数 */
function applyRuleToExisting(rule: MailRule): number {
  const targets = messages.filter(
    (m) =>
      accountEnabled(m.accountId) &&
      folders.find((f) => f.id === m.folderId)?.role === "inbox" &&
      (!rule.accountId || m.accountId === rule.accountId) &&
      mailRuleMatches(rule.conditions, m),
  );
  for (const m of targets) {
    applyRuleAction(rule, m);
    rule.hits += 1;
    rule.lastHitAt = Date.now();
  }
  refreshCounts();
  notifyChanged(targets.map((m) => m.id));
  return targets.length;
}

function dateCandidates(mb: MailboxRef, range: DateRange): Msg[] {
  if (range.before === undefined && range.after === undefined) throw new Error("请选择日期范围");
  if (range.before !== undefined && range.after !== undefined && range.before <= range.after) {
    throw new Error("日期范围不对：开始日期要早于结束日期");
  }
  return messages.filter(
    (m) =>
      inMailbox(m, mb) &&
      !m.snoozeUntil &&
      !isArchiveFolder(m.folderId) &&
      (range.after === undefined || m.date >= range.after) &&
      (range.before === undefined || m.date < range.before),
  );
}

function moveTo(ids: Id[], folderIdOf: (m: Msg) => Id | undefined) {
  const before = touched(ids);
  for (const id of ids) {
    const m = messages.find((x) => x.id === id);
    if (!m) continue;
    const target = folderIdOf(m);
    if (target) m.folderId = target;
  }
  refreshCounts();
  const after = touched(ids);
  for (const p of [...before, ...after]) emit("mail://changed", p);
}

// ---------------------------------------------------------------------------
// 发件箱
// ---------------------------------------------------------------------------
function draftToMessage(d: Draft, folderId: Id, id: Id, seen = true): Msg {
  const acc = accounts.find((a) => a.id === d.accountId);
  const plain = d.text ?? stripHtml(d.html);
  const m: Msg = {
    id,
    accountId: d.accountId,
    folderId,
    threadId: d.inReplyTo ? `th-reply-${d.inReplyTo}` : id,
    subject: d.subject,
    from: { name: acc?.displayName, email: acc?.email ?? "" },
    to: d.to,
    cc: d.cc,
    date: Date.now(),
    snippet: snippetOf(plain),
    seen,
    flagged: false,
    pinned: false,
    answered: false,
    hasAttachments: d.attachments.length > 0,
    threadCount: 1,
    replyTo: [],
    bcc: d.bcc,
    references: d.references,
    inReplyTo: d.inReplyTo,
    html: d.html,
    text: plain,
    hasRemoteImages: false,
    attachments: d.attachments.map((a, i) => ({
      id: `${id}-a${i}`,
      filename: a.filename,
      mimeType: guessMime(a.filename),
      size: a.size,
      inline: false,
    })),
  };
  if (d.replyToMessageId) {
    const orig = messages.find((x) => x.id === d.replyToMessageId);
    if (orig) m.threadId = orig.threadId;
  }
  return m;
}

function processOutbox() {
  const now = Date.now();
  let changed = false;
  for (const item of outbox) {
    if (item.status === "pending" && item.sendAt <= now) {
      item.status = "sending";
      emit("mail://outbox", { ...item });
      changed = true;
      // 模拟 SMTP 发送
      const it = item;
      setTimeout(() => finishSend(it), 400);
    }
  }
  if (changed) outbox = outbox.filter((x) => x.status !== "sent");
}

function finishSend(item: OutboxItem) {
  const acc = accounts.find((a) => a.id === item.draft.accountId);
  if (!acc) return;
  // 模拟一个必定成功的发送；若收件人为 fail@ 则失败，便于测试重试
  const failing = item.draft.to.some((t) => t.email.startsWith("fail@"));
  if (failing) {
    item.status = "failed";
    item.error = "535 Authentication credentials invalid（模拟）";
    emit("mail://outbox", { ...item });
    return;
  }
  const sentFolder = roleFolder(acc.id, "sent");
  if (!sentFolder) return;
  const msg = draftToMessage(item.draft, sentFolder.id, newId("sent"), true);
  messages.unshift(msg);
  if (item.draft.id) {
    messages = messages.filter((m) => m.id !== item.draft!.id);
  }
  if (item.draft.replyToMessageId) {
    const orig = messages.find((x) => x.id === item.draft.replyToMessageId);
    if (orig) orig.answered = true;
  }
  item.status = "sent";
  emit("mail://outbox", { ...item });
  notifyChanged([msg.id], item.draft.id ? [] : []);
  refreshCounts();
  emit("mail://changed", { accountId: acc.id, folderIds: [sentFolder.id] });
}

// 定时器：发件箱、稍后提醒到期
setInterval(() => {
  processOutbox();
  const now = Date.now();
  const due = messages.filter((m) => m.snoozeUntil && m.snoozeUntil <= now);
  if (due.length) {
    for (const m of due) {
      m.snoozeUntil = undefined;
      m.seen = false;
    }
    notifyChanged(due.map((m) => m.id));
  }
}, 300);

// ---------------------------------------------------------------------------
// 黑名单（第二轮）：规则归一化、匹配、拦截、日志
// ---------------------------------------------------------------------------
let blockRules: BlockRule[] = [{ id: "rule-seed-1", pattern: "@xyz-deal.biz", createdAt: Date.now() - 3 * DAY, hits: 0 }];
let blockLog: BlockLogEntry[] = [];
const RE_ADDR = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const RE_DOMAIN = /^@[^\s@]+\.[^\s@]+$/;

/** 地址小写、去掉 +tag；域名规则保留 @ 前缀 */
function normalizeAddress(email: string): string {
  const v = email.trim().toLowerCase();
  const at = v.lastIndexOf("@");
  if (at <= 0) return v;
  return `${v.slice(0, at).split("+")[0]}${v.slice(at)}`;
}

function normalizePattern(raw: string): string | null {
  const v = raw.trim().toLowerCase();
  if (RE_DOMAIN.test(v)) return v;
  if (RE_ADDR.test(v)) return normalizeAddress(v);
  return null;
}

function ruleMatches(rule: BlockRule, addrs: string[], accountId: Id): boolean {
  if (rule.accountId && rule.accountId !== accountId) return false;
  return addrs.some((a) => {
    if (rule.pattern.startsWith("@")) {
      const d = rule.pattern.slice(1);
      const dom = a.split("@")[1] ?? "";
      return dom === d || dom.endsWith("." + d);
    }
    return a === rule.pattern;
  });
}

function senderAddrs(m: Msg): string[] {
  return [m.from.email, ...m.replyTo.map((r) => r.email)].filter(Boolean).map(normalizeAddress);
}

function findBlockingRule(m: Msg): BlockRule | undefined {
  return blockRules.find((r) => ruleMatches(r, senderAddrs(m), m.accountId));
}

const LEGIT_ROLES: FolderRole[] = ["sent", "drafts", "trash", "junk"];

/** 拉黑已有邮件的候选：规则范围内、文件夹角色不是 sent/drafts/trash/junk */
function existingCandidates(rule: BlockRule): Msg[] {
  return messages.filter((m) => {
    const f = folders.find((x) => x.id === m.folderId);
    if (!f || LEGIT_ROLES.includes(f.role)) return false;
    return ruleMatches(rule, senderAddrs(m), m.accountId);
  });
}

function applyBlockTo(m: Msg, rule: BlockRule, action: BlockAction): Id | undefined {
  let dest: Id | undefined;
  if (action === "delete") {
    messages = messages.filter((x) => x.id !== m.id);
  } else {
    const f = roleFolder(m.accountId, action === "junk" ? "junk" : "trash");
    dest = f?.id;
    if (dest) m.folderId = dest;
  }
  if (action !== "delete" && !messages.includes(m)) messages.unshift(m);
  rule.hits += 1;
  rule.lastHitAt = Date.now();
  blockLog.push({
    id: newId("blog"),
    ruleId: rule.id,
    accountId: m.accountId,
    from: m.from.email,
    subject: m.subject,
    date: m.date,
    action,
    restored: false,
    messageIdHeader: m.messageIdHeader,
    destFolderId: dest,
  });
  if (blockLog.length > 1000) blockLog = blockLog.slice(-1000);
  return dest;
}

function deliverIncoming(acc: Account, from: [string, string], subject: string, text: string): boolean {
  const inbox = roleFolder(acc.id, "inbox");
  if (!inbox) return false;
  const id = newId("in");
  const msg: Msg = {
    id,
    accountId: acc.id,
    folderId: inbox.id,
    threadId: id,
    subject,
    from: { name: from[0], email: from[1] },
    to: [{ name: acc.displayName, email: acc.email }],
    cc: [],
    date: Date.now(),
    snippet: snippetOf(text),
    seen: false,
    flagged: false,
    pinned: false,
    answered: false,
    hasAttachments: false,
    threadCount: 1,
    replyTo: [],
    bcc: [],
    references: [],
    messageIdHeader: `<${id}@mock.100mail.local>`,
    html: wrapHtml([esc(text)]),
    text,
    hasRemoteImages: false,
    attachments: [],
  };
  const rule = findBlockingRule(msg);
  if (rule) {
    // 拦截：不入收件箱、不计未读、不发通知
    applyBlockTo(msg, rule, settings.blockAction);
    refreshCounts();
    emit("mail://changed", { accountId: acc.id, folderIds: [inbox.id] });
    emit("mail://blocked", { count: 1 });
    return false;
  }
  messages.unshift(msg);
  refreshCounts();
  emit("mail://changed", { accountId: acc.id, folderIds: [inbox.id] });
  emit("mail://new-mail", { accountId: acc.id, count: 1, latest: summaryOf(msg), items: [summaryOf(msg)] } satisfies NewMailPayload);
  return true;
}

// 模拟一封新邮件到达（每 150 秒一次）
let incomingCounter = 0;
setInterval(() => {
  incomingCounter++;
  const acc = incomingCounter % 2 ? accounts[0] : accounts[1];
  if (!acc) return;
  const senders: [string, string][] = [
    ["Ada Park", "ada@northwind.io"],
    ["张磊", "zhanglei@bytecraft.cn"],
    ["Figma", "no-reply@figma.com"],
  ];
  deliverIncoming(
    acc,
    senders[incomingCounter % senders.length],
    incomingCounter % 2 ? "新消息：周报模板已更新" : "Quick check: Dec release timing",
    "这是一封模拟的新邮件，用于测试通知与列表刷新。",
  );
}, 150_000);

// 测试/调试钩子（仅浏览器 mock）：投递一封邮件、设置模拟剪贴板
let mockClipboard: string | null = null;

// ---------------------------------------------------------------------------
// 一键授权（mock 下模拟成功）
// ---------------------------------------------------------------------------
let oauthAbort = false;
const sleepMs = (ms: number) => new Promise((r) => setTimeout(r, ms));

// ---------------------------------------------------------------------------
// 命令实现
// ---------------------------------------------------------------------------
type Args = Record<string, unknown>;

const delay = (ms = 60) => new Promise((r) => setTimeout(r, ms));

function assertMailError(password: string) {
  if (password.trim().length < 6) {
    throw new Error("登录失败：请确认使用的是授权码而不是登录密码");
  }
}

function resolveProvider(email: string): ProviderPreset | null {
  const domain = email.split("@")[1]?.toLowerCase().trim();
  if (!domain) return null;
  return PRESETS.find((p) => p.domains.includes(domain)) ?? null;
}

// 演示用：邮箱服务器上的通讯录（LHZP-3542）
const mockServerContacts: Address[] = [
  { email: "chenjing@studio-partner.cn", name: "陈静" },
  { email: "liuyang@example.org", name: "刘洋" },
  { email: "sunli@printshop.com", name: "孙莉（印刷厂）" },
  { email: "zhaomin@client-a.com", name: "赵敏" },
  { email: "hr@example.com", name: "人事部" },
  { email: "finance@example.com", name: "财务部" },
  { email: "anna@design.co", name: "Anna Lee" },
  { email: "noname@example.net" },
];
const deletedContacts = new Set<string>();
function contactsFor(prefix: string, limit = 8): Contact[] {
  const counts = new Map<string, { name?: string; email: string; n: number }>();
  for (const m of messages) {
    const all = [m.from, ...m.to, ...m.cc];
    for (const a of all) {
      if (!a.email) continue;
      if (accounts.some((acc) => acc.email === a.email)) continue;
      const cur = counts.get(a.email) ?? { name: a.name, email: a.email, n: 0 };
      cur.n++;
      if (!cur.name && a.name) cur.name = a.name;
      counts.set(a.email, cur);
    }
  }
  const p = prefix.trim().toLowerCase();
  return [...counts.values()]
    .filter((c) => !p || c.email.toLowerCase().includes(p) || (c.name ?? "").toLowerCase().includes(p))
    .sort((a, b) => b.n - a.n)
    .slice(0, limit)
    .map((c) => ({ name: c.name, email: c.email, count: c.n }));
}

function buildThreadDetails(threadId: Id): MessageDetail[] {
  return messages
    .filter((m) => m.threadId === threadId)
    .sort((a, b) => a.date - b.date)
    .map(detailOf);
}

/** 由第一封邮件的 From 计算规则 pattern；来自不同发件人或没有地址时报错 */
function blockPatternFor(ids: Id[], scope: BlockScope): string {
  const ms = ids.map((id) => messages.find((x) => x.id === id));
  if (ms.some((m) => !m)) throw new Error("邮件不存在，可能已被删除");
  const addrs = ms.map((m) => normalizeAddress(m!.from.email ?? ""));
  if (!addrs[0] || !addrs[0].includes("@")) throw new Error("这封邮件没有可用的发件人地址");
  if (new Set(addrs).size > 1) throw new Error("选中的邮件来自不同发件人，请分开拉黑");
  return scope === "domain" ? `@${addrs[0].split("@")[1]}` : addrs[0];
}

export async function mockInvoke(cmd: string, args: Args = {}): Promise<unknown> {
  await delay();
  switch (cmd) {
    case "list_providers":
      return PRESETS;
    case "detect_provider":
      return resolveProvider(String(args.email ?? ""));
    case "test_account":
      assertMailError(String(args.password ?? ""));
      return undefined;
    case "add_account": {
      const input = args as unknown as AddAccountInput;
      assertMailError(input.password);
      const id = newId("acc");
      const acc: Account = {
        id,
        email: input.email,
        displayName: input.displayName || input.email.split("@")[0],
        color: ["#F59E0B", "#EF4444", "#22C55E", "#3B82F6"][accounts.length % 4],
        imap: input.imap,
        smtp: input.smtp,
        username: input.email,
        signature: "",
        authType: "password",
        status: "syncing",
        enabled: true,
      };
      accounts = [...accounts, acc];
      buildFolders(id);
      emit("mail://accounts", accounts);
      setTimeout(() => {
        acc.status = "ok";
        acc.lastSyncAt = Date.now();
        emit("mail://accounts", accounts);
        emit("mail://changed", { accountId: id, folderIds: folders.filter((f) => f.accountId === id).map((f) => f.id) });
      }, 1500);
      return { ...acc };
    }
    case "update_account": {
      const acc = args.account as Account;
      accounts = accounts.map((a) => (a.id === acc.id ? { ...a, ...acc } : a));
      emit("mail://accounts", accounts);
      return accounts.find((a) => a.id === acc.id);
    }
    case "remove_account": {
      const id = String(args.accountId);
      accounts = accounts.filter((a) => a.id !== id);
      folders = folders.filter((f) => f.accountId !== id);
      messages = messages.filter((m) => m.accountId !== id);
      emit("mail://accounts", accounts);
      emit("mail://changed", { accountId: id, folderIds: [] });
      refreshCounts();
      return undefined;
    }
    case "list_accounts":
      return accounts.map((a) => ({ ...a }));
    case "list_folders": {
      refreshCounts();
      const accId = args.accountId as string | undefined;
      return folders.filter((f) => !accId || f.accountId === accId).map((f) => ({ ...f }));
    }
    case "create_folder": {
      const accId = args.accountId as string;
      const name = String(args.name ?? "").trim();
      if (!name) throw new Error("请输入文件夹名称");
      if (folders.some((f) => f.accountId === accId && f.name === name)) throw new Error(`已经有叫「${name}」的文件夹了`);
      const f: Folder = { id: `${accId}:${name}`, accountId: accId, name, path: name, role: "other", unread: 0, total: 0 };
      folders.push(f);
      emit("mail://changed", { accountId: accId, folderIds: [f.id] });
      return { ...f };
    }
    case "sync_now": {
      const accId = args.accountId as string | undefined;
      const targets = accounts.filter((a) => !accId || a.id === accId);
      for (const a of targets) {
        a.status = "syncing";
      }
      emit("mail://accounts", accounts);
      setTimeout(() => {
        for (const a of targets) {
          a.status = "ok";
          a.lastSyncAt = Date.now();
        }
        emit("mail://accounts", accounts);
        for (const a of targets) emit("mail://changed", { accountId: a.id, folderIds: [] });
      }, 900);
      return undefined;
    }
    case "list_messages":
      return listMessages(args.query as ListQuery);
    case "get_thread":
      return buildThreadDetails(String(args.threadId));
    case "get_message":
      return detailOf(findMsg(String(args.messageId)));
    case "load_remote_images": {
      const m = findMsg(String(args.messageId));
      return fullHtmlCache.get(m.id) ?? m.html ?? "";
    }
    case "set_seen": {
      const ids = args.messageIds as Id[];
      const seen = Boolean(args.seen);
      for (const id of ids) {
        const m = messages.find((x) => x.id === id);
        if (m) {
          m.seen = seen;
        }
      }
      notifyChanged(ids);
      return undefined;
    }
    case "mark_all_read": {
      const mailbox = args.mailbox as MailboxRef;
      const search = (args.search as string | undefined)?.trim();
      let pool = messages.filter((m) => inMailbox(m, mailbox) && !m.seen);
      if (search) pool = pool.filter((m) => matchSearch(m, search));
      for (const m of pool) m.seen = true;
      notifyChanged(pool.map((m) => m.id));
      return pool.length;
    }
    case "set_flagged": {
      const ids = args.messageIds as Id[];
      for (const id of ids) {
        const m = messages.find((x) => x.id === id);
        if (m) m.flagged = Boolean(args.flagged);
      }
      notifyChanged(ids);
      return undefined;
    }
    case "set_pinned": {
      const ids = args.messageIds as Id[];
      for (const id of ids) {
        const m = messages.find((x) => x.id === id);
        if (m) m.pinned = Boolean(args.pinned);
      }
      notifyChanged(ids);
      return undefined;
    }
    case "archive": {
      const ids = args.messageIds as Id[];
      const before = touched(ids);
      const rec: { id: Id; from: Id }[] = [];
      for (const m of messages) {
        if (!ids.includes(m.id)) continue;
        const target = ensureArchive(m.accountId);
        if (m.folderId === target.id) continue;
        rec.push({ id: m.id, from: m.folderId });
        m.folderId = target.id;
      }
      refreshCounts();
      for (const p of [...before, ...touched(ids)]) emit("mail://changed", p);
      const token = rec.length ? newId("undo") : null;
      if (token) undoStore.set(token, { at: Date.now(), items: rec });
      return { undoToken: token, moved: rec.length } satisfies MoveResult;
    }
    case "undo_move": {
      const token = String(args.undoToken);
      const rec = undoStore.get(token);
      if (!rec || Date.now() - rec.at > 60_000) {
        undoStore.delete(token);
        throw new Error("撤销时间已过，请到「归档」里手动移回");
      }
      const live = rec.items.filter((it) => {
        const m = messages.find((x) => x.id === it.id);
        return !!m && isArchiveFolder(m.folderId);
      });
      if (!live.length) throw new Error("这些邮件已不在归档中，无法撤销");
      const before = touched(live.map((x) => x.id));
      for (const it of live) {
        const m = messages.find((x) => x.id === it.id);
        if (m) m.folderId = it.from;
      }
      undoStore.delete(token);
      refreshCounts();
      for (const p of [...before, ...touched(live.map((x) => x.id))]) emit("mail://changed", p);
      return undefined;
    }
    case "count_by_date": {
      const cands = dateCandidates(args.mailbox as MailboxRef, rangeArgs(args));
      const skipPinned = Boolean(args.skipPinned);
      const pinned = cands.filter((m) => m.pinned).length;
      return { count: skipPinned ? cands.length - pinned : cands.length, skippedPinned: skipPinned ? pinned : 0 } satisfies DateCount;
    }
    case "archive_by_date": {
      const skipPinned = Boolean(args.skipPinned);
      const cands = dateCandidates(args.mailbox as MailboxRef, rangeArgs(args)).filter((m) => !(skipPinned && m.pinned));
      if (!cands.length) return { undoToken: null, moved: 0 } satisfies MoveResult;
      const ids = cands.map((m) => m.id);
      const before = touched(ids);
      const rec: { id: Id; from: Id }[] = [];
      for (const m of cands) {
        const target = ensureArchive(m.accountId);
        rec.push({ id: m.id, from: m.folderId });
        m.folderId = target.id;
      }
      refreshCounts();
      for (const p of [...before, ...touched(ids)]) emit("mail://changed", p);
      const token = newId("undo");
      undoStore.set(token, { at: Date.now(), items: rec });
      return { undoToken: token, moved: rec.length } satisfies MoveResult;
    }
    case "trash": {
      const ids = args.messageIds as Id[];
      const toDelete = ids.filter((id) => isTrash(findMsg(id)));
      const rest = ids.filter((id) => !toDelete.includes(id));
      const before = touched(ids);
      messages = messages.filter((m) => !toDelete.includes(m.id));
      moveTo(rest, (m) => roleFolder(m.accountId, "trash")?.id ?? m.folderId);
      refreshCounts();
      for (const p of before) emit("mail://changed", p);
      return undefined;
    }
    case "move_messages": {
      const ids = args.messageIds as Id[];
      const folderId = String(args.folderId);
      moveTo(ids, (m) => (folders.find((f) => f.id === folderId)?.accountId === m.accountId ? folderId : undefined));
      return undefined;
    }
    case "mark_spam": {
      const ids = args.messageIds as Id[];
      moveTo(ids, (m) => roleFolder(m.accountId, "junk")?.id ?? m.folderId);
      return undefined;
    }
    case "snooze": {
      const ids = args.messageIds as Id[];
      const until = Number(args.until);
      for (const id of ids) {
        const m = messages.find((x) => x.id === id);
        if (m) m.snoozeUntil = until;
      }
      notifyChanged(ids);
      return undefined;
    }
    case "unsnooze": {
      const ids = args.messageIds as Id[];
      for (const id of ids) {
        const m = messages.find((x) => x.id === id);
        if (m) m.snoozeUntil = undefined;
      }
      notifyChanged(ids);
      return undefined;
    }
    case "save_attachment":
    case "open_attachment":
      findMsg(String(args.messageId));
      return undefined;
    case "save_draft": {
      const d = args.draft as Draft;
      const folder = roleFolder(d.accountId, "drafts");
      if (!folder) throw new Error("找不到草稿箱");
      const existing = d.id ? messages.find((m) => m.id === d.id) : undefined;
      const id = existing?.id ?? newId("draft");
      const next = draftToMessage(d, folder.id, id, true);
      if (existing) Object.assign(existing, next);
      else messages.unshift(next);
      notifyChanged([id]);
      return id;
    }
    case "delete_draft": {
      const id = String(args.draftId);
      messages = messages.filter((m) => m.id !== id);
      refreshCounts();
      emit("mail://changed", { accountId: ACC_QQ, folderIds: [] });
      return undefined;
    }
    case "send": {
      const draft = args.draft as Draft;
      if (!accounts.some((a) => a.id === draft.accountId)) throw new Error("发件账号不存在");
      const sendAt = typeof args.sendAt === "number" ? args.sendAt : Date.now() + settings.undoSendSeconds * 1000;
      const item: OutboxItem = { id: newId("ob"), draft, sendAt, status: "pending" };
      outbox.push(item);
      if (sendAt <= Date.now()) processOutbox();
      emit("mail://outbox", { ...item });
      return { ...item };
    }
    case "cancel_send": {
      const id = String(args.outboxId);
      const item = outbox.find((x) => x.id === id);
      if (!item || item.status !== "pending") throw new Error("邮件已经发出，无法撤回");
      outbox = outbox.filter((x) => x.id !== id);
      return { ...item.draft };
    }
    case "list_outbox":
      return outbox.filter((x) => x.status !== "sent").map((x) => ({ ...x }));
    case "retry_send": {
      const id = String(args.outboxId);
      const item = outbox.find((x) => x.id === id);
      if (!item) throw new Error("找不到这封邮件");
      item.status = "pending";
      item.error = undefined;
      item.sendAt = Date.now();
      processOutbox();
      return undefined;
    }
    case "check_update":
      // 演示数据：假装有新版本，方便看侧栏的更新提示
      return {
        current: "0.1.16",
        latest: "0.1.17",
        newer: true,
        notes: ["所有文件夹的正文都能搜到：后台补下正文，断网也能搜", "搜索也匹配发件人和收件人", "修复若干问题"],
        publishedAt: "2026-12-09T10:00:00+08:00",
        downloadUrl: "https://prompt2app.dev/apps/100mail/",
        pageUrl: "https://prompt2app.dev/apps/100mail/",
      };
    case "list_contacts":
      return contactsFor(String(args.query ?? ""), 2000).filter((c) => !deletedContacts.has(c.email));
    case "delete_contact":
      deletedContacts.add(String(args.email).toLowerCase());
      return null;
    case "search_contacts":
      return contactsFor(String(args.prefix ?? ""));
    case "address_book":
      return {
        recent: contactsFor("", 2000).filter((c) => !deletedContacts.has(c.email)),
        sources: [
          {
            accountId: accounts[0]?.id ?? "acc-1",
            accountEmail: accounts[0]?.email ?? "linwei@example.com",
            contacts: mockServerContacts,
            syncedAt: Date.now() - 3600_000,
            error: null,
          },
        ],
      };
    case "sync_address_books":
      return 1;

    // ---- 黑名单（第二轮）----
    case "set_account_enabled": {
      const id = String(args.accountId);
      const acc = accounts.find((a) => a.id === id);
      if (!acc) throw new Error("账号不存在");
      acc.enabled = Boolean(args.enabled);
      emit("mail://accounts", accounts);
      return { ...acc };
    }
    case "list_rules":
      // 数组顺序就是执行顺序：新规则追加在最后
      return mailRules.map((r) => ({ ...r }));
    case "reorder_rules": {
      const ids = (args.ruleIds as Id[]) ?? [];
      const picked = ids.map((id) => mailRules.find((r) => r.id === id)).filter((r): r is MailRule => !!r);
      mailRules = [...new Set([...picked, ...mailRules])];
      return undefined;
    }
    case "add_rule": {
      const conditions = normalizeMockConditions(args.conditions as RuleConditions);
      const accountId = args.accountId ? String(args.accountId) : undefined;
      if (accountId && !accounts.some((a) => a.id === accountId)) throw new Error("找不到这个账号，可能已被删除");
      const rule: MailRule = {
        id: newId("rule"),
        conditions,
        action: resolveMockAction(args.action as RuleAction, accountId),
        accountId,
        enabled: true,
        createdAt: Date.now(),
        hits: 0,
      };
      mailRules.push(rule);
      const affected = args.applyExisting ? applyRuleToExisting(rule) : 0;
      return { rule: { ...rule }, affected } satisfies RuleSaveResult;
    }
    case "update_rule": {
      const input = args.rule as MailRule;
      const rule = mailRules.find((r) => r.id === input.id);
      if (!rule) throw new Error("找不到这条收件规则，可能已被删除");
      const accountId = input.accountId || undefined;
      if (accountId && !accounts.some((a) => a.id === accountId)) throw new Error("找不到这个账号，可能已被删除");
      rule.conditions = normalizeMockConditions(input.conditions);
      rule.action = resolveMockAction(input.action, accountId);
      rule.accountId = accountId;
      rule.enabled = input.enabled;
      const affected = args.applyExisting ? applyRuleToExisting(rule) : 0;
      return { rule: { ...rule }, affected } satisfies RuleSaveResult;
    }
    case "remove_rule": {
      const id = String(args.ruleId);
      if (!mailRules.some((r) => r.id === id)) throw new Error("找不到这条收件规则，可能已被删除");
      mailRules = mailRules.filter((r) => r.id !== id);
      return undefined;
    }
    case "preview_rule": {
      const c = normalizeMockConditions(args.conditions as RuleConditions);
      const accountId = args.accountId ? String(args.accountId) : undefined;
      return messages.filter(
        (m) =>
          accountEnabled(m.accountId) &&
          folders.find((f) => f.id === m.folderId)?.role === "inbox" &&
          (!accountId || m.accountId === accountId) &&
          mailRuleMatches(c, m),
      ).length;
    }
    case "list_blocklist":
      return blockRules.slice().sort((a, b) => b.createdAt - a.createdAt).map((r) => ({ ...r }));
    case "add_block_rule": {
      const raw = String(args.pattern ?? "");
      if (!raw.trim()) throw new Error("请输入要拉黑的邮箱地址或域名");
      const pattern = normalizePattern(raw);
      if (!pattern) throw new Error("格式不对：邮箱写作 spam@xx.com，域名写作 @xx.com");
      const accountId = args.accountId ? String(args.accountId) : undefined;
      if (accountId && !accounts.some((a) => a.id === accountId)) throw new Error("找不到这个账号，可能已被删除");
      const existing = blockRules.find((r) => r.pattern === pattern && r.accountId === accountId);
      if (existing) return { ...existing };
      const rule: BlockRule = { id: newId("rule"), pattern, accountId, createdAt: Date.now(), hits: 0 };
      blockRules.push(rule);
      return { ...rule };
    }
    case "import_block_rules": {
      const lines = (args.lines as string[]) ?? [];
      const accountId = args.accountId ? String(args.accountId) : undefined;
      const res: BlockImportResult = { added: 0, existing: 0, invalid: [] };
      for (const line of lines) {
        const raw = line.trim();
        if (!raw) continue;
        const pattern = normalizePattern(raw);
        if (!pattern) {
          res.invalid.push(raw);
          continue;
        }
        if (blockRules.some((r) => r.pattern === pattern && r.accountId === accountId)) {
          res.existing += 1;
        } else {
          blockRules.push({ id: newId("rule"), pattern, accountId, createdAt: Date.now(), hits: 0 });
          res.added += 1;
        }
      }
      return res;
    }
    case "remove_block_rule": {
      const id = String(args.ruleId);
      if (!blockRules.some((r) => r.id === id)) throw new Error("找不到这条屏蔽规则");
      blockRules = blockRules.filter((r) => r.id !== id);
      return undefined;
    }
    case "preview_block": {
      const ids = (args.messageIds as Id[]) ?? [];
      if (!ids.length) throw new Error("请先选择要拉黑的邮件");
      const scope = args.scope as BlockScope;
      const pattern = blockPatternFor(ids, scope);
      const rule: BlockRule = { id: "preview", pattern, createdAt: 0, hits: 0 };
      return { pattern, scope, existingCount: existingCandidates(rule).length } satisfies BlockPreview;
    }
    case "block_senders": {
      const ids = (args.messageIds as Id[]) ?? [];
      if (!ids.length) throw new Error("请先选择要拉黑的邮件");
      const scope = args.scope as BlockScope;
      const pattern = blockPatternFor(ids, scope);
      const accountId = args.accountId ? String(args.accountId) : undefined;
      let rule = blockRules.find((r) => r.pattern === pattern && r.accountId === accountId);
      if (!rule) {
        rule = { id: newId("rule"), pattern, accountId, createdAt: Date.now(), hits: 0 };
        blockRules.push(rule);
      }
      let affected = 0;
      if (args.applyExisting) {
        const action = settings.blockAction;
        const targets = existingCandidates(rule).filter((m) => !accountId || m.accountId === accountId);
        for (const m of targets) {
          applyBlockTo(m, rule, action);
          affected++;
        }
        refreshCounts();
        for (const p of touched(targets.map((m) => m.id))) emit("mail://changed", p);
      }
      return { rule: { ...rule }, affected };
    }
    case "list_block_log": {
      const limit = Math.min(100, Math.max(1, Number(args.limit) || 100));
      return blockLog.slice().sort((a, b) => b.date - a.date).slice(0, limit).map((e) => ({ ...e }));
    }
    case "restore_blocked": {
      const logId = String(args.logId);
      const entry = blockLog.find((e) => e.id === logId);
      if (!entry) throw new Error("找不到这条拦截记录");
      if (entry.action === "delete") throw new Error("这封邮件已被彻底删除，无法恢复");
      const m = messages.find((x) => x.messageIdHeader === entry.messageIdHeader && x.folderId === entry.destFolderId);
      if (!m) throw new Error("服务器上找不到这封邮件，可能已被清空");
      const inbox = roleFolder(m.accountId, "inbox");
      if (!inbox) throw new Error("找不到收件箱");
      const before = touched([m.id]);
      m.folderId = inbox.id;
      entry.restored = true;
      if (args.removeRule !== false) blockRules = blockRules.filter((r) => r.id !== entry.ruleId);
      refreshCounts();
      for (const p of [...before, ...touched([m.id])]) emit("mail://changed", p);
      return undefined;
    }

    // ---- 发件人图标（第三轮 §15）：浏览器里不请求外网。品牌域名返回内联 SVG 品牌标（演示用简化图形），其余返回 null → 首字母头像 ----
    case "get_sender_icon":
      return senderIconFor(String(args.domain ?? ""));

    // ---- 一键授权（第二轮）----
    case "oauth_configured":
      return true;
    case "oauth_start": {
      oauthAbort = false;
      const oemit = (stage: OAuthPayload["stage"], message?: string) =>
        emit("mail://oauth", { provider: "gmail", stage, message } satisfies OAuthPayload);
      oemit("waiting");
      await sleepMs(1200);
      if (oauthAbort) {
        oemit("failed", "已取消 Google 授权");
        throw new Error("已取消 Google 授权");
      }
      oemit("exchanging");
      await sleepMs(600);
      const email = "new.gmail.user@gmail.com";
      if (accounts.some((a) => a.email === email)) {
        oemit("failed", "这个邮箱已经添加过了");
        throw new Error("这个邮箱已经添加过了");
      }
      const id = newId("acc");
      const acc: Account = {
        id,
        email,
        displayName: "New Gmail",
        color: "#0EA5E9",
        imap: { host: "imap.gmail.com", port: 993, security: "tls" },
        smtp: { host: "smtp.gmail.com", port: 465, security: "tls" },
        username: email,
        signature: "",
        authType: "oauth2",
        status: "ok",
        enabled: true,
        lastSyncAt: Date.now(),
      };
      accounts = [...accounts, acc];
      buildFolders(id);
      emit("mail://accounts", accounts);
      emit("mail://changed", { accountId: id, folderIds: folders.filter((f) => f.accountId === id).map((f) => f.id) });
      oemit("done");
      return { ...acc };
    }
    case "oauth_cancel":
      oauthAbort = true;
      return undefined;
    case "read_clipboard_auth_code": {
      let txt: string | null = mockClipboard;
      if (txt === null) {
        try {
          txt = await navigator.clipboard.readText();
        } catch {
          txt = null;
        }
      }
      const v = (txt ?? "").trim();
      return /^(?=.*[A-Za-z])[A-Za-z0-9]{16}$/.test(v) ? v : null;
    }
    // ---- 授权码向导（第二轮 §13）：浏览器里由 AuthCodeWizard 的模拟面板代替内嵌窗口 ----
    case "open_auth_window":
    case "close_auth_window":
      return undefined;
    case "test_account_steps": {
      // 演示用的失败码（浏览器里走得到）：aaaa… = 授权码错误（IMAP 行红叉）；bbbb… = 未开启 IMAP 服务（IMAP 行红叉，提示「去设置里开启」）。其余码全部通过。
      const input = args as unknown as AddAccountInput;
      const sstep = (step: "imap" | "smtp" | "folders", status: "running" | "ok" | "failed", hint?: string, message?: string) =>
        emit("mail://account-step", { step, status, hint, message });
      sstep("imap", "running");
      await sleepMs(500);
      if (input.password === "aaaaaaaaaaaaaaaa") {
        const msg = "AUTHENTICATIONFAILED Invalid credentials";
        sstep("imap", "failed", "auth", msg);
        throw new Error(msg);
      }
      // 未开启 IMAP/SMTP 服务：QQ 关闭服务时收信（IMAP）这一步就会失败，红叉必须落在 IMAP 行上
      if (input.password === "bbbbbbbbbbbbbbbb") {
        const msg = "IMAP service is disabled for this account";
        sstep("imap", "failed", "imapOff", msg);
        throw new Error(msg);
      }
      sstep("imap", "ok");
      sstep("smtp", "running");
      await sleepMs(400);
      sstep("smtp", "ok");
      sstep("folders", "running");
      await sleepMs(350);
      sstep("folders", "ok");
      return mockInvoke("add_account", args);
    }
    // 第 15 节：演示模式不写文件、返回假原文
    case "get_raw_message":
      return btoa(`From: demo@example.com\r\nSubject: demo\r\n\r\n(demo raw message)\r\n`);
    case "export_message":
      return undefined;
    case "get_autostart":
      return localStorage.getItem("mock-autostart") === "1";
    case "set_autostart":
      localStorage.setItem("mock-autostart", args.enabled ? "1" : "0");
      return !!args.enabled;
    case "get_cli_access":
      return { ...cliAccess, accounts: [...cliAccess.accounts] };
    case "set_cli_access": {
      const a = args.access as CliAccess;
      cliAccess = {
        enabled: !!a.enabled,
        accounts: (a.accounts ?? []).filter((id) => accounts.some((x) => x.id === id)),
        level: a.level,
      };
      try {
        localStorage.setItem(CLI_KEY, JSON.stringify(cliAccess));
      } catch {
        /* 忽略 */
      }
      return { ...cliAccess, accounts: [...cliAccess.accounts] };
    }
    case "get_cli_status":
      return mockCliStatus();
    case "install_cli":
      mockCliInstalled = true;
      return mockCliStatus();
    case "get_settings":
      return { ...settings };
    case "set_settings":
      settings = { ...(args.settings as Settings) };
      try {
        localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
      } catch {
        /* ignore */
      }
      return { ...settings };
    default:
      throw new Error(`未知命令：${cmd}`);
  }
}

// 供测试/调试：模拟一次后端错误事件
export function mockEmitOpFailed(message: string) {
  emit("mail://op-failed", { message } satisfies OpFailedPayload);
}

// 浏览器调试钩子：自动化测试用来投递邮件、设置模拟剪贴板（不影响 Tauri）
if (typeof window !== "undefined") {
  (window as unknown as { __100mailMock?: unknown }).__100mailMock = {
    setClipboard: (v: string | null) => {
      mockClipboard = v;
    },
    deliver: (fromName: string, fromEmail: string, subject: string) => {
      const acc = accounts[0];
      return deliverIncoming(acc, [fromName, fromEmail], subject, "测试投递的邮件正文");
    },
    blockRules: () => blockRules.map((r) => ({ ...r })),
    sentCount: () => messages.filter((m) => folders.find((f) => f.id === m.folderId)?.role === "sent").length,
  };
}

export const mockFolders = () => folders;
export const mockAccounts = () => accounts;
export { DAY };
