// 签名排版：设置里存的是逐行的纯文本签名（<p>一行</p>…），插进邮件时排成名片样式：
// 上方一条细分隔线；第一行（公司 / 姓名）加粗；其余行紧凑、小一号、灰色；邮箱和网址变成链接。
// 样式全部写成行内 style：收件方的邮箱客户端读不到我们的 CSS。

/** 已排过版的签名带这个标记，避免重复处理 */
const MARK = "data-p2a-sig";

/** 存储的签名 HTML → 逐行纯文本（设置页编辑框也用它） */
export function signatureToPlain(html: string): string {
  return html
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(/<\/(p|div)>/gi, "\n")
    .replace(/<[^>]+>/g, "")
    .replace(/&nbsp;/g, " ")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** 设置页保存：逐行纯文本 → 存储用的简单 HTML */
export function plainToSignature(text: string): string {
  return text
    .split(/\n/)
    .map((l) => `<p>${escapeHtml(l)}</p>`)
    .join("");
}

function escapeHtml(s: string) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

const LINK_STYLE = "color:#1a66d2;text-decoration:none";

/** 一行文字里的邮箱、网址变成链接（输入已转义） */
function linkify(escaped: string): string {
  return escaped.replace(
    /([\w.+-]+@[\w-]+(?:\.[\w-]+)+)|((?:https?:\/\/|www\.)[^\s<]+[^\s<.,;:!?，。；：）)])/g,
    (m, email: string | undefined, url: string | undefined) => {
      if (email) return `<a href="mailto:${email}" style="${LINK_STYLE}">${email}</a>`;
      const href = url!.startsWith("www.") ? `http://${url}` : url!;
      return `<a href="${href}" style="${LINK_STYLE}">${m}</a>`;
    },
  );
}

/** 存储的签名 → 插进邮件的排版后 HTML；空签名返回空串 */
export function signatureHtml(stored: string): string {
  if (!stored) return "";
  if (stored.includes(MARK)) return stored;
  const lines = signatureToPlain(stored).split("\n");
  // 开头单独一行的「—」「--」分隔符：已经有分隔线了，去掉
  while (lines.length && /^\s*[-—–_]{1,3}\s*$/.test(lines[0])) lines.shift();
  if (!lines.some((l) => l.trim())) return "";
  // 第一行是公司 / 姓名：三行及以上的签名才加粗当标题（「Best, / Wei」这种短签名保持普通）
  const titled = lines.filter((l) => l.trim()).length >= 3;
  // 标题下面自带间距，紧跟的空行去掉，免得空得太开
  if (titled) while (lines.length > 1 && !lines[1].trim()) lines.splice(1, 1);
  const rows = lines.map((l, i) => {
    if (!l.trim()) return "<div><br></div>";
    const text = linkify(escapeHtml(l));
    if (i === 0 && titled) return `<div style="font-weight:600;color:#333333;margin-bottom:8px">${text}</div>`;
    return `<div>${text}</div>`;
  });
  return (
    `<div ${MARK}="1" style="margin-top:8px;padding-top:12px;border-top:1px solid #e3e5e8;` +
    `color:#555555;font-size:13px;line-height:1.75">${rows.join("")}</div>`
  );
}
