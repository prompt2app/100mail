import { useEffect, useMemo, useRef, useState } from "react";
import { linkifyHtml } from "../linkify";

// 邮件 HTML 渲染：sandbox iframe + CSP（default-src 'none'，邮件自带脚本/onxxx 一律不执行）+ 后端 sanitize 三重保护。
// 注意：sandbox 必须带 allow-scripts —— macOS WebKit 在「禁止脚本」的 frame 里连父页面挂上去的事件监听也不触发，
// 不带的话点链接没反应（Chrome 里却正常，容易误判）。邮件自身脚本仍被 CSP 和 sanitize 挡住。
// 高度按内容自适应；链接点击交给外部（系统浏览器）打开。正文里写成文字的网址先转成链接再显示（LHZP-3554）。

const CSP =
  "default-src 'none'; script-src 'none'; img-src data: cid: https: http:; style-src 'unsafe-inline'; font-src data:; media-src data:; base-uri 'none'; form-action 'none'";

/** 设计型邮件：带背景色/背景图/bgcolor 的营销排版，深色下保持原样（白卡片），不做反色 */
export function isDesignedHtml(html: string): boolean {
  return /\bbgcolor\s*=|background(-color|-image)?\s*:|<img[^>]+(width|height)\s*=\s*["']?\d{3,}/i.test(html);
}

/** 当前界面的正文基准字号（px）：读取页面上 --fs-base 的计算值，随「界面大小」变化。 */
function currentBaseFontPx(): number {
  if (typeof document === "undefined" || !document.body) return 14;
  const probe = document.createElement("div");
  probe.style.cssText = "position:absolute;visibility:hidden;font-size:var(--fs-sm);";
  document.body.appendChild(probe);
  const px = parseFloat(getComputedStyle(probe).fontSize);
  probe.remove();
  return Number.isFinite(px) && px > 0 ? px : 14;
}

function buildDoc(html: string, dark: boolean, designed: boolean, fontPx: number): string {
  // 深色：纯文本 / 简单邮件用深底浅字；设计型邮件仍是白底（外面包圆角白卡片）
  const useDark = dark && !designed;
  const bg = useDark ? "#272a2e" : "#ffffff";
  const fg = useDark ? "#fdfdfd" : "#000000";
  const link = useDark ? "#429fff" : "#0053ce";
  const quote = useDark ? "#858c97" : "#555555";
  return `<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="${CSP}">
<meta name="referrer" content="no-referrer">
<style>
  html,body{margin:0;padding:0;background:${bg};color:${fg};color-scheme:${useDark ? "dark" : "light"};}
  body{padding:22px 24px 26px;font:${fontPx}px/1.7 -apple-system,BlinkMacSystemFont,"PingFang SC","Hiragino Sans GB","Microsoft YaHei",sans-serif;word-wrap:break-word;overflow-wrap:anywhere;}
  img{max-width:100%;height:auto;}
  img[data-blocked-src]{display:block;min-height:96px;min-width:120px;background:#eef0f8;border-radius:8px;}
  a{color:${link};}
  blockquote{margin:8px 0 0 0;padding-left:12px;border-left:2px solid ${useDark ? "#3d4043" : "#c7c7cc"};color:${quote};}
  table{max-width:100%;}
  pre{white-space:pre-wrap;}
${useDark ? `  /* 深色下覆盖邮件自带的内联深色字（如 color:#1d1d1f），否则正文在深底上看不清 */
  body *:not(a){color:${fg} !important;}
  body *{background-color:transparent !important;}
  body img{background-color:initial !important;}` : ""}
</style></head><body>${html}</body></html>`;
}

interface Props {
  html: string;
  onLink: (url: string) => void;
  minHeight?: number;
  dark?: boolean;
}

export function HtmlFrame({ html, onLink, minHeight = 60, dark = false }: Props) {
  const ref = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(minHeight);
  const designed = useMemo(() => isDesignedHtml(html), [html]);
  // 每次渲染读取一次字号：界面大小切换后，重新渲染时正文字号跟着变
  const fontPx = currentBaseFontPx();
  const linked = useMemo(() => linkifyHtml(html), [html]);
  const srcDoc = useMemo(() => buildDoc(linked, dark, designed, fontPx), [linked, dark, designed, fontPx]);
  const linkRef = useRef(onLink);
  linkRef.current = onLink;
  const cleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => () => cleanupRef.current?.(), []);

  // 不等 load 事件：带远程图片的邮件（GitHub 头像等）图片很慢时，iframe 的 load 要等所有图片，
  // 正文会一直卡在 60px 高、看起来像「打开慢」。挂载后自己量高度，文档解析出来就撑开。
  useEffect(() => {
    const frame = ref.current;
    if (!frame) return;
    let alive = true;
    let timer = 0;
    let last = -1;
    let still = 0;
    const started = performance.now();
    const measure = () => {
      if (!alive) return;
      if (performance.now() - started > 3000) return; // 最多量 3 秒，剩下的交给 onLoad
      const doc = frame.contentDocument;
      const h = doc?.documentElement ? Math.max(minHeight, doc.documentElement.scrollHeight) : 0;
      if (h > 0) {
        setHeight((prev) => (prev === h ? prev : h));
        if (h === last) still += 1;
        else {
          still = 0;
          last = h;
        }
      }
      // 高度连续几次不变（文档已解析完）就停；onLoad 之后由 ResizeObserver 接管；还没解析出来就继续量
      if (h <= 0 || still < 4) timer = window.setTimeout(measure, 80);
    };
    measure();
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [srcDoc, minHeight]);

  const handleLoad = () => {
    cleanupRef.current?.();
    const frame = ref.current;
    const doc = frame?.contentDocument;
    if (!frame || !doc) return;
    const resize = () => setHeight(Math.max(minHeight, doc.documentElement.scrollHeight));
    resize();
    const imgs = Array.from(doc.images);
    const onImg = () => resize();
    imgs.forEach((img) => img.addEventListener("load", onImg));
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(resize) : null;
    ro?.observe(doc.body);
    const onClick = (e: MouseEvent) => {
      const a = (e.target as Element | null)?.closest?.("a[href]") as HTMLAnchorElement | null;
      if (!a) return;
      e.preventDefault();
      const href = a.getAttribute("href") ?? "";
      if (/^(https?|mailto):/i.test(href)) linkRef.current(href);
    };
    doc.addEventListener("click", onClick);
    // 焦点在 iframe 里时，主文档的 window keydown 收不到键盘事件（j/k 等快捷键失效）。
    // 这里把 iframe 里的按键转发到主窗口，快捷键照常工作；不 preventDefault，所以选中、复制（⌘C）仍由浏览器自己处理。
    const onKey = (e: KeyboardEvent) => {
      window.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: e.key,
          code: e.code,
          shiftKey: e.shiftKey,
          altKey: e.altKey,
          ctrlKey: e.ctrlKey,
          metaKey: e.metaKey,
          repeat: e.repeat,
          bubbles: true,
          cancelable: true,
        }),
      );
    };
    // 点一下正文（没有选中文字）后，把焦点还给主文档：窗口拖动、主界面快捷键都依赖主文档持有焦点。
    // 有选中文字时保留在 iframe 里，否则 ⌘C 会复制不到选中内容。
    const onUp = () => {
      window.setTimeout(() => {
        const sel = doc.getSelection();
        if (!sel || sel.isCollapsed) window.focus();
      }, 0);
    };
    doc.addEventListener("keydown", onKey);
    doc.addEventListener("mouseup", onUp);
    cleanupRef.current = () => {
      imgs.forEach((img) => img.removeEventListener("load", onImg));
      ro?.disconnect();
      doc.removeEventListener("click", onClick);
      doc.removeEventListener("keydown", onKey);
      doc.removeEventListener("mouseup", onUp);
    };
  };

  const frame = (
    <iframe
      ref={ref}
      className="html-frame"
      title="mail-body"
      srcDoc={srcDoc}
      sandbox="allow-same-origin allow-scripts"
      referrerPolicy="no-referrer"
      style={{ height }}
      onLoad={handleLoad}
    />
  );
  // 深色下设计型邮件：圆角白卡片包裹，保证可读
  return dark && designed ? <div className="html-card">{frame}</div> : frame;
}
