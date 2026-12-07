// 列表发件人头像（第三轮 §15）：优先显示发件人域名的图标，取不到或加载失败回退首字母彩色头像。
// 同一域名在一次运行里只请求一次（模块级缓存）；设置里关闭「显示发件人图标」时不请求任何网站。
import { useEffect, useState } from "react";
import { getSenderIcon } from "../api";

const iconCache = new Map<string, Promise<string | null>>();

/** 发件人邮箱 → 域名（小写）；没有 @ 时返回 null */
export function senderDomain(email: string): string | null {
  const at = email.lastIndexOf("@");
  if (at < 0) return null;
  const d = email.slice(at + 1).trim().toLowerCase();
  return d || null;
}

function loadIcon(domain: string): Promise<string | null> {
  let p = iconCache.get(domain);
  if (!p) {
    p = getSenderIcon(domain).catch(() => null);
    iconCache.set(domain, p);
  }
  return p;
}

export function useSenderIcon(domain: string | null, enabled: boolean): string | null {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    if (!enabled || !domain) {
      setSrc(null);
      return;
    }
    let alive = true;
    loadIcon(domain).then((v) => {
      if (alive) setSrc(v);
    });
    return () => {
      alive = false;
    };
  }, [domain, enabled]);
  return src;
}

interface Props {
  className: string;
  email: string;
  initials: string;
  color: string;
  enabled: boolean;
}

/** 公共邮箱域名（qq.com 等）后端不取网站图标（个人发件人不该显示邮箱商的图标），
 *  但邮箱商自己的官方发件地址应显示官方图标：用应用自带的图标，不发网络请求。 */
const OFFICIAL_SENDER_ICONS: Record<string, string> = {
  "10000@qq.com": "/providers/qqmail.png", // QQ邮箱团队
};

export function SenderAvatar({ className, email, initials, color, enabled }: Props) {
  const official = enabled ? OFFICIAL_SENDER_ICONS[email.trim().toLowerCase()] : undefined;
  const domain = official ? null : senderDomain(email);
  const fetched = useSenderIcon(domain, enabled);
  const icon = official ?? fetched;
  const [broken, setBroken] = useState(false);
  // 换了发件人后重新尝试
  useEffect(() => setBroken(false), [icon]);
  if (icon && !broken) {
    return (
      <div className={`${className} avatar sender-icon`} aria-hidden="true">
        <img src={icon} alt="" draggable={false} onError={() => setBroken(true)} />
      </div>
    );
  }
  return (
    <div className={`${className} avatar`} style={{ background: color }} aria-hidden="true">
      {initials}
    </div>
  );
}
