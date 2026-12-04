// 收件规则的前端小工具（第 38 节）：从邮件主题推断「核心词」，把规则格式化成一行摘要。
import type { Folder, MailRule, RuleAction, RuleConditions } from "./types";
import type { TranslationKey } from "./i18n";

/**
 * 从主题里取核心词，作为「主题包含」的预填值（用户可改）。
 * 去掉回复/转发前缀、方括号与书名号里的仓库名/分类、owner/repo、#编号，再取第一段描述。
 * 例：「[prompt2app] Run failed: CI #12」→「Run failed」；「【构建】打包失败 #12」→「打包失败」。
 */
export function ruleKeywordOf(subject: string): string {
  let s = subject.trim();
  s = s.replace(/^((re|fwd?|回复|转发)\s*[:：]\s*)+/i, "");
  s = s.replace(/\[[^\]]*\]|【[^】]*】|\([^)]*\)|（[^）]*）/g, " ");
  s = s.replace(/\S+\/\S+/g, " ").replace(/#\s*\d+/g, " ");
  s = s.split(/[:：]|\s[-–—]\s/)[0] ?? "";
  s = s.replace(/\s+/g, " ").replace(/^[\s.,;!?。，；！？-]+|[\s.,;!?。，；！？-]+$/g, "");
  return s.length > 24 ? s.slice(0, 24).trim() : s;
}

/** 条件是否至少填了一个（与后端 normalize_conditions 一致）。 */
export function hasAnyCondition(c: RuleConditions): boolean {
  return !!(c.fromAddress?.trim() || c.fromDomain?.trim() || c.subjectContains?.trim());
}

/** 规则的一行摘要：「发件人是 a@x.com 且 主题包含「打包失败」→ 移到文件夹 打包失败」 */
export function describeRule(rule: MailRule, t: (k: TranslationKey, v?: Record<string, string | number>) => string, folders: Folder[]): string {
  const parts: string[] = [];
  const c = rule.conditions;
  if (c.fromAddress) parts.push(t("ruleCondFrom", { addr: c.fromAddress }));
  if (c.fromDomain) parts.push(t("ruleCondDomain", { domain: c.fromDomain }));
  if (c.subjectContains) parts.push(`${t("ruleCondSubject")}「${c.subjectContains}」`);
  const cond = parts.join(` ${t("ruleSummaryAnd")} `);
  return `${cond} ${t("ruleSummaryArrow")} ${describeAction(rule.action, t, folders)}`;
}

export function describeAction(a: RuleAction, t: (k: TranslationKey, v?: Record<string, string | number>) => string, folders: Folder[]): string {
  switch (a.kind) {
    case "folder": {
      const f = folders.find((x) => x.path === a.path);
      return `${t("ruleActFolder")} ${f?.name ?? a.path}`;
    }
    case "newFolder":
      return `${t("ruleActFolder")} ${a.name}`;
    case "archive":
      return t("ruleActArchive");
    case "markRead":
      return t("ruleActRead");
    case "trash":
      return t("ruleActTrash");
  }
}
