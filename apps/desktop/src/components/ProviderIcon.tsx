/** 授权码向导 / 添加账号的服务商图标块：Google 官方四色 G；QQ 邮箱、网易邮箱用各自官网图标（public/providers/，白底细描边，与 Google 一致）；其他用中性灰底 + @。 */
export type ProviderKind = "google" | "qq" | "163" | "126" | "other";

const COLORS: Record<ProviderKind, string> = {
  google: "#ffffff",
  qq: "#12B7F5",
  "163": "#6B7785",
  "126": "#6B7785",
  other: "#6B7785",
};

export function ProviderIcon({ kind, size = 28 }: { kind: ProviderKind; size?: number }) {
  const radius = Math.round(size * 0.25);
  const box = { width: size, height: size, borderRadius: radius };
  if (kind === "google") {
    return (
      <span className="aw-ico google" style={box} aria-hidden="true">
        <svg width={Math.round(size * 0.58)} height={Math.round(size * 0.58)} viewBox="0 0 48 48">
          <path fill="#EA4335" d="M24 9.5c3.5 0 6.6 1.2 9.1 3.5l6.8-6.8C35.9 2.4 30.5 0 24 0 14.6 0 6.5 5.4 2.6 13.3l7.9 6.1C12.4 13.4 17.7 9.5 24 9.5z" />
          <path fill="#4285F4" d="M46.5 24.5c0-1.6-.1-3.1-.4-4.5H24v9h12.7c-.6 3-2.2 5.5-4.7 7.2l7.6 5.9c4.4-4.1 7-10.1 7-17.6z" />
          <path fill="#FBBC05" d="M10.5 28.6c-.5-1.4-.8-2.9-.8-4.6s.3-3.2.8-4.6l-7.9-6.1C.9 17.6 0 20.7 0 24s.9 6.4 2.6 9.7l7.9-6.1z" />
          <path fill="#34A853" d="M24 48c6.5 0 11.9-2.1 15.9-5.8l-7.6-5.9c-2.1 1.4-4.8 2.3-8.3 2.3-6.3 0-11.6-4.2-13.5-9.9l-7.9 6.1C6.5 42.6 14.6 48 24 48z" />
        </svg>
      </span>
    );
  }
  const brandImg = kind === "qq" ? "/providers/qqmail.png" : kind === "163" || kind === "126" ? "/providers/netease.png" : null;
  if (brandImg) {
    return (
      <span className="aw-ico google" style={box} aria-hidden="true">
        <img src={brandImg} alt="" width={Math.round(size * 0.72)} height={Math.round(size * 0.72)} draggable={false} style={{ display: "block" }} />
      </span>
    );
  }
  if (kind === "other") {
    // 与上面几个白底品牌图标统一：白底细描边 + 灰色线性 @
    return (
      <span className="aw-ico google" style={box} aria-hidden="true">
        <svg width={Math.round(size * 0.56)} height={Math.round(size * 0.56)} viewBox="0 0 24 24" fill="none" stroke="#6B7785" strokeWidth="1.7" strokeLinecap="round">
          <circle cx="12" cy="12" r="3.6" />
          <path d="M15.6 12v1.4a2.6 2.6 0 0 0 5.2 0V12a8.8 8.8 0 1 0-3.5 7" />
        </svg>
      </span>
    );
  }
  const bg = COLORS[kind];
  return (
    <span className="aw-ico" style={{ ...box, background: bg }} aria-hidden="true">
      <svg width={Math.round(size * 0.6)} height={Math.round(size * 0.6)} viewBox="0 0 24 24" fill="none" stroke="#fff" strokeWidth="1.7" strokeLinejoin="round">
          <rect x="3.5" y="5.5" width="17" height="13" rx="2" />
          <path d="M4 7l8 6 8-6" />
      </svg>
    </span>
  );
}
