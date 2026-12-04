//! 黑名单的纯逻辑（第二轮）：规则归一化、地址匹配。不访问数据库与网络，便于单测。
//!
//! 规则两种，统一存为 `pattern`：
//! - 地址：`spam@xx.com`（小写，去掉 local part 里的 `+tag`）
//! - 域名：`@xx.com`（以 `@` 开头，命中该域名及所有子域名）

use crate::model::{Address, BlockScope};
use crate::{Error, Result};

/// 规则格式错误的统一文案（DESIGN.md 错误文案表）。
pub const FORMAT_ERR: &str = "格式不对：邮箱写作 spam@xx.com，域名写作 @xx.com";

/// 归一化一个邮箱地址：去首尾空白、转小写、去掉 local part 中的 `+tag`。
/// Gmail（gmail.com / googlemail.com）额外处理：local part 里的 `.` 不影响投递，去掉；googlemail.com 统一成 gmail.com。
/// 不是合法的 `local@domain`（domain 含点）时返回 None。
pub fn normalize_email(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    let (local, domain) = s.rsplit_once('@')?;
    let mut local = local.split('+').next().unwrap_or("").to_string();
    let mut domain = domain.to_string();
    if domain == "googlemail.com" {
        domain = "gmail.com".to_string();
    }
    if domain == "gmail.com" {
        local = local.replace('.', "");
    }
    if local.is_empty() || !valid_domain(&domain) {
        return None;
    }
    Some(format!("{local}@{domain}"))
}

/// 域名合法性：至少一个点，只含字母数字、`-`、`.`，不以点或连字符开头结尾。
/// 域名合法性（收件规则的域名条件也用它）。
pub fn valid_domain(d: &str) -> bool {
    if !d.contains('.') || d.starts_with('.') || d.ends_with('.') || d.contains("..") {
        return false;
    }
    d.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// 把用户输入的规则文本归一化为 pattern。
/// `@xx.com` → `@xx.com`；`Spam+a@XX.com` → `spam@xx.com`；其他返回 `Err(FORMAT_ERR)`。
/// 空输入返回「请输入要拉黑的邮箱地址或域名」。
pub fn normalize_pattern(raw: &str) -> Result<String> {
    let t = raw.trim();
    if t.is_empty() {
        return Err(Error::msg("请输入要拉黑的邮箱地址或域名"));
    }
    if let Some(domain) = t.strip_prefix('@') {
        let d = domain.trim().to_ascii_lowercase();
        if valid_domain(&d) {
            return Ok(format!("@{d}"));
        }
        return Err(Error::msg(FORMAT_ERR));
    }
    normalize_email(t).ok_or_else(|| Error::msg(FORMAT_ERR))
}

/// 从归一化后的地址取域名部分。
pub fn domain_of(email: &str) -> Option<&str> {
    email.rsplit_once('@').map(|(_, d)| d)
}

/// 规则的范围。
pub fn scope_of(pattern: &str) -> BlockScope {
    if pattern.starts_with('@') {
        BlockScope::Domain
    } else {
        BlockScope::Address
    }
}

/// 某条规则（已归一化的 pattern）是否命中某个地址（需已归一化）。
/// 域名规则命中该域名及所有子域名（`a.xx.com` 命中 `@xx.com`），但不命中 `evilxx.com`。
pub fn pattern_matches(pattern: &str, email: &str) -> bool {
    if let Some(d) = pattern.strip_prefix('@') {
        match domain_of(email) {
            Some(ed) => ed == d || (ed.len() > d.len() && ed.ends_with(d) && ed.as_bytes()[ed.len() - d.len() - 1] == b'.'),
            None => false,
        }
    } else {
        pattern == email
    }
}

/// 邮件涉及的地址（From 的全部邮箱、Sender、Reply-To），归一化后去重。不按显示名匹配。
/// `from` 是第一个 From 邮箱，`from_all` 是 From 头里的完整列表（RFC 5322 允许多个）。
pub fn addresses_of(from: &Address, from_all: &[Address], sender: &[Address], reply_to: &[Address]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in std::iter::once(from).chain(from_all.iter()).chain(sender.iter()).chain(reply_to.iter()) {
        if let Some(n) = normalize_email(&a.email) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// 任一地址命中该 pattern。
pub fn any_matches(pattern: &str, emails: &[String]) -> bool {
    emails.iter().any(|e| pattern_matches(pattern, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_case_and_plus_tag() {
        assert_eq!(normalize_email(" Spam+news@XX.com ").as_deref(), Some("spam@xx.com"));
        assert_eq!(normalize_email("a+b+c@x.io").as_deref(), Some("a@x.io"));
        assert_eq!(normalize_email("noat"), None);
        assert_eq!(normalize_email("@x.com"), None);
        assert_eq!(normalize_email("a@nodot"), None);
        assert_eq!(normalize_email("a@.x.com"), None);
    }

    #[test]
    fn normalize_pattern_rules_and_errors() {
        assert_eq!(normalize_pattern("@XX.com").unwrap(), "@xx.com");
        assert_eq!(normalize_pattern("spam+1@xx.com").unwrap(), "spam@xx.com");
        assert_eq!(normalize_pattern("   ").unwrap_err().to_string(), "请输入要拉黑的邮箱地址或域名");
        assert_eq!(normalize_pattern("xx.com").unwrap_err().to_string(), FORMAT_ERR);
        assert_eq!(normalize_pattern("@").unwrap_err().to_string(), FORMAT_ERR);
        assert_eq!(normalize_pattern("@bad_domain").unwrap_err().to_string(), FORMAT_ERR);
    }

    #[test]
    fn domain_rule_matches_subdomains_only() {
        assert!(pattern_matches("@xx.com", "a@xx.com"));
        assert!(pattern_matches("@xx.com", "a@mail.xx.com"));
        assert!(pattern_matches("@xx.com", "a@deep.mail.xx.com"));
        assert!(!pattern_matches("@xx.com", "a@evilxx.com"));
        assert!(!pattern_matches("@xx.com", "a@xx.com.cn"));
        assert!(!pattern_matches("@xx.com", "a@yy.org"));
    }

    #[test]
    fn address_rule_matches_exact_normalized_address() {
        assert!(pattern_matches("spam@xx.com", "spam@xx.com"));
        assert!(!pattern_matches("spam@xx.com", "ham@xx.com"));
        assert!(!pattern_matches("spam@xx.com", "spam@sub.xx.com"));
    }

    #[test]
    fn collects_from_sender_and_reply_to_without_display_name() {
        let from = Address { name: Some("spam@xx.com".into()), email: "Friend@Yy.org".into() };
        let reply = vec![Address { name: None, email: "spam+x@xx.com".into() }];
        let all = addresses_of(&from, &[], &[], &reply);
        assert_eq!(all, vec!["friend@yy.org".to_string(), "spam@xx.com".to_string()]);
        assert!(any_matches("@xx.com", &all));
        // 显示名不参与匹配
        let only_name = Address { name: Some("spam@xx.com".into()), email: "other@yy.org".into() };
        assert!(!any_matches("spam@xx.com", &addresses_of(&only_name, &[], &[], &[])));
    }

    #[test]
    fn multi_from_mailboxes_all_participate() {
        // From: friend@ok.com, spam@blocked.com —— 第二个邮箱也必须参与匹配
        let first = Address { name: None, email: "friend@ok.com".into() };
        let all = vec![first.clone(), Address { name: None, email: "spam@blocked.com".into() }];
        let emails = addresses_of(&first, &all, &[], &[]);
        assert!(any_matches("spam@blocked.com", &emails));
        assert!(any_matches("@blocked.com", &emails));
    }

    #[test]
    fn gmail_dots_and_googlemail_are_the_same_mailbox() {
        assert_eq!(normalize_email("s.p.a.m@gmail.com").as_deref(), Some("spam@gmail.com"));
        assert_eq!(normalize_email("S.pa.m+news@GoogleMail.com").as_deref(), Some("spam@gmail.com"));
        assert_eq!(normalize_email(".@gmail.com"), None);
        // 非 Gmail 的点号保留
        assert_eq!(normalize_email("s.p.a.m@qq.com").as_deref(), Some("s.p.a.m@qq.com"));
        assert!(pattern_matches(&normalize_pattern("spam@gmail.com").unwrap(), &normalize_email("s.pa.m@gmail.com").unwrap()));
    }

    #[test]
    fn scope_follows_pattern_shape() {
        assert_eq!(scope_of("@xx.com"), BlockScope::Domain);
        assert_eq!(scope_of("a@xx.com"), BlockScope::Address);
    }
}
