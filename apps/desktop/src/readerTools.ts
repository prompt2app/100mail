// 阅读区「⋯ 更多」与命令面板共用的工具：打印（隐藏 iframe）、复制为 Markdown / 纯文本 / 邮件链接、文件名。
// 只处理已经加载到前端的 MessageDetail；导出 .eml/.html 走后端（api.exportMessage）。
import type { MessageDetail } from "./types";
import type { Lang } from "./i18n";
import type { TFn } from "./context";
import { addressLabel, addressList, escapeHtml, formatFullDate } from "./utils";

/** 把 HTML 转成纯文本：块级元素换行，br 换行，去掉 style/script。 */
export function htmlToPlainText(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  const out: string[] = [];
  const BLOCK = new Set(["P", "DIV", "LI", "TR", "H1", "H2", "H3", "H4", "H5", "H6", "BLOCKQUOTE", "PRE", "TABLE", "UL", "OL", "HR"]);
  const walk = (node: Node) => {
    if (node.nodeType === Node.TEXT_NODE) {
      out.push((node.textContent ?? "").replace(/\s+/g, " "));
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const el = node as Element;
    const tag = el.tagName;
    if (tag === "STYLE" || tag === "SCRIPT" || tag === "HEAD" || tag === "TITLE") return;
    if (tag === "BR") {
      out.push("\n");
      return;
    }
    const block = BLOCK.has(tag);
    if (block) out.push("\n");
    el.childNodes.forEach(walk);
    if (block) out.push("\n");
  };
  walk(doc.body);
  return out.join("").replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
}

/** 把 HTML 转成 Markdown（粗体、斜体、链接、标题、列表、引用、代码；其余结构降级为段落）。 */
export function htmlToMarkdown(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  const render = (node: Node, ctx: { quote: boolean }): string => {
    if (node.nodeType === Node.TEXT_NODE) return (node.textContent ?? "").replace(/\s+/g, " ");
    if (node.nodeType !== Node.ELEMENT_NODE) return "";
    const el = node as Element;
    const tag = el.tagName;
    if (["STYLE", "SCRIPT", "HEAD", "TITLE", "META", "LINK"].includes(tag)) return "";
    const kids = () => Array.from(el.childNodes).map((c) => render(c, ctx)).join("");
    switch (tag) {
      case "BR":
        return "  \n";
      case "B":
      case "STRONG": {
        const s = kids().trim();
        return s ? `**${s}**` : "";
      }
      case "I":
      case "EM": {
        const s = kids().trim();
        return s ? `*${s}*` : "";
      }
      case "CODE":
        return `\`${kids()}\``;
      case "A": {
        const text = kids().trim();
        const href = el.getAttribute("href") ?? "";
        return href && /^(https?:|mailto:)/i.test(href) && text ? `[${text}](${href})` : text;
      }
      case "IMG": {
        const alt = el.getAttribute("alt") ?? "";
        return alt ? `[${alt}]` : "";
      }
      case "H1":
      case "H2":
      case "H3":
      case "H4":
      case "H5":
      case "H6": {
        const level = Number(tag.slice(1));
        return `\n\n${"#".repeat(level)} ${kids().trim()}\n\n`;
      }
      case "LI": {
        const parent = el.parentElement?.tagName === "OL" ? "1." : "-";
        return `\n${parent} ${kids().trim()}`;
      }
      case "UL":
      case "OL":
        return `\n${kids()}\n`;
      case "BLOCKQUOTE": {
        const inner = kids().trim();
        return `\n\n${inner
          .split("\n")
          .map((l) => `> ${l}`)
          .join("\n")}\n\n`;
      }
      case "PRE":
        return `\n\n\`\`\`\n${el.textContent ?? ""}\n\`\`\`\n\n`;
      case "HR":
        return "\n\n---\n\n";
      case "TR": {
        const cells = Array.from(el.children).map((c) => render(c, ctx).trim().replace(/\n+/g, " "));
        return `\n| ${cells.join(" | ")} |`;
      }
      case "P":
      case "DIV":
      case "TABLE":
        return `\n${kids()}\n`;
      default:
        return kids();
    }
  };
  const md = render(doc.body, { quote: false });
  return md.replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
}

/** 单封邮件的正文（纯文本优先；没有则从 HTML 转换）。 */
export function bodyPlain(m: MessageDetail): string {
  if (m.text && m.text.trim()) return m.text.trim();
  if (m.html) return htmlToPlainText(m.html);
  return "";
}

function headerLines(m: MessageDetail, t: TFn, lang: Lang): { label: string; value: string }[] {
  const rows = [
    { label: t("from"), value: addressLabel(m.from) + (m.from.name ? ` <${m.from.email}>` : "") },
    { label: t("to"), value: addressList(m.to) || "—" },
  ];
  if (m.cc.length) rows.push({ label: t("cc"), value: addressList(m.cc) });
  rows.push({ label: t("rmDate"), value: formatFullDate(m.date, lang) });
  return rows;
}

/** 复制为 Markdown：标题 + 头部列表 + 分隔线 + 正文。 */
export function messageToMarkdown(m: MessageDetail, t: TFn, lang: Lang): string {
  const subject = m.subject || t("noSubject");
  const head = headerLines(m, t, lang)
    .map((r) => `- **${r.label}**: ${r.value}`)
    .join("\n");
  const body = m.html ? htmlToMarkdown(m.html) : bodyPlain(m);
  return `# ${subject}\n\n${head}\n\n---\n\n${body}\n`;
}

/** 复制为纯文本。 */
export function messageToPlainText(m: MessageDetail, t: TFn, lang: Lang): string {
  const subject = m.subject || t("noSubject");
  const head = headerLines(m, t, lang)
    .map((r) => `${r.label}: ${r.value}`)
    .join("\n");
  return `${subject}\n${head}\n\n${bodyPlain(m)}\n`;
}

/** 邮件链接 message:<Message-ID>；没有 Message-ID 返回 null。 */
export function messageLink(m: MessageDetail): string | null {
  const id = m.messageIdHeader?.trim().replace(/^<|>$/g, "");
  return id ? `message:<${id}>` : null;
}

/** 复制到剪贴板：优先 Clipboard API，失败回退到 execCommand。 */
export async function copyToClipboard(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand("copy");
      ta.remove();
      return ok;
    } catch {
      return false;
    }
  }
}

/** 保存对话框的默认文件名：去掉路径与系统不允许的字符。 */
export function safeFileName(subject: string, fallback: string): string {
  const cleaned = subject.replace(/[\\/:*?"<>|\r\n\t]+/g, " ").replace(/\s+/g, " ").trim().slice(0, 80);
  return cleaned || fallback;
}

// ---------------------------------------------------------------------------
// 打印：隐藏 iframe 渲染干净的打印版（只含邮件本身，不含应用界面），再 print()。
// ---------------------------------------------------------------------------

function printDocument(list: MessageDetail[], t: TFn, lang: Lang): string {
  const title = list[list.length - 1]?.subject || t("noSubject");
  const sections = list
    .map((m) => {
      const head = headerLines(m, t, lang)
        .map((r) => `<tr><th>${escapeHtml(r.label)}</th><td>${escapeHtml(r.value)}</td></tr>`)
        .join("");
      const body = m.html
        ? m.html
        : `<pre>${escapeHtml(bodyPlain(m) || "")}</pre>`;
      return `<section class="msg"><table class="meta">${head}</table><div class="body">${body}</div></section>`;
    })
    .join("");
  return `<!DOCTYPE html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">
<title>${escapeHtml(title)}</title>
<style>
@page { margin: 18mm 16mm; }
html, body { background: #fff; color: #111; }
body { margin: 0; font: 13px/1.6 -apple-system, BlinkMacSystemFont, "PingFang SC", "Helvetica Neue", sans-serif; }
h1 { font-size: 20px; margin: 0 0 14px; font-weight: 600; }
section.msg { padding-bottom: 18px; margin-bottom: 18px; border-bottom: 1px solid #e3e5e8; break-inside: avoid-page; }
section.msg:last-child { border-bottom: 0; }
table.meta { border-collapse: collapse; margin-bottom: 14px; color: #555; font-size: 12px; }
table.meta th { text-align: left; font-weight: 500; padding: 1px 14px 1px 0; color: #888; vertical-align: top; }
table.meta td { padding: 1px 0; }
.body img { max-width: 100%; height: auto; }
.body pre { white-space: pre-wrap; font: inherit; margin: 0; }
</style></head><body><h1>${escapeHtml(title)}</h1>${sections}</body></html>`;
}

/** 打印指定邮件（列表按时间正序，会话里的每封都会打印）。 */
export function printMessages(list: MessageDetail[], t: TFn, lang: Lang): void {
  if (!list.length) return;
  const frame = document.createElement("iframe");
  frame.setAttribute("aria-hidden", "true");
  frame.style.cssText = "position:fixed;right:0;bottom:0;width:0;height:0;border:0;opacity:0;pointer-events:none;";
  frame.onload = () => {
    const w = frame.contentWindow;
    if (!w) {
      frame.remove();
      return;
    }
    w.focus();
    // 让渲染稳定后再弹打印框；打印框关闭后移除 iframe
    window.setTimeout(() => {
      try {
        w.print();
      } finally {
        window.setTimeout(() => frame.remove(), 1500);
      }
    }, 60);
  };
  frame.srcdoc = printDocument(list, t, lang);
  document.body.appendChild(frame);
}
