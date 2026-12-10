//! 邮件解析（mail-parser）与发出邮件构建（lettre message builder）。
//! 中文编码（GBK/GB2312/Big5 等）与 RFC 2047 主题由 mail-parser 解码；这里再补 encoding_rs 兜底。

use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, Message, MultiPart, SinglePart};
use mail_parser::{AddressList, MessageParser};

use crate::model::{Address, Draft};
use crate::{Error, Result};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedHeaders {
    pub subject: String,
    pub from: Vec<Address>,
    /// Sender 头（黑名单匹配用，第二轮）。
    pub sender: Vec<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub reply_to: Vec<Address>,
    /// 毫秒时间戳；缺失时为 0（调用方可用 INTERNALDATE 兜底）。
    pub date: i64,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAttachment {
    pub index: usize,
    pub filename: String,
    pub mime_type: String,
    pub inline: bool,
    pub content_id: Option<String>,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedBody {
    pub text: Option<String>,
    pub html: Option<String>,
    pub attachments: Vec<ParsedAttachment>,
}

fn to_addrs(list: Option<AddressList<'_>>) -> Vec<Address> {
    let Some(l) = list else { return vec![] };
    l.mailboxes()
        .filter_map(|m| {
            let email = m.address()?.to_string();
            if email.is_empty() {
                return None;
            }
            let name = m.name().map(|n| n.to_string()).filter(|s| !s.trim().is_empty());
            Some(Address { name, email })
        })
        .collect()
}

fn ids_of(v: Option<mail_parser::TextList<'_>>) -> Vec<String> {
    let clean = |s: &str| s.trim().trim_start_matches('<').trim_end_matches('>').to_string();
    match v {
        Some(t) => t.iter().map(clean).filter(|s| !s.is_empty()).collect(),
        None => vec![],
    }
}

/// 只解析头部（列表同步用，BODY.PEEK[HEADER] 的内容）。
pub fn parse_headers(raw: &[u8]) -> ParsedHeaders {
    let Some(msg) = MessageParser::default().parse_headers(raw) else {
        return ParsedHeaders::default();
    };
    ParsedHeaders {
        subject: msg.subject().map(|s| s.to_string()).unwrap_or_default(),
        from: to_addrs(msg.from()),
        sender: to_addrs(msg.sender()),
        to: to_addrs(msg.to()),
        cc: to_addrs(msg.cc()),
        bcc: to_addrs(msg.bcc()),
        reply_to: to_addrs(msg.reply_to()),
        date: msg.date().map(|d| d.to_timestamp() * 1000).unwrap_or(0),
        message_id: msg.message_id().map(|s| s.trim_matches(|c| c == '<' || c == '>').to_string()),
        in_reply_to: ids_of(msg.in_reply_to()).into_iter().next(),
        references: ids_of(msg.references()),
    }
}

/// 完整解析正文与附件。
pub fn parse_body(raw: &[u8]) -> ParsedBody {
    let Some(msg) = MessageParser::default().parse(raw) else {
        return ParsedBody::default();
    };
    let text = msg.body_text(0).map(|s| s.to_string());
    let html = msg.body_html(0).map(|s| s.to_string());
    let attachments = msg
        .attachments()
        .enumerate()
        .map(|(i, part)| {
            let mime_type = part
                .content_type()
                .map(|c| match c.subtype() {
                    Some(sub) => format!("{}/{}", c.ctype(), sub),
                    None => c.ctype().to_string(),
                })
                .unwrap_or_else(|| "application/octet-stream".into());
            // inline 只看 Content-Disposition；没有 Disposition 时，带 Content-ID 的部件按内嵌图片处理。
            // 带 attachment 且有 Content-ID 的普通附件必须保持为附件。
            let inline = match part.content_disposition() {
                Some(d) => d.is_inline(),
                None => part.content_id().is_some(),
            };
            ParsedAttachment {
                index: i,
                filename: safe_attachment_name(part.attachment_name().unwrap_or(""), i),
                mime_type,
                inline,
                content_id: part.content_id().map(|s| s.trim_matches(|c| c == '<' || c == '>').to_string()),
                data: part.decoded().to_vec(),
            }
        })
        .collect();
    ParsedBody { text, html, attachments }
}

/// 清理邮件里的附件名（不可信输入）：只保留最后一段，去掉 / \\ 、控制字符、':' 与前导点，限制长度。
/// 空名或只剩点时回退为「附件N」（N 从 1 开始）。调用方再用固定名写盘，不能信任原名拼路径。
pub fn safe_attachment_name(raw: &str, index: usize) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| if c == ':' { '_' } else { c })
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    let out: String = trimmed.chars().take(120).collect();
    if out.trim().is_empty() {
        format!("附件{}", index + 1)
    } else {
        out
    }
}

/// 把 GBK/GB2312/Big5 等字节按标签解码（mail-parser 未覆盖时的兜底）。
pub fn decode_with_label(bytes: &[u8], label: &str) -> Option<String> {
    let enc = encoding_rs::Encoding::for_label(label.as_bytes())?;
    let (cow, _, had_errors) = enc.decode(bytes);
    if had_errors { None } else { Some(cow.into_owned()) }
}

/// 摘要：去掉 Markdown 标记（标题 #、加粗 **、列表符号、代码块、表格线、链接网址等），压缩空白后取前 120 个字符。
pub fn snippet_of(text: &str) -> String {
    let plain: Vec<String> = text.lines().map(strip_markdown_line).collect();
    let collapsed: String = plain.iter().flat_map(|l| l.split_whitespace()).collect::<Vec<_>>().join(" ");
    collapsed.chars().take(120).collect()
}

/// 一行 Markdown → 纯文字（只给摘要用，宁可少删也不误删正文）。
fn strip_markdown_line(line: &str) -> String {
    let mut t = line.trim();
    // 代码块围栏、分隔线、表格分隔行：整行不要
    if t.starts_with("```") || t.starts_with("~~~") {
        return String::new();
    }
    if t.len() >= 3 && t.chars().all(|c| matches!(c, '-' | '=' | '*' | '_' | '|' | ':' | ' ')) {
        return String::new();
    }
    // 引用 >
    while let Some(rest) = t.strip_prefix('>') {
        t = rest.trim_start();
    }
    // 标题 #
    let hashes = t.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t']) {
        t = t[hashes..].trim_start();
    }
    // 无序列表符号、任务框
    for m in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(m) {
            t = rest.trim_start();
            break;
        }
    }
    for m in ["[ ] ", "[x] ", "[X] "] {
        if let Some(rest) = t.strip_prefix(m) {
            t = rest;
            break;
        }
    }
    // 表格行：竖线换成空格
    let table = t.starts_with('|');
    // 行内：[文字](网址) / ![说明](网址) 只留文字；去掉 ** __ ~~ `
    let chars: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '[' || (c == '!' && chars.get(i + 1) == Some(&'[')) {
            let open = if c == '!' { i + 1 } else { i };
            if let Some(close) = (open + 1..chars.len()).find(|&k| chars[k] == ']') {
                if chars.get(close + 1) == Some(&'(') {
                    if let Some(end) = (close + 2..chars.len()).find(|&k| chars[k] == ')' || chars[k].is_whitespace()) {
                        if chars[end] == ')' {
                            out.extend(&chars[open + 1..close]);
                            i = end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        let next = chars.get(i + 1).copied();
        if (c == '*' && next == Some('*')) || (c == '_' && next == Some('_')) || (c == '~' && next == Some('~')) {
            i += 2;
            continue;
        }
        if c == '`' {
            i += 1;
            continue;
        }
        out.push(if table && c == '|' { ' ' } else { c });
        i += 1;
    }
    out
}

/// 去掉 Re:/Fwd:/回复：/转发： 等前缀后的主题，用于无 Message-ID 时的会话归并。
pub fn normalize_subject(s: &str) -> String {
    let mut t = s.trim().to_string();
    loop {
        let lower = t.to_lowercase();
        let mut stripped = false;
        for p in ["re:", "re：", "fwd:", "fwd：", "fw:", "fw：", "回复:", "回复：", "转发:", "转发："] {
            if lower.starts_with(p) {
                t = t[p.len()..].trim_start().to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    t.trim().to_string()
}

/// 发出邮件所需的附件（已读入内存）。
#[derive(Debug, Clone)]
pub struct OutgoingFile {
    pub filename: String,
    pub mime_type: String,
    pub data: Vec<u8>,
}

fn mailbox(a: &Address) -> Result<Mailbox> {
    let email: lettre::Address = a
        .email
        .trim()
        .parse()
        .map_err(|_| Error::msg(format!("收件地址格式不正确：{}", a.email)))?;
    Ok(Mailbox::new(a.name.clone().filter(|s| !s.is_empty()), email))
}

/// 构建发出的邮件：HTML/纯文本 alternative + 附件，带 In-Reply-To / References。
pub fn build_message(from: &Address, draft: &Draft, files: &[OutgoingFile], message_id: Option<&str>) -> Result<Message> {
    let mut b = Message::builder().from(mailbox(from)?);
    for a in &draft.to {
        b = b.to(mailbox(a)?);
    }
    for a in &draft.cc {
        b = b.cc(mailbox(a)?);
    }
    for a in &draft.bcc {
        b = b.bcc(mailbox(a)?);
    }
    if draft.to.is_empty() && draft.cc.is_empty() && draft.bcc.is_empty() {
        return Err(Error::msg("请至少填写一个收件人"));
    }
    b = b.subject(draft.subject.clone());
    if let Some(id) = message_id {
        b = b.message_id(Some(format!("<{id}>")));
    }
    if let Some(irt) = &draft.in_reply_to {
        b = b.in_reply_to(format!("<{}>", irt.trim_matches(|c| c == '<' || c == '>')));
    }
    if !draft.references.is_empty() {
        let refs = draft
            .references
            .iter()
            .map(|r| format!("<{}>", r.trim_matches(|c| c == '<' || c == '>')))
            .collect::<Vec<_>>()
            .join(" ");
        b = b.references(refs);
    }
    let text = draft.text.clone().unwrap_or_else(|| crate::sanitize::html_to_text(&draft.html));
    let html = if draft.html.trim().is_empty() { crate::sanitize::text_to_html(&text) } else { draft.html.clone() };
    // 正文里粘贴的图片（data:image/...;base64）改成 cid 内嵌附件：多数邮箱网页版会拦掉 data: 图片
    let (html, inline) = extract_inline_images(&html);
    let alt = MultiPart::alternative()
        .singlepart(SinglePart::plain(text))
        .singlepart(SinglePart::html(html));
    let body = if inline.is_empty() {
        alt
    } else {
        let mut related = MultiPart::related().multipart(alt);
        for img in inline {
            let ct = ContentType::parse(&img.mime_type).unwrap_or(ContentType::parse("image/png").expect("static mime"));
            related = related.singlepart(Attachment::new_inline_with_name(img.cid, img.filename).body(img.data, ct));
        }
        related
    };
    let msg = if files.is_empty() {
        b.multipart(body)
    } else {
        let mut mixed = MultiPart::mixed().multipart(body);
        for f in files {
            let ct = ContentType::parse(&f.mime_type).unwrap_or(ContentType::TEXT_PLAIN);
            mixed = mixed.singlepart(Attachment::new(f.filename.clone()).body(f.data.clone(), ct));
        }
        b.multipart(mixed)
    };
    msg.map_err(|e| Error::msg(format!("邮件构建失败：{e}")))
}

/// 正文内嵌图片（从 data: URI 拆出来的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImage {
    pub cid: String,
    pub filename: String,
    pub mime_type: String,
    pub data: Vec<u8>,
}

/// 把 HTML 里 `src="data:image/<类型>;base64,<数据>"` 的图片换成 `src="cid:<id>"`，返回新 HTML 和拆出的图片。
/// 只认 src 属性（单引号或双引号）；解码失败的保持原样。
pub fn extract_inline_images(html: &str) -> (String, Vec<InlineImage>) {
    let mut out = String::with_capacity(html.len());
    let mut images = Vec::new();
    let mut rest = html;
    let batch = uuid::Uuid::new_v4().simple().to_string();
    loop {
        // 找下一个 src= 后紧跟引号 + data:image/
        let Some(pos) = find_data_src(rest) else {
            out.push_str(rest);
            break;
        };
        let (before, from_quote) = rest.split_at(pos);
        let quote = from_quote.as_bytes()[0] as char;
        let uri_start = &from_quote[1..];
        let Some(end) = uri_start.find(quote) else {
            out.push_str(rest);
            break;
        };
        let uri = &uri_start[..end];
        let after = &uri_start[end + 1..];
        out.push_str(before);
        match decode_data_image(uri) {
            Some((mime_type, data)) => {
                let n = images.len() + 1;
                let cid = format!("img{n}.{batch}@100mail");
                let ext = mime_type.strip_prefix("image/").unwrap_or("png").split('+').next().unwrap_or("png");
                let ext = if ext == "jpeg" { "jpg" } else { ext };
                out.push(quote);
                out.push_str("cid:");
                out.push_str(&cid);
                out.push(quote);
                images.push(InlineImage { cid, filename: format!("image{n}.{ext}"), mime_type, data });
            }
            None => {
                out.push(quote);
                out.push_str(uri);
                out.push(quote);
            }
        }
        rest = after;
    }
    (out, images)
}

/// 返回 `src=` 之后那个引号的位置（引号后面是 data:image/）。
fn find_data_src(s: &str) -> Option<usize> {
    let lower = s.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("src=") {
        let q = from + i + 4;
        let b = lower.as_bytes();
        if q < b.len() && (b[q] == b'"' || b[q] == b'\'') && lower[q + 1..].starts_with("data:image/") {
            return Some(q);
        }
        from = q;
    }
    None
}

fn decode_data_image(uri: &str) -> Option<(String, Vec<u8>)> {
    use base64::Engine;
    let rest = uri.get(5..)?; // 去掉 "data:"
    let (meta, payload) = rest.split_once(',')?;
    let mut parts = meta.split(';');
    let mime_type = parts.next()?.trim().to_ascii_lowercase();
    if !mime_type.starts_with("image/") || !meta.to_ascii_lowercase().split(';').any(|p| p.trim() == "base64") {
        return None;
    }
    let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let data = base64::engine::general_purpose::STANDARD.decode(cleaned.as_bytes()).ok()?;
    if data.is_empty() {
        return None;
    }
    Some((mime_type, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_strips_markdown() {
        let md = "# 周报（12-09）\n\n## 总体\n共 **13 条**，见 [PR #12](https://github.com/x/y/pull/12)\n- [x] 修复 `export_pdf`\n> 引用\n\n| 模块 | 状态 |\n|:---|---:|\n| 导入 | 完成 |\n```bash\npnpm build\n```\n---\n#482 snake_case C# a*b";
        assert_eq!(
            snippet_of(md),
            "周报（12-09） 总体 共 13 条，见 PR #12 修复 export_pdf 引用 模块 状态 导入 完成 pnpm build #482 snake_case C# a*b"
        );
        assert_eq!(snippet_of("Hi Wei,\n\nSee you  there"), "Hi Wei, See you there");
    }

    #[test]
    fn data_images_become_cid_parts() {
        let html = r#"<p>看图</p><img src="data:image/png;base64,aGVsbG8=" style="max-width:100%"><img src='data:image/jpeg;base64,d29y bGQ='><img src="https://x/y.png">"#;
        let (out, imgs) = extract_inline_images(html);
        assert_eq!(imgs.len(), 2);
        assert_eq!(imgs[0].data, b"hello");
        assert_eq!(imgs[0].mime_type, "image/png");
        assert_eq!(imgs[0].filename, "image1.png");
        assert_eq!(imgs[1].data, b"world");
        assert_eq!(imgs[1].filename, "image2.jpg");
        assert!(out.contains(&format!("src=\"cid:{}\"", imgs[0].cid)), "{out}");
        assert!(out.contains(&format!("src='cid:{}'", imgs[1].cid)), "{out}");
        assert!(out.contains(r#"src="https://x/y.png""#));
        assert!(!out.contains("data:image"));
    }

    #[test]
    fn bad_data_uri_is_left_alone() {
        let html = r#"<img src="data:image/png;base64,@@@">"#;
        let (out, imgs) = extract_inline_images(html);
        assert!(imgs.is_empty());
        assert_eq!(out, html);
    }

    #[test]
    fn message_with_pasted_image_is_multipart_related() {
        let from = Address { name: None, email: "a@b.com".into() };
        let draft = Draft {
            to: vec![Address { name: None, email: "c@d.com".into() }],
            subject: "s".into(),
            html: r#"<p>hi</p><img src="data:image/png;base64,aGVsbG8=">"#.into(),
            ..Default::default()
        };
        let raw = String::from_utf8(build_message(&from, &draft, &[], None).unwrap().formatted()).unwrap();
        assert!(raw.contains("multipart/related"), "{raw}");
        assert!(raw.contains("Content-ID: <img1."), "{raw}");
        assert!(raw.contains("cid:img1."), "{raw}");
        assert!(!raw.contains("data:image"), "{raw}");
    }

    #[test]
    fn attachment_names_are_reduced_to_a_safe_basename() {
        assert_eq!(safe_attachment_name("/Users/me/.zshrc", 0), "zshrc");
        assert_eq!(safe_attachment_name("../../x.plist", 0), "x.plist");
        assert_eq!(safe_attachment_name("..\\..\\evil.sh", 0), "evil.sh");
        assert_eq!(safe_attachment_name("..", 2), "附件3");
        assert_eq!(safe_attachment_name("", 0), "附件1");
        assert_eq!(safe_attachment_name("a\u{0}b\n.pdf", 0), "ab.pdf");
        assert_eq!(safe_attachment_name("合同.pdf", 0), "合同.pdf");
        assert!(safe_attachment_name(&"x".repeat(500), 0).chars().count() <= 120);
    }

    #[test]
    fn attachment_with_content_id_but_disposition_attachment_is_not_inline() {
        let raw = b"From: a@b.c\r\nTo: d@e.f\r\nSubject: s\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=XX\r\n\r\n--XX\r\nContent-Type: text/plain\r\n\r\nhi\r\n--XX\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"/etc/x.pdf\"\r\nContent-ID: <c1@x>\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--XX--\r\n";
        let body = parse_body(raw);
        assert_eq!(body.attachments.len(), 1);
        assert!(!body.attachments[0].inline);
        assert_eq!(body.attachments[0].filename, "x.pdf");
    }

    #[test]
    fn normalizes_subject_prefixes() {
        assert_eq!(normalize_subject("Re: Re: 你好"), "你好");
        assert_eq!(normalize_subject("回复：转发: 会议"), "会议");
        assert_eq!(normalize_subject("FWD: x"), "x");
    }

    #[test]
    fn parses_gbk_body_and_rfc2047_subject() {
        // 主题：RFC2047 GB2312 Base64 编码的「会议通知」
        let subject_b64 = base64_encode(&encoding_rs::GBK.encode("会议通知").0);
        let body_gbk = encoding_rs::GBK.encode("请于明天下午参加评审。").0.to_vec();
        let body_b64 = base64_encode(&body_gbk);
        let raw = format!(
            "From: =?GB2312?B?{}?= <boss@example.com>\r\nTo: me@example.com\r\nSubject: =?GB2312?B?{}?=\r\nDate: Mon, 01 Jun 2026 10:00:00 +0800\r\nMessage-ID: <m1@example.com>\r\nIn-Reply-To: <m0@example.com>\r\nReferences: <m0@example.com>\r\nContent-Type: text/plain; charset=GBK\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            base64_encode(&encoding_rs::GBK.encode("老板").0),
            subject_b64,
            body_b64
        );
        let h = parse_headers(raw.as_bytes());
        assert_eq!(h.subject, "会议通知");
        assert_eq!(h.from[0].email, "boss@example.com");
        assert_eq!(h.from[0].name.as_deref(), Some("老板"));
        assert_eq!(h.message_id.as_deref(), Some("m1@example.com"));
        assert_eq!(h.in_reply_to.as_deref(), Some("m0@example.com"));
        assert_eq!(h.references, vec!["m0@example.com".to_string()]);
        let b = parse_body(raw.as_bytes());
        assert!(b.text.unwrap().contains("请于明天下午参加评审"));
    }

    pub(crate) fn base64_encode(data: &[u8]) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(data)
    }
}
