import { useEffect, useRef, useState } from "react";
import { useT } from "../context";
import { useExclusivePopup } from "../popups";
import { timeFor, type TimeOption } from "../utils";
import { CustomTime } from "./Compose";
import { Icon } from "./Icon";
import { LOCALE_OF } from "../i18n";

interface Props {
  rect: DOMRect;
  onPick: (until: number) => void;
  onClose: () => void;
}

const OPTIONS: { o: TimeOption; key: "snooze3h" | "snoozeTonight19" | "snoozeTomorrow8" | "snoozeWeekend" | "snoozeMonday8" }[] = [
  { o: "h3", key: "snooze3h" },
  { o: "tonight19", key: "snoozeTonight19" },
  { o: "tomorrow8", key: "snoozeTomorrow8" },
  { o: "weekend", key: "snoozeWeekend" },
  { o: "monday8", key: "snoozeMonday8" },
];

/** 稍后提醒菜单：锚定在按钮下方，点击外部或 Esc 关闭 */
export function SnoozeMenu({ rect, onPick, onClose }: Props) {
  const { t, lang } = useT();
  const ref = useRef<HTMLDivElement | null>(null);
  const [custom, setCustom] = useState(false);
  useExclusivePopup(true, onClose);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      // 自定义时间弹层渲染在菜单外部：点它不算「点菜单外」，否则弹层会被直接卸载
      const target = e.target as HTMLElement | null;
      if (target?.closest?.(".modal-backdrop.inner")) return;
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !custom) onClose();
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose, custom]);

  const width = 264;
  const left = Math.min(Math.max(8, rect.left), window.innerWidth - width - 8);
  const top = Math.min(rect.bottom + 6, window.innerHeight - 340);

  // 「今天晚些时候」只在同一天内且目标时间在中午之后成立：跨过午夜或落在凌晨/上午（如 00:36 或 01:56 打开，3 小时后是凌晨 3 点）改叫「3 小时后」
  const labelFor = (o: TimeOption, key: (typeof OPTIONS)[number]["key"]) => {
    if (o === "h3") {
      const target = new Date(timeFor(o));
      if (target.getDate() !== new Date().getDate() || target.getHours() < 12) return t("snooze3hPlain");
    }
    return t(key);
  };

  const fmt = (ts: number) => {
    const d = new Date(ts);
    const hm = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
    if (lang === "zh") return `周${["日", "一", "二", "三", "四", "五", "六"][d.getDay()]} ${hm}`;
    // 日语「(金) 08:00」、韩语「(금) 08:00」、英文「Fri 08:00」
    const dow = d.toLocaleDateString(LOCALE_OF[lang], { weekday: "short" });
    return lang === "en" ? `${dow} ${hm}` : `(${dow}) ${hm}`;
  };

  return (
    <>
      <div ref={ref} className="popover snooze-menu" role="menu" style={{ left, top, width }}>
        <div className="popover-title">
          <Icon name="clock" size={13} /> {t("snoozeTitle")}
        </div>
        {OPTIONS.map(({ o, key }) => (
          <button key={o} role="menuitem" className="pop-item" onClick={() => onPick(timeFor(o))}>
            <span>{labelFor(o, key)}</span>
            <span className="faint">{fmt(timeFor(o))}</span>
          </button>
        ))}
        <div className="pop-sep" />
        <button role="menuitem" className="pop-item" onClick={() => setCustom(true)}>
          <span>{t("snoozeCustom")}</span>
        </button>
      </div>
      {custom && (
        <CustomTime
          title={t("snoozeTitle")}
          onCancel={() => setCustom(false)}
          onConfirm={(ts) => {
            setCustom(false);
            onPick(ts);
          }}
        />
      )}
    </>
  );
}
