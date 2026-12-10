// 正文编辑器里粘贴图片：截图、复制的图片直接以 <img src="data:..."> 插在光标处。
import type { ClipboardEvent as ReactClipboardEvent } from "react";
import { pastedAttachments, type PickedFile } from "./api";

// 发送时后端（mail-core mime::extract_inline_images）把 data: 图片换成 cid 内嵌附件，收件方正常显示。

/** 单张图片上限：超过就提示，不插入（data: 体积约是原图的 4/3，邮箱普遍限制整封 20~50MB） */
export const MAX_INLINE_IMAGE_BYTES = 10 * 1024 * 1024;

/** 剪贴板 / 拖放里的图片文件 */
export function imageFiles(dt: DataTransfer | null): File[] {
  if (!dt) return [];
  const out: File[] = [];
  for (const item of Array.from(dt.items ?? [])) {
    if (item.kind === "file" && item.type.startsWith("image/")) {
      const f = item.getAsFile();
      if (f) out.push(f);
    }
  }
  if (!out.length) for (const f of Array.from(dt.files ?? [])) if (f.type.startsWith("image/")) out.push(f);
  return out;
}

function readAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result));
    r.onerror = () => reject(r.error);
    r.readAsDataURL(file);
  });
}

/** 在当前光标处插入图片（编辑器需已获得焦点） */
export async function insertImages(files: File[], onTooBig: (name: string) => void): Promise<number> {
  let n = 0;
  for (const f of files) {
    if (f.size > MAX_INLINE_IMAGE_BYTES) {
      onTooBig(f.name || "image");
      continue;
    }
    const url = await readAsDataUrl(f);
    // max-width 让大截图在编辑器和收件方都不撑破版面；后面补一个空段落方便继续打字
    document.execCommand("insertHTML", false, `<img src="${url}"><br>`);
    n++;
  }
  // insertHTML 会丢掉 style 属性：插入后直接给新图片补上，收件方那边大截图也不会撑破版面
  const root = document.activeElement;
  if (root instanceof HTMLElement && root.isContentEditable) {
    root.querySelectorAll<HTMLImageElement>("img[src^='data:']").forEach((img) => {
      img.style.maxWidth = "100%";
      img.style.height = "auto";
    });
  }
  return n;
}

/** 剪贴板里的全部文件（不限类型） */
function allFiles(dt: DataTransfer): File[] {
  const out: File[] = [];
  for (const item of Array.from(dt.items ?? [])) {
    if (item.kind === "file") {
      const f = item.getAsFile();
      if (f) out.push(f);
    }
  }
  return out.length ? out : Array.from(dt.files ?? []);
}

/**
 * 编辑器 onPaste：
 * - 粘贴的是文件（访达/资源管理器里复制的文件）且给了 `onAttach`：作为附件加到底部；
 * - 截图、复制的图片：插在光标处；
 * - `plainText` 为 true 时其余内容一律按纯文本粘贴（快速回复只要文字和图片，不带网页里复制来的字体、颜色）。
 * 返回是否已处理。
 */
export function handleEditorPaste(
  e: ClipboardEvent | ReactClipboardEvent,
  opts: { plainText: boolean; onTooBig: (name: string) => void; onChange?: () => void; onAttach?: (files: PickedFile[]) => void; onError?: (msg: string) => void },
): boolean {
  const dt = e.clipboardData;
  const files = dt ? allFiles(dt) : [];
  const hasFiles = files.length > 0 || (dt ? Array.from(dt.types).includes("Files") : false);
  if (opts.onAttach && hasFiles && dt) {
    e.preventDefault();
    const text = dt.getData("text/plain");
    const imgs = imageFiles(dt);
    void (async () => {
      try {
        // 访达里复制的文件：全部当附件；否则（截图等）图片插正文、其余文件当附件
        const { picked, native } = await pastedAttachments(files);
        if (picked.length) opts.onAttach!(picked);
        if (!native && imgs.length) await insertImages(imgs, opts.onTooBig);
        else if (!picked.length && text) document.execCommand("insertText", false, text);
      } catch (err) {
        opts.onError?.(String(err));
      }
      opts.onChange?.();
    })();
    return true;
  }
  const imgs = imageFiles(dt);
  if (imgs.length) {
    e.preventDefault();
    void insertImages(imgs, opts.onTooBig).then(() => opts.onChange?.());
    return true;
  }
  if (opts.plainText && dt) {
    const text = dt.getData("text/plain");
    e.preventDefault();
    if (text) document.execCommand("insertText", false, text);
    opts.onChange?.();
    return true;
  }
  return false;
}
