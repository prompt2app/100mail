//! 邮件导出（第 15 节「导出到」）：独立 HTML 文件的生成。
//! 纯逻辑、不依赖 Tauri，可单独 `cargo test -p mail-core`。
//! eml 原文由 engine 的 `get_raw_message` 取得，这里只负责 html。

use chrono::{Local, TimeZone};

use crate::model::{Address, MessageDetail};

/// 转义 HTML 文本与属性值。
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn address_text(a: &Address) -> String {
    match a.name.as_deref().filter(|n| !n.is_empty()) {
        Some(name) => format!("{name} <{}>", a.email),
        None => a.email.clone(),
    }
}

fn address_list(list: &[Address]) -> String {
    list.iter().map(address_text).collect::<Vec<_>>().join(", ")
}

/// 毫秒时间戳 → 本地时间「YYYY-MM-DD HH:MM」；无效时间返回空串。
fn format_date(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).single() {
        Some(dt) => dt.format("%Y-%m-%d %H:%M").to_string(),
        None => String::new(),
    }
}

/// 生成独立的 HTML 文档。`d.html` 必须已经过 sanitize（engine 的 to_detail 保证）；
/// 没有 HTML 正文时用纯文本。文档不含任何远程资源引用（远程图片由调用方以 allow_remote=false 取得）。
pub fn build_html_document(d: &MessageDetail) -> String {
    let subject = escape_html(if d.summary.subject.is_empty() { "(no subject)" } else { &d.summary.subject });
    let from = escape_html(&address_text(&d.summary.from));
    let to = escape_html(&address_list(&d.summary.to));
    let cc = escape_html(&address_list(&d.summary.cc));
    let date = escape_html(&format_date(d.summary.date));
    let body = match (&d.html, &d.text) {
        (Some(html), _) => html.clone(),
        (None, Some(text)) => format!("<pre style=\"white-space:pre-wrap;font:inherit\">{}</pre>", escape_html(text)),
        (None, None) => String::new(),
    };
    let cc_row = if d.summary.cc.is_empty() {
        String::new()
    } else {
        format!("<tr><th>Cc</th><td>{cc}</td></tr>")
    };
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\n\
<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data: cid:; style-src 'unsafe-inline'\">\n\
<title>{subject}</title>\n\
<style>body{{margin:0;padding:32px 40px;font:14px/1.6 -apple-system,BlinkMacSystemFont,\"PingFang SC\",sans-serif;color:#1b1d22;background:#fff}}\
h1{{font-size:20px;margin:0 0 12px}}table.meta{{border-collapse:collapse;font-size:13px;color:#4a4f5a;margin-bottom:20px}}\
table.meta th{{text-align:left;padding:2px 16px 2px 0;font-weight:500;color:#8a9099;vertical-align:top}}\
table.meta td{{padding:2px 0}}hr{{border:0;border-top:1px solid #e8e9ea;margin:0 0 20px}}img{{max-width:100%;height:auto}}</style>\n\
</head><body>\n\
<h1>{subject}</h1>\n\
<table class=\"meta\">\n\
<tr><th>From</th><td>{from}</td></tr>\n\
<tr><th>To</th><td>{to}</td></tr>\n\
{cc_row}\
<tr><th>Date</th><td>{date}</td></tr>\n\
</table>\n\
<hr>\n\
<main>{body}</main>\n\
</body></html>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MessageDetail, MessageSummary};

    fn detail(subject: &str, html: Option<&str>, text: Option<&str>) -> MessageDetail {
        MessageDetail {
            summary: MessageSummary {
                id: "1".into(),
                account_id: "a".into(),
                folder_id: "f".into(),
                thread_id: "t".into(),
                subject: subject.into(),
                from: Address { name: Some("张 <三>".into()), email: "z@x.com".into() },
                to: vec![Address { name: None, email: "me@y.com".into() }],
                cc: vec![],
                date: 0,
                snippet: String::new(),
                seen: true,
                flagged: false,
                pinned: false,
                answered: false,
                has_attachments: false,
                snooze_until: None,
                thread_count: 1,
            },
            reply_to: vec![],
            bcc: vec![],
            message_id_header: None,
            in_reply_to: None,
            references: vec![],
            html: html.map(|s| s.to_string()),
            text: text.map(|s| s.to_string()),
            has_remote_images: false,
            attachments: vec![],
        }
    }

    #[test]
    fn escapes_subject_and_names() {
        let doc = build_html_document(&detail("<script>x</script>", Some("<p>hi</p>"), None));
        assert!(doc.contains("&lt;script&gt;x&lt;/script&gt;"));
        assert!(!doc.contains("<script>x"));
        assert!(doc.contains("张 &lt;三&gt; &lt;z@x.com&gt;"));
        assert!(doc.contains("<main><p>hi</p></main>"));
    }

    #[test]
    fn falls_back_to_plain_text() {
        let doc = build_html_document(&detail("s", None, Some("a < b\nc")));
        assert!(doc.contains("a &lt; b\nc"));
    }

    #[test]
    fn empty_subject_has_placeholder() {
        let doc = build_html_document(&detail("", None, None));
        assert!(doc.contains("<title>(no subject)</title>"));
    }
}
