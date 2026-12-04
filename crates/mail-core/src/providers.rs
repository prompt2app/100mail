//! 常见邮箱服务商预设 + 按邮箱域名自动识别。
//! 授权码说明与链接来自各服务商官网的通用指引，界面文案中文。

use crate::model::{OAuthProvider, ProviderPreset, Security, ServerConfig};

fn tls(host: &str, port: u16) -> ServerConfig {
    ServerConfig { host: host.into(), port, security: Security::Tls }
}

fn starttls(host: &str, port: u16) -> ServerConfig {
    ServerConfig { host: host.into(), port, security: Security::Starttls }
}

fn preset(
    id: &str,
    name: &str,
    domains: &[&str],
    imap: ServerConfig,
    smtp: ServerConfig,
    help_url: Option<&str>,
    auth_hint: &str,
) -> ProviderPreset {
    ProviderPreset {
        id: id.into(),
        name: name.into(),
        domains: domains.iter().map(|d| d.to_string()).collect(),
        imap,
        smtp,
        help_url: help_url.map(|s| s.to_string()),
        auth_hint: auth_hint.into(),
        oauth_provider: None,
    }
}

/// 全部预设（顺序即界面展示顺序）。
pub fn list_providers() -> Vec<ProviderPreset> {
    let mut list = vec![
        preset(
            "qq",
            "QQ 邮箱",
            &["qq.com", "vip.qq.com"],
            tls("imap.qq.com", 993),
            tls("smtp.qq.com", 465),
            Some("https://service.mail.qq.com/detail/0/75"),
            "登录 QQ 邮箱网页版 → 设置 → 账户 → 开启 IMAP/SMTP 服务，按提示用手机发送短信后获得 16 位授权码。这里填写的是授权码，不是 QQ 密码。",
        ),
        preset(
            "163",
            "网易 163 邮箱",
            &["163.com"],
            tls("imap.163.com", 993),
            tls("smtp.163.com", 465),
            Some("https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2"),
            "登录网页版邮箱 → 设置 → POP3/SMTP/IMAP，开启 IMAP 服务并设置客户端授权密码。填写的是授权密码，不是登录密码。",
        ),
        preset(
            "126",
            "网易 126 邮箱",
            &["126.com"],
            tls("imap.126.com", 993),
            tls("smtp.126.com", 465),
            Some("https://help.mail.126.com/"),
            "登录网页版邮箱 → 设置 → POP3/SMTP/IMAP，开启 IMAP 服务并设置客户端授权密码。",
        ),
        preset(
            "yeah",
            "网易 yeah.net",
            &["yeah.net"],
            tls("imap.yeah.net", 993),
            tls("smtp.yeah.net", 465),
            None,
            "在网页版设置中开启 IMAP，并设置客户端授权密码。",
        ),
        preset(
            "exmail",
            "腾讯企业邮",
            &["exmail.qq.com"],
            tls("imap.exmail.qq.com", 993),
            tls("smtp.exmail.qq.com", 465),
            Some("https://exmail.qq.com/"),
            "企业邮箱后台或网页版「设置 → 邮箱绑定 / 客户端设置」中开启 IMAP/SMTP，使用客户端专用密码。",
        ),
        preset(
            "aliyun-qiye",
            "阿里企业邮",
            &["qiye.aliyun.com"],
            tls("imap.qiye.aliyun.com", 993),
            tls("smtp.qiye.aliyun.com", 465),
            Some("https://qiye.aliyun.com/"),
            "企业邮箱网页版 → 设置 → 客户端设置，开启 IMAP/SMTP；密码为邮箱登录密码或客户端专用密码（以管理员设置为准）。",
        ),
        preset(
            "sina",
            "新浪邮箱",
            &["sina.com", "sina.cn", "vip.sina.com"],
            tls("imap.sina.com", 993),
            tls("smtp.sina.com", 465),
            Some("https://mail.sina.com.cn/"),
            "网页版邮箱 → 设置 → 客户端 → 开启 IMAP/SMTP 服务，并按提示设置客户端登录密码。",
        ),
        preset(
            "gmail",
            "Gmail",
            &["gmail.com", "googlemail.com"],
            tls("imap.gmail.com", 993),
            tls("smtp.gmail.com", 465),
            Some("https://support.google.com/mail/answer/185833"),
            "需要先开启两步验证，然后在 Google 账号「应用专用密码」里生成一个 16 位密码，填在这里。普通登录密码无法使用。",
        ),
        preset(
            "outlook",
            "Outlook / Hotmail",
            &["outlook.com", "hotmail.com", "live.com", "msn.com"],
            ServerConfig { host: "outlook.office365.com".into(), port: 993, security: Security::Tls },
            ServerConfig { host: "smtp.office365.com".into(), port: 587, security: Security::Starttls },
            Some("https://support.microsoft.com/zh-cn/account-billing/"),
            "Outlook 个人版已停用基础密码登录，需在微软账号安全设置里使用应用密码，或改用 OAuth（本应用暂不支持）。",
        ),
        preset(
            "office365",
            "Microsoft 365 企业邮箱",
            &["office365.com"],
            ServerConfig { host: "outlook.office365.com".into(), port: 993, security: Security::Tls },
            ServerConfig { host: "smtp.office365.com".into(), port: 587, security: Security::Starttls },
            Some("https://learn.microsoft.com/zh-cn/exchange/mail-protocols"),
            "管理员需为邮箱开启 IMAP 和 SMTP AUTH；多数租户需要 OAuth，本应用暂不支持，可能无法登录。",
        ),
        preset(
            "icloud",
            "iCloud 邮件",
            &["icloud.com", "me.com", "mac.com"],
            tls("imap.mail.me.com", 993),
            // 587 端口要求 STARTTLS，不是隐式 TLS（465 才是隐式 TLS）
            starttls("smtp.mail.me.com", 587),
            Some("https://support.apple.com/zh-cn/102654"),
            "在 apple.com 账户安全页面生成「App 专用密码」，填在这里（不是 Apple ID 登录密码）。",
        ),
        preset(
            "yahoo",
            "Yahoo 邮箱",
            &["yahoo.com", "yahoo.com.cn", "ymail.com"],
            tls("imap.mail.yahoo.com", 993),
            tls("smtp.mail.yahoo.com", 465),
            Some("https://help.yahoo.com/kb/SLN15241.html"),
            "在 Yahoo 账户安全设置中生成「应用密码」，填在这里。",
        ),
        preset(
            "foxmail",
            "Foxmail",
            &["foxmail.com"],
            tls("imap.qq.com", 993),
            tls("smtp.qq.com", 465),
            Some("https://service.mail.qq.com/detail/0/75"),
            "Foxmail 使用 QQ 邮箱的服务器，需在 QQ 邮箱网页版开启 IMAP/SMTP 并获取授权码。",
        ),
    ];
    // 第二轮：支持一键授权（OAuth2）的服务商
    for p in list.iter_mut() {
        if p.id == "gmail" {
            p.oauth_provider = Some(OAuthProvider::Gmail);
        }
    }
    list
}

/// Gmail 预设（一键授权与 XOAUTH2 登录使用）。
pub fn gmail_preset() -> ProviderPreset {
    list_providers().into_iter().find(|p| p.id == "gmail").expect("gmail 预设存在")
}

/// 按邮箱地址的域名识别服务商；识别不出返回 None（界面展开手动填写）。
pub fn detect_provider(email: &str) -> Option<ProviderPreset> {
    let domain = email.rsplit_once('@')?.1.trim().to_ascii_lowercase();
    if domain.is_empty() {
        return None;
    }
    list_providers()
        .into_iter()
        .find(|p| p.domains.iter().any(|d| *d == domain))
}

/// 需要在登录前发送 IMAP ID 命令的服务器（网易、QQ 系要求，否则拒绝 SELECT）。
pub fn needs_imap_id(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    ["163.com", "126.com", "yeah.net", "qq.com", "foxmail.com"]
        .iter()
        .any(|s| h.ends_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_known_domains() {
        assert_eq!(detect_provider("a@QQ.com").unwrap().id, "qq");
        assert_eq!(detect_provider("x@163.com").unwrap().id, "163");
        assert_eq!(detect_provider("x@exmail.qq.com").unwrap().id, "exmail");
        assert_eq!(detect_provider("x@qiye.aliyun.com").unwrap().id, "aliyun-qiye");
        assert_eq!(detect_provider("x@gmail.com").unwrap().id, "gmail");
        assert_eq!(detect_provider("x@hotmail.com").unwrap().id, "outlook");
        assert_eq!(detect_provider("x@icloud.com").unwrap().id, "icloud");
        let icloud = detect_provider("x@icloud.com").unwrap();
        assert_eq!(icloud.smtp.port, 587);
        assert_eq!(icloud.smtp.security, Security::Starttls);
        assert_eq!(detect_provider("x@yahoo.com").unwrap().id, "yahoo");
        assert_eq!(detect_provider("x@foxmail.com").unwrap().id, "foxmail");
        assert_eq!(detect_provider("x@sina.com").unwrap().id, "sina");
        assert!(detect_provider("x@example.org").is_none());
    }
}
