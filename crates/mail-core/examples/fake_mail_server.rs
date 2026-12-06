//! 本地演示 / 界面测试用的假邮件服务器（明文 IMAP + SMTP，跑在 127.0.0.1 固定端口），
//! 并在独立的测试数据目录里预置好两个连着它的账号。真实邮箱、钥匙串一概不碰。
//!
//! 用法：
//!   cargo run -p mail-core --example fake_mail_server -- [数据目录]
//!   # 默认数据目录：~/Library/Application Support/100mail-uitest
//! 然后用这个目录启动百邮（密码存在目录里的 secrets.json，不进钥匙串）：
//!   P2A_DATA_DIR="$HOME/Library/Application Support/100mail-uitest" open /Applications/100mail.app
//!
//! 服务器一直运行到 Ctrl+C；数据在内存里，重启后恢复成预置内容（数据目录里的本地缓存会按服务器重新同步）。
#![allow(dead_code, unused_imports)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use mail_core::cli_support::FileSecrets;
use mail_core::engine::{Engine, Event, EventSink};
use mail_core::model::*;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

const GOOD_TOKEN: &str = "ya29.good-token";
fn xoauth2_expected() -> String {
    format!("user={USER}\x01auth=Bearer {GOOD_TOKEN}\x01\x01")
}

include!("../tests/support/fake_mail.rs");

/// 第一个账号（USER / PASS 来自 fake_mail.rs）的端口；第二个账号用 +1。
const IMAP_PORT: u16 = 31430;
const SMTP_PORT: u16 = 31587;
const USER2: &str = "second@example.org";

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _e: Event) {}
}

/// 一封邮件的原文。`ago_min` 分钟前收到；`reply_to` 给出被回复邮件的 Message-ID 时组成会话。
fn mail(from: &str, to: &str, subject: &str, body: &str, id: &str, ago_min: i64, reply_to: Option<&str>) -> (String, String) {
    let at = chrono::Local::now() - chrono::Duration::minutes(ago_min);
    let date = at.to_rfc2822();
    let idate = at.format("%d-%b-%Y %H:%M:%S %z").to_string();
    let threading = reply_to.map(|r| format!("In-Reply-To: <{r}>\r\nReferences: <{r}>\r\n")).unwrap_or_default();
    let raw = format!(
        "From: {from}\r\nTo: {to}\r\nSubject: =?UTF-8?B?{}?=\r\nDate: {date}\r\nMessage-ID: <{id}>\r\n{threading}MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body}\r\n",
        base64::engine::general_purpose::STANDARD.encode(subject)
    );
    (raw, idate)
}

fn seed_primary(f: &Fake) {
    let me = format!("测试账号 <{USER}>");
    let inbox: &[(&str, &str, &str, &str, i64, Option<&str>, bool)] = &[
        ("张磊 <zhanglei@bytecraft.cn>", "接口文档 v2 鉴权字段", "你好，鉴权字段我这边改好了，还差一个回调地址，麻烦确认一下。", "a1@bytecraft.cn", 8, None, false),
        ("Ada Chen <ada@northwind.io>", "合作方案补充说明", "关于分成比例我想再确认两个数字，方便的话今天回复我。", "a2@northwind.io", 25, None, false),
        ("GitHub <notifications@github.com>", "[jeecgboot/qiaoqiaoyun] 应用创建权限 (Issue #40)", "新的评论：这个问题在 3.8 里修复了吗？", "a3@github.com", 47, None, false),
        ("李芳 <lifang@bytecraft.cn>", "报销单已审批", "你提交的 11 月差旅报销已经审批通过。", "a4@bytecraft.cn", 90, None, true),
        ("Lin Zhao <lin.zhao@northwind.io>", "Launch checklist owners", "Here's my proposal for owners: design — Ada, backend — Lin.", "a5@northwind.io", 150, None, true),
        ("阿里云 <noreply@service.aliyun.com>", "您的云服务器即将到期", "实例 i-bp1xxxx 将于 7 天后到期，请及时续费。", "a6@aliyun.com", 300, None, true),
        ("Sophie Laurent <sophie@atelier-lu.fr>", "Portfolio review slot — Dec 9?", "Would Dec 9 at 4pm work for the review?", "a7@atelier-lu.fr", 1500, None, true),
        ("张磊 <zhanglei@bytecraft.cn>", "Re: 接口文档 v2 鉴权字段", "回调地址用 https://api.example.com/cb 就行。", "a8@bytecraft.cn", 3, Some("a1@bytecraft.cn"), false),
        ("Linear <notifications@linear.app>", "Weekly digest", "12 issues closed this week.", "a9@linear.app", 3000, None, true),
        ("王强 <wangqiang@jeecg.org>", "下周例会改到周三", "大家注意，下周例会改到周三上午十点。", "a10@jeecg.org", 4500, None, true),
    ];
    for (from, subj, body, id, ago, reply, seen) in inbox {
        let (raw, idate) = mail(from, &me, subj, body, id, *ago, *reply);
        let flags: &[&str] = if *seen { &["\\Seen"] } else { &[] };
        f.add_at("INBOX", &raw, flags, &idate);
    }
    let sent: &[(&str, &str, &str, &str, i64, Option<&str>)] = &[
        ("张磊 <zhanglei@bytecraft.cn>", "Re: 接口文档 v2 鉴权字段", "收到，我今天下午看一下。", "s1@example.com", 6, Some("a1@bytecraft.cn")),
        ("Ada Chen <ada@northwind.io>", "合作方案初稿", "初稿见附件说明，欢迎提意见。", "s2@example.com", 2000, None),
    ];
    for (to, subj, body, id, ago, reply) in sent {
        let (raw, idate) = mail(&me, to, subj, body, id, *ago, *reply);
        f.add_at("Sent Messages", &raw, &["\\Seen"], &idate);
    }
    // 服务器上已有的草稿（其它客户端存的）：一封有收件人，一封什么都没填
    let (raw, idate) = mail(&me, "Lin Zhao <lin.zhao@northwind.io>", "Re: Launch checklist owners", "Agree, one more owner for QA?", "d1@example.com", 30, Some("a5@northwind.io"));
    f.add_at("Drafts", &raw, &["\\Seen", "\\Draft"], &idate);
    let (raw, idate) = mail(&me, "", "", "还没想好写什么", "d2@example.com", 12, None);
    f.add_at("Drafts", &raw, &["\\Seen", "\\Draft"], &idate);
}

fn seed_second(f: &Fake) {
    let me = format!("第二账号 <{USER2}>");
    for (i, (from, subj, body)) in [
        ("财务部 <finance@example.org>", "12 月预算表", "请在周五前填好部门预算。"),
        ("HR <hr@example.org>", "年终体检预约", "体检预约通道已开放。"),
    ]
    .iter()
    .enumerate()
    {
        let (raw, idate) = mail(from, &me, subj, body, &format!("b{i}@example.org"), 60 * (i as i64 + 1), None);
        f.add_at("INBOX", &raw, &[], &idate);
    }
}

#[tokio::main]
async fn main() {
    let dir = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var("HOME").expect("HOME")).join("Library/Application Support/100mail-uitest")
    });

    let f1 = Fake::start_on(IMAP_PORT, SMTP_PORT).await;
    seed_primary(&f1);
    let f2 = Fake::start_on(IMAP_PORT + 1, SMTP_PORT + 1).await;
    f2.state.lock().unwrap().user = USER2.into();
    seed_second(&f2);

    // 预置账号：只在测试数据目录里没有账号时添加（密码写进目录里的 secrets.json）
    let secrets = Arc::new(FileSecrets::open(&dir.join("secrets.json")).expect("secrets.json"));
    let engine = Engine::open(&dir, secrets, Arc::new(NoopSink)).expect("打开测试数据目录");
    if engine.list_accounts().expect("账号列表").is_empty() {
        for (fake, email, name) in [(&f1, USER, "测试账号"), (&f2, USER2, "第二账号")] {
            let new = NewAccount {
                email: email.into(),
                display_name: name.into(),
                username: email.into(),
                imap: fake.account(true),
                smtp: fake.account(false),
            };
            engine.add_account(new, PASS.into()).await.expect("添加测试账号");
        }
        println!("已在测试数据目录预置 2 个账号");
    }
    drop(engine);

    println!("假邮件服务器已就绪：IMAP 127.0.0.1:{IMAP_PORT}/{}，SMTP 127.0.0.1:{SMTP_PORT}/{}", IMAP_PORT + 1, SMTP_PORT + 1);
    println!("测试数据目录：{}", dir.display());
    println!("启动百邮：P2A_DATA_DIR=\"{}\" open /Applications/100mail.app", dir.display());
    // 每 10 秒报告一次 SMTP 收到的邮件数，便于测试脚本确认「发送」真的发出去了
    let mut last = 0;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let n = f1.sent().len() + f2.sent().len();
        if n != last {
            println!("SMTP 已收到 {n} 封");
            last = n;
        }
    }
}
