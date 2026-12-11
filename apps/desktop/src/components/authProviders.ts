// 授权码向导的服务商配置（前端侧）。与 src-tauri/src/auth_window.rs 的 PROVIDERS 保持一致。
import type { AuthProviderId, ServerConfig } from "../types";

export interface AuthProviderMeta {
  id: AuthProviderId;
  /** 邮箱域名（不带 @）；QQ 还接受 foxmail / vip.qq。 */
  emailDomains: string[];
  /** 默认补全的域名（只输入账号时用）。 */
  defaultDomain: string;
  imap: ServerConfig;
  smtp: ServerConfig;
  /** 图标块底色（纯色底 + 白色线性图标）。 */
  color: string;
  nameKey: "awQqName" | "awNetease163" | "awNetease126";
  /** 「去…获取授权码」按钮里用的名字。 */
  shortName: string;
}

export const AUTH_PROVIDERS: Record<AuthProviderId, AuthProviderMeta> = {
  qq: {
    id: "qq",
    emailDomains: ["qq.com", "vip.qq.com", "foxmail.com"],
    defaultDomain: "qq.com",
    imap: { host: "imap.qq.com", port: 993, security: "tls" },
    smtp: { host: "smtp.qq.com", port: 465, security: "tls" },
    color: "#12B7F5",
    nameKey: "awQqName",
    shortName: "QQ 邮箱",
  },
  "163": {
    id: "163",
    emailDomains: ["163.com"],
    defaultDomain: "163.com",
    imap: { host: "imap.163.com", port: 993, security: "tls" },
    smtp: { host: "smtp.163.com", port: 465, security: "tls" },
    color: "#6B7785",
    nameKey: "awNetease163",
    shortName: "163 邮箱",
  },
  "126": {
    id: "126",
    emailDomains: ["126.com"],
    defaultDomain: "126.com",
    imap: { host: "imap.126.com", port: 993, security: "tls" },
    smtp: { host: "smtp.126.com", port: 465, security: "tls" },
    color: "#6B7785",
    nameKey: "awNetease126",
    shortName: "126 邮箱",
  },
};

/** 把输入规整成完整邮箱：QQ 只输数字时补 @qq.com；其余原样（去空白、小写）。 */
export function normalizeAuthEmail(raw: string, meta: AuthProviderMeta): string {
  const v = raw.trim().toLowerCase();
  if (!v) return "";
  if (!v.includes("@") && meta.id === "qq" && /^\d+$/.test(v)) return `${v}@${meta.defaultDomain}`;
  return v;
}

export function emailMatchesProvider(email: string, meta: AuthProviderMeta): boolean {
  const at = email.lastIndexOf("@");
  if (at < 1) return false;
  return meta.emailDomains.includes(email.slice(at + 1));
}

/**
 * 16 位授权码（与 mail-core match_auth_code 一致）：字母或数字，至少有一个字母，保留大小写。
 * QQ 是 16 位小写字母；网易 163 / 126 是大写字母和数字混合（GitHub issue #1：之前只认小写字母，163 的数字输不进去）。
 */
export const AUTH_CODE_RE = /^(?=.*[A-Za-z])[A-Za-z0-9]{16}$/;
