import { useRef, type ClipboardEvent, type KeyboardEvent } from "react";
import { useT } from "../context";

interface Props {
  value: string;
  onChange: (v: string) => void;
  autoFocus?: boolean;
  disabled?: boolean;
}

/** 规整授权码：去掉空白、横线等分隔符，转小写，只保留 a-z，最多 16 位。 */
export function cleanAuthCode(raw: string): string {
  return raw.toLowerCase().replace(/[^a-z]/g, "").slice(0, 16);
}

/** 16 格授权码输入：4 组，每组 4 格。支持整段粘贴自动分格，输入后自动跳到下一格。 */
export function AuthCodeInput({ value, onChange, autoFocus, disabled }: Props) {
  const { t } = useT();
  const refs = useRef<(HTMLInputElement | null)[]>([]);
  const cells = Array.from({ length: 16 }, (_, i) => value[i] ?? "");

  const focusCell = (i: number) => refs.current[Math.max(0, Math.min(15, i))]?.focus();

  const setAt = (i: number, ch: string) => {
    const arr = cells.slice();
    arr[i] = ch;
    onChange(cleanAuthCode(arr.join("")));
  };

  const onKeyDown = (i: number, e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Backspace" && !cells[i] && i > 0) {
      e.preventDefault();
      setAt(i - 1, "");
      focusCell(i - 1);
    } else if (e.key === "ArrowLeft") {
      focusCell(i - 1);
    } else if (e.key === "ArrowRight") {
      focusCell(i + 1);
    }
  };

  // 从第 i 格开始粘贴整段：前面的字符保留，粘贴内容自动分格
  const onPaste = (i: number, e: ClipboardEvent<HTMLInputElement>) => {
    const text = e.clipboardData.getData("text");
    e.preventDefault();
    const next = cleanAuthCode(cells.slice(0, i).join("") + text);
    onChange(next);
    focusCell(Math.min(next.length, 15));
  };

  return (
    <div className="aw-code" role="group" aria-label={t("awCodeLabel")}>
      {[0, 1, 2, 3].map((g) => (
        <div className="aw-code-group" key={g}>
          {[0, 1, 2, 3].map((k) => {
            const i = g * 4 + k;
            return (
              <input
                key={i}
                ref={(el) => {
                  refs.current[i] = el;
                }}
                className="aw-code-cell"
                value={cells[i]}
                inputMode="text"
                autoComplete="off"
                autoCorrect="off"
                autoCapitalize="off"
                spellCheck={false}
                maxLength={1}
                autoFocus={autoFocus && i === 0}
                disabled={disabled}
                aria-label={`${t("awCodeLabel")} ${i + 1}`}
                onChange={(e) => {
                  const ch = cleanAuthCode(e.target.value).slice(-1);
                  if (!ch) return;
                  // 一次输入多个字符（输入法/粘贴）时整段重新分配
                  if (e.target.value.length > 1) {
                    const merged = cells.slice(0, i).join("") + e.target.value;
                    onChange(cleanAuthCode(merged));
                    focusCell(Math.min(cleanAuthCode(merged).length, 15));
                    return;
                  }
                  setAt(i, ch);
                  focusCell(i + 1);
                }}
                onKeyDown={(e) => onKeyDown(i, e)}
                onPaste={(e) => onPaste(i, e)}
                onFocus={(e) => e.target.select()}
              />
            );
          })}
        </div>
      ))}
    </div>
  );
}
