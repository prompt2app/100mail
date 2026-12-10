//! 一次性诊断：用本机保存的账号授权码试 CardDAV（读服务器通讯录）。只读：只发 PROPFIND / REPORT。
//! 用法：`cargo run -p mail-core --example probe_carddav --features vault-store -- you@example.com [基础地址...]`
//! 输出里不含密码；原始响应写到 /tmp/probe_carddav/ 方便查看。

use std::env;
use std::time::Duration;

use base64::Engine;
use mail_core::store::Store;

fn client() -> reqwest::Client {
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = tokio_rustls::rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

async fn dav(http: &reqwest::Client, auth: &str, method: &str, url: &str, depth: &str, body: &str, tag: &str) -> (u16, String, String) {
    let resp = http
        .request(reqwest::Method::from_bytes(method.as_bytes()).unwrap(), url)
        .header("Authorization", auth)
        .header("Depth", depth)
        .header("Content-Type", "application/xml; charset=utf-8")
        .body(body.to_string())
        .send()
        .await;
    match resp {
        Ok(r) => {
            let code = r.status().as_u16();
            let loc = r.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            let text = r.text().await.unwrap_or_default();
            let _ = std::fs::create_dir_all("/tmp/probe_carddav");
            let _ = std::fs::write(format!("/tmp/probe_carddav/{tag}.xml"), &text);
            println!("{method} {url} depth={depth} -> {code} {loc} ({} bytes) → /tmp/probe_carddav/{tag}.xml", text.len());
            (code, loc, text)
        }
        Err(e) => {
            println!("{method} {url} -> 网络错误：{e}");
            (0, String::new(), String::new())
        }
    }
}

fn hrefs_in(xml: &str, prop: &str) -> Vec<String> {
    // 粗略：找 <...prop> 之后的第一个 <...href>...</...href>
    let mut out = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find(prop) {
        rest = &rest[i + prop.len()..];
        if let Some(h) = rest.find("href>") {
            let s = &rest[h + 5..];
            if let Some(e) = s.find('<') {
                out.push(s[..e].trim().to_string());
            }
        }
    }
    out
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let email = args.first().ok_or("用法：probe_carddav <邮箱> [基础地址...]")?.clone();
    let home = env::var("HOME")?;
    let store = Store::open(&format!("{home}/Library/Application Support/com.prompt2app.100mail/mail.db"))?;
    let acc = store.list_accounts()?.into_iter().find(|a| a.email == email).ok_or("本地没有这个账号")?;
    let vault_json = mail_core::vault_store::read("com.prompt2app.100mail", "__vault__").map_err(|e| format!("读取钥匙串失败：{e}"))?.ok_or("钥匙串里没有保险库")?;
    let vault: serde_json::Value = serde_json::from_str(&vault_json)?;
    let pw = vault.get(&format!("pw:{}", acc.id)).and_then(|v| v.as_str()).ok_or("没有授权码")?.to_string();
    let auth = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", acc.username, pw)));
    println!("账号 {}（用户名 {}）", acc.email, acc.username);

    let http = client();
    let bases: Vec<String> = if args.len() > 1 { args[1..].to_vec() } else { vec!["https://dav.exmail.qq.com/".into()] };
    let principal_q = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:current-user-principal/></d:prop></d:propfind>"#;
    let home_q = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav"><d:prop><c:addressbook-home-set/></d:prop></d:propfind>"#;
    let list_q = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav"><d:prop><d:resourcetype/><d:displayname/><d:getctag xmlns:d="http://calendarserver.org/ns/"/></d:prop></d:propfind>"#;
    let report_q = r#"<?xml version="1.0"?><c:addressbook-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav"><d:prop><d:getetag/><c:address-data/></d:prop></c:addressbook-query>"#;

    if env::var("FETCH").is_ok() {
        for base in &bases {
            match mail_core::carddav::fetch_contacts(base, &acc.username, &pw).await {
                Ok(v) => println!("fetch_contacts {base}：{} 个邮箱，有名字的 {} 个", v.len(), v.iter().filter(|a| a.name.is_some()).count()),
                Err(e) => println!("fetch_contacts {base} 失败：{e}"),
            }
        }
        return Ok(());
    }
    for (bi, base) in bases.iter().enumerate() {
        println!("\n===== {base}");
        let mut url = base.clone();
        let (code, loc, _) = dav(&http, &auth, "PROPFIND", &format!("{base}.well-known/carddav"), "0", principal_q, &format!("{bi}-wellknown")).await;
        if (300..400).contains(&code) && !loc.is_empty() {
            url = reqwest::Url::parse(base)?.join(&loc)?.to_string();
        }
        let (_, _, p) = dav(&http, &auth, "PROPFIND", &url, "0", principal_q, &format!("{bi}-principal")).await;
        let Some(principal) = hrefs_in(&p, "current-user-principal").into_iter().next() else { continue };
        let purl = reqwest::Url::parse(&url)?.join(&principal)?.to_string();
        println!("principal = {principal}");
        let (_, _, h) = dav(&http, &auth, "PROPFIND", &purl, "0", home_q, &format!("{bi}-home")).await;
        let Some(home_set) = hrefs_in(&h, "addressbook-home-set").into_iter().next() else { continue };
        let hurl = reqwest::Url::parse(&purl)?.join(&home_set)?.to_string();
        println!("addressbook-home-set = {home_set}");
        let (_, _, l) = dav(&http, &auth, "PROPFIND", &hurl, "1", list_q, &format!("{bi}-books")).await;
        // 每个 <response> 里有 addressbook 资源类型的就是通讯录
        for resp in l.split("response>").filter(|s| s.contains("addressbook")) {
            let Some(href) = hrefs_in(&format!("x{resp}"), "x").into_iter().next() else { continue };
            let burl = reqwest::Url::parse(&hurl)?.join(&href)?.to_string();
            let (_, _, r) = dav(&http, &auth, "REPORT", &burl, "1", report_q, &format!("{bi}-report-{}", href.replace('/', "_"))).await;
            let n = r.matches("BEGIN:VCARD").count();
            let groups = r.matches("X-ADDRESSBOOKSERVER-KIND:group").count() + r.matches("KIND:group").count();
            println!("通讯录 {href}：{n} 张名片（其中分组 {groups} 个）");
            // 不支持 addressbook-query 时：PROPFIND 列出名片，再 addressbook-multiget 批量取
            let etag_q = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:getetag/><d:getcontenttype/></d:prop></d:propfind>"#;
            let (_, _, ls) = dav(&http, &auth, "PROPFIND", &burl, "1", etag_q, &format!("{bi}-list")).await;
            let cards: Vec<String> = ls
                .split("href>")
                .filter_map(|s| s.split('<').next())
                .map(|s| s.trim().to_string())
                .filter(|s| s.len() > href.len() && s.starts_with(href.as_str()))
                .collect();
            println!("PROPFIND 列出 {} 个名片地址，例：{:?}", cards.len(), cards.iter().take(2).collect::<Vec<_>>());
            if !cards.is_empty() {
                let hs: String = cards.iter().take(20).map(|h| format!("<d:href>{h}</d:href>")).collect();
                let mg = format!(r#"<?xml version="1.0"?><c:addressbook-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav"><d:prop><d:getetag/><c:address-data/></d:prop>{hs}</c:addressbook-multiget>"#);
                let (_, _, m) = dav(&http, &auth, "REPORT", &burl, "1", &mg, &format!("{bi}-multiget")).await;
                println!("multiget 前 20 个：取回 {} 张名片", m.matches("BEGIN:VCARD").count());
                let g = format!("{}{}", reqwest::Url::parse(&burl)?.origin().ascii_serialization(), cards[0]);
                let (_, _, one) = dav(&http, &auth, "GET", &g, "0", "", &format!("{bi}-get1")).await;
                println!("GET 单张：{}", if one.contains("BEGIN:VCARD") { "是 vCard" } else { "不是 vCard" });
            }
        }
    }
    Ok(())
}
