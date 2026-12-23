// 纯文本邮件里的 Markdown：检测 + 渲染成 HTML（交给 HtmlFrame 的 sandbox iframe 显示）。
// 安全：所有文字先转义，不放行任何原始 HTML；链接只认 http/https/mailto；
// 图片不直接加载（和远程图片拦截策略一致），显示成可点的链接。
// 换行按邮件习惯保留（单个换行 = <br>），和 GitHub 评论的渲染方式一样。

function esc(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([\w+#.-]*)\s*$/;
const HEADING = /^ {0,3}(#{1,6})\s+(.+?)\s*#*\s*$/;
const HR = /^ {0,3}([-*_])(\s*\1){2,}\s*$/;
const LIST_ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const QUOTE = /^ {0,3}>\s?(.*)$/;
const TABLE_SEP = /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/;

/** 看起来是 Markdown 吗：要有比较明确的标记（标题、代码块、表格、加粗、链接），普通纯文本邮件不误判 */
export function looksLikeMarkdown(text: string): boolean {
  if (!text || text.length > 400_000) return false;
  const lines = text.split(/\r?\n/);
  let score = 0;
  let listLines = 0;
  for (let i = 0; i < lines.length && score < 3; i++) {
    const l = lines[i];
    if (FENCE.test(l)) score += 3;
    else if (HEADING.test(l)) score += 2;
    else if (TABLE_SEP.test(l) && l.includes("-") && i > 0 && lines[i - 1].includes("|")) score += 3;
    else if (LIST_ITEM.test(l)) listLines += 1;
    if (/\*\*[^*\s][^*]*?\*\*|__[^_\s][^_]*?__/.test(l)) score += 2;
    if (/\[[^\]]+\]\((https?:|mailto:)[^)\s]+\)/.test(l)) score += 2;
    if (/`[^`\s][^`]*`/.test(l)) score += 1;
  }
  if (listLines >= 2) score += 1;
  return score >= 3;
}

function safeUrl(raw: string): string | null {
  const url = raw.trim().replace(/^<|>$/g, "");
  return /^(https?:\/\/|mailto:)/i.test(url) ? url : null;
}

/** 行内：代码、链接、图片、加粗、斜体、删除线、自动链接 */
function inline(src: string): string {
  const tokens: string[] = [];
  const hold = (html: string) => `\u0000${tokens.push(html) - 1}\u0000`;
  let s = src.replace(/\u0000/g, "");

  // 反斜杠转义
  s = s.replace(/\\([\\`*_{}[\]()#+\-.!|~>])/g, (_, c: string) => hold(esc(c)));
  // 行内代码
  s = s.replace(/(`+)([^`]|[^`][\s\S]*?[^`])\1(?!`)/g, (_, _t, code: string) => hold(`<code>${esc(code.trim())}</code>`));
  // 图片：不直接加载，显示成链接
  s = s.replace(/!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g, (all, alt: string, url: string) => {
    const u = safeUrl(url);
    return u ? hold(`<a href="${esc(u)}">🖼 ${esc(alt || u)}</a>`) : all;
  });
  // 链接
  s = s.replace(/\[([^\]]+)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g, (all, label: string, url: string) => {
    const u = safeUrl(url);
    return u ? hold(`<a href="${esc(u)}">${emphasis(esc(label))}</a>`) : all;
  });
  // <https://...> 和裸网址
  s = s.replace(/<((?:https?:\/\/|mailto:)[^>\s]+)>/g, (_, u: string) => hold(`<a href="${esc(u)}">${esc(u)}</a>`));
  s = s.replace(/\bhttps?:\/\/[^\s<>"'\u0000]+[^\s<>"'\u0000.,;:!?)\]}，。；：！？）」』】]/g, (u) => hold(`<a href="${esc(u)}">${esc(u)}</a>`));

  s = emphasis(esc(s));
  return s.replace(/\u0000(\d+)\u0000/g, (_, i: string) => tokens[Number(i)]);
}

function emphasis(s: string): string {
  return s
    .replace(/\*\*\*(?=\S)([\s\S]*?\S)\*\*\*/g, "<strong><em>$1</em></strong>")
    .replace(/\*\*(?=\S)([\s\S]*?\S)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^\w])__(?=\S)([\s\S]*?\S)__(?!\w)/g, "$1<strong>$2</strong>")
    .replace(/(^|[^*\w])\*(?=[^\s*])([^*]*?[^\s*])\*(?!\*)/g, "$1<em>$2</em>")
    .replace(/(^|[^\w])_(?=[^\s_])([^_]*?[^\s_])_(?!\w)/g, "$1<em>$2</em>")
    .replace(/~~(?=\S)([\s\S]*?\S)~~/g, "<del>$1</del>");
}

function splitRow(line: string): string[] {
  let l = line.trim();
  if (l.startsWith("|")) l = l.slice(1);
  if (l.endsWith("|") && !l.endsWith("\\|")) l = l.slice(0, -1);
  // 不用后行断言 /(?<!\\)\|/：macOS 12 的 WebKit 不支持 lookbehind，会让整包解析失败
  const cells: string[] = [];
  let cur = "";
  for (let i = 0; i < l.length; i++) {
    if (l[i] === "|" && l[i - 1] !== "\\") {
      cells.push(cur.trim());
      cur = "";
    } else {
      cur += l[i];
    }
  }
  cells.push(cur.trim());
  return cells;
}

function indentOf(line: string): number {
  const m = /^[ \t]*/.exec(line)![0];
  return m.replace(/\t/g, "    ").length;
}

function blocks(lines: string[]): string {
  const out: string[] = [];
  let i = 0;
  const startsBlock = (l: string, next?: string) =>
    FENCE.test(l) || HEADING.test(l) || HR.test(l) || QUOTE.test(l) || LIST_ITEM.test(l) ||
    (l.includes("|") && next !== undefined && TABLE_SEP.test(next) && next.includes("-"));

  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }

    // 代码块
    const fence = FENCE.exec(line);
    if (fence) {
      const mark = fence[1];
      const body: string[] = [];
      i++;
      while (i < lines.length && !new RegExp(`^ {0,3}${mark[0]}{${mark.length},}\\s*$`).test(lines[i])) body.push(lines[i++]);
      i++;
      out.push(`<pre><code>${esc(body.join("\n"))}</code></pre>`);
      continue;
    }

    const h = HEADING.exec(line);
    if (h) {
      out.push(`<h${h[1].length}>${inline(h[2])}</h${h[1].length}>`);
      i++;
      continue;
    }

    if (HR.test(line)) {
      out.push("<hr>");
      i++;
      continue;
    }

    // 引用
    if (QUOTE.test(line)) {
      const body: string[] = [];
      while (i < lines.length && QUOTE.test(lines[i])) body.push(QUOTE.exec(lines[i++])![1]);
      out.push(`<blockquote>${blocks(body)}</blockquote>`);
      continue;
    }

    // 表格
    if (line.includes("|") && i + 1 < lines.length && TABLE_SEP.test(lines[i + 1]) && lines[i + 1].includes("-")) {
      const head = splitRow(line);
      const aligns = splitRow(lines[i + 1]).map((c) =>
        c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : c.startsWith(":") ? "left" : "",
      );
      const cell = (tag: string, c: string, k: number) =>
        `<${tag}${aligns[k] ? ` style="text-align:${aligns[k]}"` : ""}>${inline(c)}</${tag}>`;
      let html = `<table><thead><tr>${head.map((c, k) => cell("th", c, k)).join("")}</tr></thead><tbody>`;
      i += 2;
      while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
        const row = splitRow(lines[i++]);
        html += `<tr>${head.map((_, k) => cell("td", row[k] ?? "", k)).join("")}</tr>`;
      }
      out.push(html + "</tbody></table>");
      continue;
    }

    // 列表（支持缩进嵌套、任务列表）
    const li = LIST_ITEM.exec(line);
    if (li) {
      const base = indentOf(line);
      const ordered = /\d/.test(li[2]);
      const start = ordered ? parseInt(li[2], 10) : 1;
      const items: string[] = [];
      while (i < lines.length) {
        const m = LIST_ITEM.exec(lines[i]);
        if (!m || indentOf(lines[i]) !== base || /\d/.test(m[2]) !== ordered) break;
        const content = [m[3]];
        const contentIndent = base + m[2].length + 1;
        i++;
        // 续行：缩进更深的行（含嵌套列表）；空行后跟着缩进行也算
        while (i < lines.length) {
          const l = lines[i];
          if (!l.trim()) {
            if (i + 1 < lines.length && lines[i + 1].trim() && indentOf(lines[i + 1]) > base) {
              content.push("");
              i++;
              continue;
            }
            break;
          }
          if (indentOf(l) > base) {
            content.push(l.slice(Math.min(indentOf(l), contentIndent)).replace(/^\t/, ""));
            i++;
            continue;
          }
          // 懒续行：没缩进、也不是新的块
          if (!startsBlock(l, lines[i + 1]) && content[content.length - 1] !== "") {
            content.push(l);
            i++;
            continue;
          }
          break;
        }
        let first = content[0];
        let task = "";
        const tm = /^\[([ xX])\]\s+(.*)$/.exec(first);
        if (tm) {
          task = `<input type="checkbox" disabled${tm[1] === " " ? "" : " checked"}> `;
          first = tm[2];
          content[0] = first;
        }
        // 只有一段文字的条目不包 <p>，紧凑显示
        const inner = blocks(content);
        const compact = inner.replace(/^<p>([\s\S]*?)<\/p>/, "$1");
        items.push(`<li${task ? ' class="task"' : ""}>${task}${compact}</li>`);
        // 条目之间隔着空行：继续同一个列表
        if (i < lines.length && !lines[i].trim() && i + 1 < lines.length) {
          const nm = LIST_ITEM.exec(lines[i + 1]);
          if (nm && indentOf(lines[i + 1]) === base && /\d/.test(nm[2]) === ordered) i++;
        }
      }
      out.push(ordered ? `<ol${start !== 1 ? ` start="${start}"` : ""}>${items.join("")}</ol>` : `<ul>${items.join("")}</ul>`);
      continue;
    }

    // 段落：连续的普通行，换行保留
    const para: string[] = [line];
    i++;
    while (i < lines.length && lines[i].trim() && !startsBlock(lines[i], lines[i + 1])) para.push(lines[i++]);
    // Setext 标题：下一行是 === 或 ---
    if (i < lines.length && para.length === 1 && /^ {0,3}(=+|-+)\s*$/.test(lines[i])) {
      const lvl = lines[i].trim()[0] === "=" ? 1 : 2;
      out.push(`<h${lvl}>${inline(para[0].trim())}</h${lvl}>`);
      i++;
      continue;
    }
    out.push(`<p>${para.map((l) => inline(l.trim())).join("<br>")}</p>`);
  }
  return out.join("\n");
}

const STYLE = `<style>
.md-body{line-height:1.7}
.md-body>:first-child{margin-top:0}
.md-body h1,.md-body h2,.md-body h3,.md-body h4,.md-body h5,.md-body h6{margin:1.1em 0 .5em;line-height:1.35;font-weight:600}
.md-body h1{font-size:1.6em;padding-bottom:.25em;border-bottom:1px solid rgba(128,128,128,.3)}
.md-body h2{font-size:1.35em;padding-bottom:.2em;border-bottom:1px solid rgba(128,128,128,.25)}
.md-body h3{font-size:1.15em}
.md-body h4,.md-body h5,.md-body h6{font-size:1em}
.md-body p{margin:0 0 .85em}
.md-body ul,.md-body ol{margin:0 0 .85em;padding-left:1.6em}
.md-body li{margin:.2em 0}
.md-body li>ul,.md-body li>ol{margin:.2em 0}
.md-body li.task{list-style:none;margin-left:-1.3em}
.md-body li.task input{margin:0 .4em 0 0;vertical-align:-1px}
.md-body code{font:.9em/1.5 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;padding:.1em .35em;border:1px solid rgba(128,128,128,.3);border-radius:4px}
.md-body pre{margin:0 0 .9em;padding:10px 12px;border:1px solid rgba(128,128,128,.3);border-radius:6px;overflow-x:auto;white-space:pre}
.md-body pre code{padding:0;border:0;font-size:.88em}
.md-body blockquote{margin:0 0 .85em;padding:0 0 0 12px}
.md-body hr{border:0;border-top:1px solid rgba(128,128,128,.35);margin:1.2em 0}
.md-body table{border-collapse:collapse;margin:0 0 .9em;display:block;overflow-x:auto}
.md-body th,.md-body td{border:1px solid rgba(128,128,128,.35);padding:5px 10px}
.md-body th{font-weight:600}
</style>`;

/** 把 Markdown 文本渲染成邮件正文 HTML（带自身样式） */
export function markdownToHtml(text: string): string {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  return `${STYLE}<div class="md-body">${blocks(lines)}</div>`;
}

/** 列表摘要去掉 Markdown 标记（旧邮件的摘要是同步时存下的，带着 # ** 等符号；新邮件后端已去掉） */
export function cleanSnippet(snippet: string): string {
  if (!/[#*_~`[|]/.test(snippet)) return snippet;
  return snippet
    .replace(/!?\[([^\]]*)\]\([^)\s]*\)?/g, "$1")
    .replace(/\*\*|__|~~|`+/g, "")
    .replace(/(^|\s)#{1,6}(?=\s)/g, "$1")
    .replace(/(^|\s)[-*+]\s+\[[ xX]\](?=\s)/g, "$1")
    .replace(/\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)+\|?/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

/** 正文 HTML 只是纯文本换了行（只有 div/p/br/span 这类标签，或干脆没有 HTML）：这类邮件可以按 Markdown 显示 */
export function isPlainHtml(html: string | undefined | null): boolean {
  if (!html || !html.trim()) return true;
  if (html.length > 400_000) return false;
  return !/<(?!\/?(div|p|br|span)\b[^>]*>)/i.test(html);
}
