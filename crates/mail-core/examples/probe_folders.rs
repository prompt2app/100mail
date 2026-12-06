//! 一次性诊断：用本机保存的账号凭据连 QQ IMAP，打印 LIST 结果，并逐个 SELECT 候选归档文件夹。
//!
//! 只读：不 CREATE、不 MOVE、不删除。用法：
//! `cargo run -p mail-core --example probe_folders --features vault-store -- you@qq.com`
//!
//! 输出里不含密码。

use std::env;

use mail_core::imap::{encode_mailbox_name, ImapConn};
use mail_core::oauth::Credential;
use mail_core::store::Store;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let email = env::args().nth(1).ok_or("用法：probe_folders <本机已添加的邮箱地址>")?;
    let home = env::var("HOME")?;
    let db = format!("{home}/Library/Application Support/com.prompt2app.100mail/mail.db");
    let store = Store::open(&db)?;
    let accounts = store.list_accounts()?;
    let acc = accounts
        .iter()
        .find(|a| a.email == email)
        .ok_or_else(|| format!("本地数据库里没有账号 {email}"))?;
    println!("账号：{} ({})", acc.email, acc.id);

    let vault_json = mail_core::vault_store::read("com.prompt2app.100mail", "__vault__")
        .map_err(|e| format!("读取钥匙串失败：{e}"))?
        .ok_or("钥匙串里没有保险库")?;
    let vault: serde_json::Value = serde_json::from_str(&vault_json)?;
    let pw = vault
        .get(&format!("pw:{}", acc.id))
        .and_then(|v| v.as_str())
        .ok_or("保险库里没有这个账号的授权码")?
        .to_string();
    let cred = Credential::Password(pw);

    let mut conn = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
    println!("\n== LIST \"\" \"*\" ==");
    let folders = conn.list_folders().await?;
    for f in &folders {
        println!(
            "path={:?} name={:?} role={:?} selectable={} attrs={:?}",
            f.path, f.name, f.role, f.selectable, f.attributes
        );
    }

    let other_raw = encode_mailbox_name("其他文件夹");
    for (label, reference, pattern) in [
        ("LIST \"\" \"%\"", "", "%"),
        ("LIST 其他文件夹 \"%\"", other_raw.as_str(), "%"),
        ("LIST 其他文件夹 \"*\"", other_raw.as_str(), "*"),
        ("LIST \"\" \"其他文件夹/*\"", "", "&UXZO1mWHTvZZOQ-/*"),
        ("LIST \"\" \"其他文件夹/%\"（UTF-8 原文）", "", "其他文件夹/%"),
        ("LIST \"\" \"其他文件夹/*\"（UTF-8 原文）", "", "其他文件夹/*"),
    ] {
        println!("\n== {label} ==");
        match conn.list_folders_pattern(reference, pattern).await {
            Ok(v) => {
                for f in &v {
                    println!("path={:?} attrs={:?}", f.path, f.attributes);
                }
                println!("（{} 个）", v.len());
            }
            Err(e) => println!("FAIL {e}"),
        }
    }
    println!("\n== LSUB \"\" \"*\" ==");
    match conn.lsub_folders("", "*").await {
        Ok(v) => {
            for f in &v {
                println!("path={:?} attrs={:?}", f.path, f.attributes);
            }
            println!("（{} 个）", v.len());
        }
        Err(e) => println!("FAIL {e}"),
    }

    let enc = encode_mailbox_name;
    let other = enc("其他文件夹");
    let names = [
        format!("{other}/{}", enc("已归档")),
        enc("已归档"),
        format!("{other}/{}", enc("归档")),
        enc("归档"),
        format!("{other}/Archive"),
        "Archive".to_string(),
        format!("{other}/Archived"),
        "Archived".to_string(),
        format!("{other}/{}", enc("100mail归档")),
        "100mail&X1JoYw-".to_string(),
        format!("{other}/100mail&X1JoYw-"),
        // 有的客户端直接发 UTF-8 原文，QQ 也可能认
        "其他文件夹/已归档".to_string(),
        "其他文件夹/归档".to_string(),
        "其他文件夹/Archive".to_string(),
        "已归档".to_string(),
        "归档".to_string(),
    ];

    println!("\n== SELECT 候选 ==");
    for p in &names {
        match conn.select(p).await {
            Ok(info) => println!("OK   {p:?}  exists={} uidvalidity={}", info.exists, info.uidvalidity),
            Err(e) => println!("FAIL {p:?}  {e}"),
        }
    }
    // PROBE_CREATE=1：在「其他文件夹」下 CREATE 一个测试文件夹，断开重连后再 SELECT，
    // 看这种建法是否真的持久、能跨连接使用（决定了 QQ 关闭「收取我的文件夹」时还有没有办法）。
    if env::var("PROBE_CREATE").as_deref() == Ok("1") {
        let nested = format!("{other}/{}", enc("100mail测试"));
        println!("\n== PROBE_CREATE: CREATE {nested:?} ==");
        match conn.create(&nested).await {
            Ok(()) => println!("CREATE OK"),
            Err(e) => println!("CREATE FAIL {e}"),
        }
        conn.logout().await;
        let mut conn2 = ImapConn::connect_auth(&acc.imap, &acc.username, &cred).await?;
        println!("== 重连后 LIST ==");
        for f in conn2.list_folders().await? {
            println!("path={:?}", f.path);
        }
        println!("== 重连后 SELECT ==");
        for p in [nested.clone(), format!("{other}/{}", enc("归档")), format!("{other}/{}", enc("100mail归档"))] {
            match conn2.select(&p).await {
                Ok(info) => println!("OK   {p:?} exists={}", info.exists),
                Err(e) => println!("FAIL {p:?}  {e}"),
            }
        }
        conn2.logout().await;
    } else {
        conn.logout().await;
    }
    Ok(())
}
