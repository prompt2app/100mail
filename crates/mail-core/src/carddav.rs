//! 读邮箱服务器上的通讯录（CardDAV，只读）。
//!
//! 实测（2026-12-10）：
//! - QQ 邮箱 `dav.qq.com`、腾讯企业邮 `dav.exmail.qq.com`：用邮箱地址 + 授权码 Basic 登录；
//!   `/.well-known/carddav` 301 到 `/card/`，principal `/card/<邮箱>`，通讯录 `/card/addressbook/`。
//! - 两家都不支持 `addressbook-query`（企业邮 501、QQ 404），单张 GET 也 404，
//!   所以统一用「PROPFIND Depth:1 列出名片地址 → addressbook-multiget 分批取回」。
//! - 企业邮的「公司人员」（企业通讯录）不在 CardDAV 里，只能读到个人通讯录。

use std::time::Duration;

use base64::Engine as _;

use crate::model::Address;
use crate::{Error, Result};

/// 已知支持 CardDAV 的邮箱：按 IMAP 服务器找通讯录服务器。
pub fn dav_base_for_imap(imap_host: &str) -> Option<&'static str> {
    match imap_host.trim().to_ascii_lowercase().as_str() {
        "imap.qq.com" => Some("https://dav.qq.com/"),
        "imap.exmail.qq.com" => Some("https://dav.exmail.qq.com/"),
        _ => None,
    }
}

/// 一次 multiget 取多少张名片
const BATCH: usize = 100;
/// 名片上限：防止异常服务器把内存撑爆
const MAX_CARDS: usize = 20_000;

fn http_client() -> Result<reqwest::Client> {
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = tokio_rustls::rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .timeout(Duration::from_secs(30))
        // 重定向自己处理：要保留 Authorization 头和 PROPFIND 方法
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| Error::msg(format!("网络组件初始化失败：{e}")))
}

struct Dav {
    http: reqwest::Client,
    auth: String,
}

impl Dav {
    /// 发一个 WebDAV 请求，返回（状态码，Location，正文）
    async fn req(&self, method: &str, url: &str, depth: &str, body: String) -> Result<(u16, Option<String>, String)> {
        let m = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| Error::msg(e.to_string()))?;
        let resp = self
            .http
            .request(m, url)
            .header("Authorization", &self.auth)
            .header("Depth", depth)
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(body)
            .send()
            .await
            .map_err(|_| Error::msg("无法连接通讯录服务器，请检查网络后重试"))?;
        let code = resp.status().as_u16();
        let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
        let text = resp.text().await.unwrap_or_default();
        if code == 401 || code == 403 {
            return Err(Error::msg("通讯录登录失败：授权码不对或邮箱没有开启通讯录同步"));
        }
        Ok((code, loc, text))
    }

    async fn propfind(&self, url: &str, depth: &str, props: &str) -> Result<String> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav"><d:prop>{props}</d:prop></d:propfind>"#
        );
        let (code, _, text) = self.req("PROPFIND", url, depth, body).await?;
        if code != 207 {
            return Err(Error::msg(format!("通讯录服务器返回 {code}")));
        }
        Ok(text)
    }
}

fn join(base: &str, href: &str) -> Result<String> {
    let b = url::Url::parse(base).map_err(|e| Error::msg(e.to_string()))?;
    Ok(b.join(href).map_err(|e| Error::msg(e.to_string()))?.to_string())
}

/// 读整个通讯录：返回（名字，邮箱）列表，同一邮箱只出现一次。
pub async fn fetch_contacts(base: &str, username: &str, password: &str) -> Result<Vec<Address>> {
    let auth = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}")));
    let dav = Dav { http: http_client()?, auth };

    // 1. 服务发现：/.well-known/carddav 通常重定向到真正的入口
    let mut start = base.to_string();
    let wk = join(base, ".well-known/carddav")?;
    let (code, loc, _) = dav
        .req("PROPFIND", &wk, "0", r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:current-user-principal/></d:prop></d:propfind>"#.into())
        .await?;
    if (300..400).contains(&code) {
        if let Some(l) = loc {
            start = join(base, &l)?;
        }
    }

    // 2. 当前用户 → 3. 通讯录所在目录
    let p = dav.propfind(&start, "0", "<d:current-user-principal/>").await?;
    let principal = first_href_in(&p, "current-user-principal").map(|h| join(&start, &h)).transpose()?.unwrap_or(start.clone());
    let h = dav.propfind(&principal, "0", "<c:addressbook-home-set/>").await?;
    let home = first_href_in(&h, "addressbook-home-set").map(|x| join(&principal, &x)).transpose()?.unwrap_or(principal.clone());

    // 4. 列出通讯录（资源类型里带 addressbook 的）
    let l = dav.propfind(&home, "1", "<d:resourcetype/>").await?;
    let mut books = vec![];
    for resp in elements(&l, "response") {
        let is_book = elements(resp, "resourcetype").iter().any(|rt| !elements(rt, "addressbook").is_empty());
        if let (true, Some(href)) = (is_book, elements(resp, "href").first()) {
            books.push(join(&home, &xml_unescape(href.trim()))?);
        }
    }

    let mut out: Vec<Address> = vec![];
    let mut seen = std::collections::HashSet::new();
    for book in books {
        // 5. 列出名片地址
        let list = dav.propfind(&book, "1", "<d:getetag/>").await?;
        let book_path = url::Url::parse(&book).map(|u| u.path().to_string()).unwrap_or_default();
        let hrefs: Vec<String> = elements(&list, "response")
            .iter()
            .filter_map(|r| elements(r, "href").first().map(|h| xml_unescape(h.trim())))
            .filter(|h| h.trim_end_matches('/') != book_path.trim_end_matches('/') && !h.ends_with('/'))
            .take(MAX_CARDS)
            .collect();
        // 6. 分批取回
        for chunk in hrefs.chunks(BATCH) {
            let hs: String = chunk.iter().map(|h| format!("<d:href>{}</d:href>", xml_escape(h))).collect();
            let body = format!(
                r#"<?xml version="1.0" encoding="utf-8"?><c:addressbook-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav"><d:prop><d:getetag/><c:address-data/></d:prop>{hs}</c:addressbook-multiget>"#
            );
            let (code, _, text) = dav.req("REPORT", &book, "1", body).await?;
            if code != 207 {
                return Err(Error::msg(format!("读取通讯录失败：服务器返回 {code}")));
            }
            for data in elements(&text, "address-data") {
                for a in parse_vcard(&xml_unescape(data)) {
                    if seen.insert(a.email.clone()) {
                        out.push(a);
                    }
                }
            }
        }
    }
    Ok(out)
}

// ---------- 极简 XML：只按本地名找元素（忽略命名空间前缀），够解析 multistatus ----------

/// 所有本地名为 `local` 的元素的内部内容（不处理同名嵌套；自闭合元素返回空串）。
fn elements<'a>(xml: &'a str, local: &str) -> Vec<&'a str> {
    let mut out = vec![];
    let mut i = 0;
    while let Some(off) = xml[i..].find('<') {
        let start = i + off;
        let rest = &xml[start + 1..];
        let name_end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(rest.len());
        let name = &rest[..name_end];
        let Some(gt) = rest.find('>') else { break };
        i = start + 1 + gt + 1;
        if name.starts_with('/') || name.starts_with('?') || name.starts_with('!') {
            continue;
        }
        if name.rsplit(':').next() != Some(local) {
            continue;
        }
        if rest[..gt].ends_with('/') {
            out.push("");
            continue;
        }
        let close = format!("</{name}>");
        if let Some(e) = xml[i..].find(&close) {
            out.push(&xml[i..i + e]);
            i += e + close.len();
        }
    }
    out
}

fn first_href_in(xml: &str, prop: &str) -> Option<String> {
    elements(xml, prop).iter().find_map(|p| elements(p, "href").first().map(|h| xml_unescape(h.trim()))).filter(|h| !h.is_empty())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn xml_unescape(s: &str) -> String {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")) {
        return inner.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        let Some(semi) = tail.find(';').filter(|&n| n <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------- vCard ----------

fn vcard_unescape(v: &str) -> String {
    v.replace("\\n", " ").replace("\\N", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\").trim().to_string()
}

/// 解析一段文本里的所有 vCard，每个邮箱一条（名字取 FN，没有就用 N 拼）。分组名片（KIND:group）跳过。
pub fn parse_vcard(text: &str) -> Vec<Address> {
    // 折行：CRLF/LF 后跟空格或 Tab 表示接续上一行
    let unfolded = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let mut out = vec![];
    let (mut fn_, mut n, mut emails, mut group) = (String::new(), String::new(), Vec::<String>::new(), false);
    for line in unfolded.lines() {
        let Some((head, value)) = line.split_once(':') else { continue };
        let mut parts = head.split(';');
        let name = parts.next().unwrap_or("").rsplit('.').next().unwrap_or("").to_ascii_uppercase();
        match name.as_str() {
            "BEGIN" => (fn_, n, emails, group) = (String::new(), String::new(), vec![], false),
            "FN" => fn_ = vcard_unescape(value),
            "N" => {
                // N:姓;名;中间名;前缀;后缀 → 中文习惯「姓名」，英文「名 姓」
                let f: Vec<String> = value.split(';').map(vcard_unescape).collect();
                let (family, given) = (f.first().cloned().unwrap_or_default(), f.get(1).cloned().unwrap_or_default());
                let cjk = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
                n = if cjk(&family) || cjk(&given) { format!("{family}{given}") } else { format!("{given} {family}").trim().to_string() };
            }
            "EMAIL" => {
                let e = vcard_unescape(value).trim_start_matches("mailto:").to_lowercase();
                if e.contains('@') && !e.contains(char::is_whitespace) {
                    emails.push(e);
                }
            }
            "KIND" | "X-ADDRESSBOOKSERVER-KIND" if value.trim().eq_ignore_ascii_case("group") => group = true,
            "END" => {
                if !group {
                    let label = if !fn_.is_empty() { fn_.clone() } else { n.clone() };
                    for e in emails.drain(..) {
                        // 名字就是邮箱本身（或邮箱 @ 前那段）时不当名字用
                        let local = e.split('@').next().unwrap_or("");
                        let nm = Some(label.clone()).filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case(&e) && !l.eq_ignore_ascii_case(local));
                        out.push(Address { email: e, name: nm });
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_qq_style_vcard() {
        let t = "BEGIN:VCARD\r\nVERSION:3.0\r\nitem0.BDAY;VALUE=text:\r\nitem0.X-ABLabel:生日\r\nitem1.EMAIL;TYPE=pref:Wang@Example.com\r\nitem1.X-ABLabel:其他\r\nADR;TYPE=HOME:;;;;;;\r\nFN:王小明\r\nN:;王小明;;;\r\nUID:1\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:3.0\r\nN:Smith;John;;;\r\nEMAIL:john@a.com\r\nEMAIL;TYPE=work:john@b.com\r\nEND:VCARD\r\nBEGIN:VCARD\r\nKIND:group\r\nFN:同事\r\nEMAIL:g@x.com\r\nEND:VCARD\r\n";
        let v = parse_vcard(t);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0], Address { email: "wang@example.com".into(), name: Some("王小明".into()) });
        assert_eq!(v[1].name.as_deref(), Some("John Smith"));
        assert_eq!(v[2].email, "john@b.com");
    }

    #[test]
    fn folded_lines_and_no_name() {
        let t = "BEGIN:VCARD\nFN:a@b.com\nEMAIL:a@b.c\n om\nEND:VCARD\nBEGIN:VCARD\nFN:172122258\nEMAIL:172122258@qq.com\nEND:VCARD\n";
        let v = parse_vcard(t);
        assert_eq!(v, vec![Address { email: "a@b.com".into(), name: None }, Address { email: "172122258@qq.com".into(), name: None }]);
    }

    #[test]
    fn xml_helpers() {
        let x = r#"<A:multistatus xmlns:A="DAV:"><A:response><A:href>/card/addressbook/</A:href><A:propstat><A:prop><d:resourcetype><A:collection /><c:addressbook /> </d:resourcetype></A:prop></A:propstat></A:response><A:response><A:href>/card/x/</A:href><A:propstat><A:prop><d:resourcetype><A:collection/></d:resourcetype></A:prop></A:propstat></A:response></A:multistatus>"#;
        let rs = elements(x, "response");
        assert_eq!(rs.len(), 2);
        assert_eq!(elements(rs[0], "addressbook").len(), 1);
        assert_eq!(elements(rs[1], "addressbook").len(), 0);
        assert_eq!(elements(rs[0], "href"), vec!["/card/addressbook/"]);
        assert_eq!(xml_unescape("BEGIN:VCARD&#x0D;&#x0A;FN:a &amp; b&#13;"), "BEGIN:VCARD\r\nFN:a & b\r");
        let p = r#"<d:multistatus><d:response><d:propstat><d:prop><d:current-user-principal><d:href>/card/a%40b.com</d:href></d:current-user-principal></d:prop></d:propstat></d:response></d:multistatus>"#;
        assert_eq!(first_href_in(p, "current-user-principal").as_deref(), Some("/card/a%40b.com"));
    }

    #[test]
    fn dav_hosts() {
        assert_eq!(dav_base_for_imap("imap.exmail.qq.com"), Some("https://dav.exmail.qq.com/"));
        assert_eq!(dav_base_for_imap("IMAP.QQ.COM"), Some("https://dav.qq.com/"));
        assert_eq!(dav_base_for_imap("imap.163.com"), None);
    }
}
