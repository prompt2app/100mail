//! 收件规则的纯逻辑（第 38 节）：条件归一化、动作校验、命中判断。不访问数据库与网络，便于单测。
//!
//! 条件之间是「且」：填了的条件全部满足才命中；至少要填一个。
//! 规则按创建顺序执行，第一条命中的生效（同一封邮件不会被两条规则重复处理）。

use crate::blocklist;
use crate::model::{Address, MailRule, RuleAction, RuleConditions};
use crate::{Error, Result};

/// 去首尾空白、统一小写，并检查格式。没有任何条件时报错。
pub fn normalize_conditions(c: &RuleConditions) -> Result<RuleConditions> {
    let from_address = match non_empty(&c.from_address) {
        Some(a) => {
            let a = a.to_ascii_lowercase();
            if blocklist::normalize_email(&a).is_none() {
                return Err(Error::msg("发件人地址格式不对，应写作 name@xx.com"));
            }
            Some(a)
        }
        None => None,
    };
    let from_domain = match non_empty(&c.from_domain).map(|d| d.trim_start_matches('@').to_ascii_lowercase()) {
        Some(d) => {
            if !blocklist::valid_domain(&d) {
                return Err(Error::msg("域名格式不对，应写作 xx.com"));
            }
            Some(d)
        }
        None => None,
    };
    let subject_contains = non_empty(&c.subject_contains).map(|s| s.to_string());
    if from_address.is_none() && from_domain.is_none() && subject_contains.is_none() {
        return Err(Error::msg("请至少填写一个条件"));
    }
    Ok(RuleConditions { from_address, from_domain, subject_contains })
}

fn non_empty(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// 动作校验：文件夹路径（或新文件夹名）不能为空，也不能是收件箱本身。
pub fn check_action(a: &RuleAction) -> Result<RuleAction> {
    match a {
        RuleAction::NewFolder { name } => {
            let n = name.trim();
            if n.is_empty() {
                return Err(Error::msg("请输入新文件夹的名字"));
            }
            if n.eq_ignore_ascii_case("INBOX") {
                return Err(Error::msg("不能移到收件箱本身"));
            }
            Ok(RuleAction::NewFolder { name: n.to_string() })
        }
        RuleAction::Folder { path } => {
            let p = path.trim();
            if p.is_empty() {
                return Err(Error::msg("请选择要移到的文件夹"));
            }
            if p.eq_ignore_ascii_case("INBOX") {
                return Err(Error::msg("不能移到收件箱本身"));
            }
            Ok(RuleAction::Folder { path: p.to_string() })
        }
        other => Ok(other.clone()),
    }
}

/// 条件是否命中这封邮件（发件人地址、发件人域名、主题关键词，全部满足才算）。
pub fn matches(c: &RuleConditions, from: &Address, subject: &str) -> bool {
    let email = from.email.trim().to_ascii_lowercase();
    if let Some(a) = &c.from_address {
        if email != *a {
            return false;
        }
    }
    if let Some(d) = &c.from_domain {
        let dom = email.rsplit_once('@').map(|(_, dom)| dom).unwrap_or("");
        // 命中该域名及其子域名：a.xx.com 命中 @xx.com，但 evilxx.com 不命中
        if !(dom == d || dom.ends_with(&format!(".{d}"))) {
            return false;
        }
    }
    if let Some(k) = &c.subject_contains {
        if !subject.to_lowercase().contains(&k.to_lowercase()) {
            return false;
        }
    }
    true
}

/// 第一条命中的启用规则（rules 已按列表顺序排好，上面的先执行）。
pub fn first_match<'a>(rules: &'a [MailRule], from: &Address, subject: &str) -> Option<&'a MailRule> {
    rules.iter().find(|r| r.enabled && matches(&r.conditions, from, subject))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(e: &str) -> Address {
        Address { name: None, email: e.into() }
    }

    fn cond(from: Option<&str>, domain: Option<&str>, subject: Option<&str>) -> RuleConditions {
        RuleConditions {
            from_address: from.map(Into::into),
            from_domain: domain.map(Into::into),
            subject_contains: subject.map(Into::into),
        }
    }

    fn rule(id: &str, c: RuleConditions, enabled: bool) -> MailRule {
        MailRule {
            id: id.into(),
            conditions: c,
            action: RuleAction::Archive,
            account_id: None,
            enabled,
            created_at: 0,
            hits: 0,
            last_hit_at: None,
        }
    }

    #[test]
    fn needs_at_least_one_condition() {
        let e = normalize_conditions(&RuleConditions::default()).unwrap_err().to_string();
        assert!(e.contains("至少"), "{e}");
        // 只有空白也算没有
        assert!(normalize_conditions(&cond(Some("  "), None, Some(""))).is_err());
    }

    #[test]
    fn normalizes_and_validates_each_condition() {
        let n = normalize_conditions(&cond(Some(" Build@GitHub.com "), Some("@GitHub.com"), Some("  Run failed "))).unwrap();
        assert_eq!(n.from_address.as_deref(), Some("build@github.com"));
        assert_eq!(n.from_domain.as_deref(), Some("github.com"));
        assert_eq!(n.subject_contains.as_deref(), Some("Run failed"));
        assert!(normalize_conditions(&cond(Some("not-an-address"), None, None)).is_err());
        assert!(normalize_conditions(&cond(None, Some("localhost"), None)).is_err());
    }

    #[test]
    fn address_domain_and_subject_match() {
        let from = addr("ci-bot@build.example.com");
        assert!(matches(&cond(Some("ci-bot@build.example.com"), None, None), &from, "x"));
        assert!(!matches(&cond(Some("other@build.example.com"), None, None), &from, "x"));
        // 域名命中子域名，但不命中名字相似的别的域名
        assert!(matches(&cond(None, Some("example.com"), None), &from, "x"));
        assert!(!matches(&cond(None, Some("ample.com"), None), &from, "x"));
        assert!(!matches(&cond(None, Some("example.org"), None), &from, "x"));
        // 主题不区分大小写
        assert!(matches(&cond(None, None, Some("打包失败")), &from, "【构建】打包失败 #12"));
        assert!(matches(&cond(None, None, Some("run FAILED")), &from, "Run failed: main"));
        assert!(!matches(&cond(None, None, Some("success")), &from, "Run failed"));
    }

    #[test]
    fn multiple_conditions_must_all_hold() {
        let from = addr("ci@build.example.com");
        let c = cond(None, Some("example.com"), Some("failed"));
        assert!(matches(&c, &from, "Build failed"));
        assert!(!matches(&c, &from, "Build succeeded"));
        assert!(!matches(&c, &addr("ci@other.net"), "Build failed"));
    }

    #[test]
    fn first_enabled_match_wins_in_order() {
        let from = addr("ci@build.example.com");
        let rules = vec![
            rule("disabled", cond(None, Some("example.com"), None), false),
            rule("first", cond(None, None, Some("failed")), true),
            rule("second", cond(None, Some("example.com"), None), true),
        ];
        assert_eq!(first_match(&rules, &from, "Build failed").map(|r| r.id.as_str()), Some("first"));
        assert_eq!(first_match(&rules, &from, "Build ok").map(|r| r.id.as_str()), Some("second"));
        assert!(first_match(&rules, &addr("x@y.org"), "hi").is_none());
    }

    #[test]
    fn folder_action_is_checked() {
        assert!(check_action(&RuleAction::Folder { path: "  ".into() }).is_err());
        assert!(check_action(&RuleAction::Folder { path: "inbox".into() }).is_err());
        assert_eq!(
            check_action(&RuleAction::Folder { path: " 打包失败 ".into() }).unwrap(),
            RuleAction::Folder { path: "打包失败".into() }
        );
        assert_eq!(check_action(&RuleAction::Trash).unwrap(), RuleAction::Trash);
    }
}
