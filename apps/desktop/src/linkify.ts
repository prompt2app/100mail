// 正文里的网址自动变成可点的链接（LHZP-3554）。
// 很多邮件把网址直接写成文字（如升级日志里的「下载：https://…」，外面没有 <a>），QQ 邮箱网页版显示时会自动加上链接，百邮以前不会。
// 只在显示时处理（HtmlFrame 渲染前），后端存的正文不变：回复/转发的引用、「按 Markdown 显示」的判断都不受影响。

/**
 * 网址只认 RFC 3986 里的 ASCII 字符：遇到空白、中文、全角标点、引号、尖括号就结束，
 * 所以「请访问https://a.com/x，谢谢」只认出 https://a.com/x。协议后面要紧跟字母或数字，光写 https:// 不算。
 */
const URL_RE = /https?:\/\/[a-z0-9][a-z0-9\-._~:\/?#[\]@!$&'()*+,;=%]*/gi;

/** 句末的英文标点不算网址；右括号只在没有配对的左括号时去掉（维基百科那种 Foo_(bar) 要保留） */
function trimTail(url: string): string {
  const count = (ch: string) => url.split(ch).length - 1;
  for (;;) {
    const last = url[url.length - 1];
    if (".,:;!?'*_~".includes(last)) url = url.slice(0, -1);
    else if (last === ")" && count(")") > count("(")) url = url.slice(0, -1);
    else if (last === "]" && count("]") > count("[")) url = url.slice(0, -1);
    else return url;
  }
}

/** 找出纯文字里的 http/https 网址（index 是在 text 里的起点） */
export function findUrls(text: string): { index: number; url: string }[] {
  return Array.from(text.matchAll(URL_RE), (m) => ({ index: m.index, url: trimTail(m[0]) }));
}

/** 这些元素里的文字不加链接：本来就在链接里的、样式、脚本、表单控件 */
const SKIP = "a, style, script, textarea, select, option, button, title";

/**
 * 把 HTML 文字里的网址包成 <a href>，属性里的网址不动。
 * 用 <template> 解析：内容是惰性的，不加载图片、不执行脚本。没有要加的链接时原样返回，不重新序列化。
 */
export function linkifyHtml(html: string): string {
  if (!/https?:\/\//i.test(html)) return html;
  const tpl = document.createElement("template");
  tpl.innerHTML = html;
  const walker = document.createTreeWalker(tpl.content, NodeFilter.SHOW_TEXT);
  const texts: Text[] = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) texts.push(n as Text);
  let changed = false;
  for (const t of texts) {
    if (t.parentElement?.closest(SKIP)) continue;
    const urls = findUrls(t.data);
    if (!urls.length) continue;
    const doc = t.ownerDocument;
    const frag = doc.createDocumentFragment();
    let pos = 0;
    for (const { index, url } of urls) {
      if (index > pos) frag.append(t.data.slice(pos, index));
      const a = doc.createElement("a");
      a.setAttribute("href", url);
      a.textContent = url;
      frag.append(a);
      pos = index + url.length;
    }
    if (pos < t.data.length) frag.append(t.data.slice(pos));
    t.replaceWith(frag);
    changed = true;
  }
  return changed ? tpl.innerHTML : html;
}
