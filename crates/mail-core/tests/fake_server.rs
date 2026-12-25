//! 集成测试：内存假 IMAP / SMTP 服务器（明文 TCP，仅实现引擎用到的命令子集）+ 端到端用例。
//! 运行：`cargo test -p mail-core`

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mail_core::engine::{Engine, Event, EventSink, Secrets};
use mail_core::model::*;
use mail_core::store::Store;
use mail_core::{mime, providers, sanitize};
use base64::Engine as _;
use mail_core::oauth::{pkce_challenge, Credential, OAuthClient};
use mail_core::model::{AuthType, BlockAction, BlockScope, OAuthStage, UiScale};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// 假 Gmail 的 XOAUTH2 访问令牌；假 IMAP/SMTP 只接受它。
const GOOD_TOKEN: &str = "ya29.good-token";
/// 假 Google 接受的授权码。
const GOOGLE_CODE: &str = "test-auth-code";

fn xoauth2_expected() -> String {
    format!("user={USER}\x01auth=Bearer {GOOD_TOKEN}\x01\x01")
}

// ---------------------------------------------------------------- 假服务器

include!("support/fake_mail.rs");

// ---------------------------------------------------------------- 引擎辅助

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>, Mutex<HashMap<String, String>>);
impl Secrets for MemSecrets {
    fn get(&self, id: &str) -> mail_core::Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(id).cloned())
    }
    fn set(&self, id: &str, pw: &str) -> mail_core::Result<()> {
        self.0.lock().unwrap().insert(id.into(), pw.into());
        Ok(())
    }
    fn delete(&self, id: &str) -> mail_core::Result<()> {
        self.0.lock().unwrap().remove(id);
        Ok(())
    }
    fn get_refresh_token(&self, id: &str) -> mail_core::Result<Option<String>> {
        Ok(self.1.lock().unwrap().get(id).cloned())
    }
    fn set_refresh_token(&self, id: &str, token: &str) -> mail_core::Result<()> {
        self.1.lock().unwrap().insert(id.into(), token.into());
        Ok(())
    }
    fn delete_refresh_token(&self, id: &str) -> mail_core::Result<()> {
        self.1.lock().unwrap().remove(id);
        Ok(())
    }
}

#[derive(Default)]
struct Collect(Mutex<Vec<Event>>);
impl EventSink for Collect {
    fn emit(&self, e: Event) {
        self.0.lock().unwrap().push(e);
    }
}

struct Harness {
    fake: Fake,
    engine: Arc<Engine>,
    events: Arc<Collect>,
    account: Account,
    _dir: tempfile::TempDir,
}

async fn setup() -> Harness {
    let fake = Fake::start().await;
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(Collect::default());
    let engine = Engine::with_store(
        Store::open_in_memory().unwrap(),
        dir.path().join("attachments"),
        Arc::new(MemSecrets::default()),
        events.clone(),
    )
    .unwrap();
    let new = NewAccount {
        email: USER.into(),
        display_name: "测试".into(),
        username: USER.into(),
        imap: fake.account(true),
        smtp: fake.account(false),
    };
    let account = engine.add_account(new, PASS.into()).await.expect("添加账号");
    Harness { fake, engine, events, account, _dir: dir }
}

async fn wait_until<F: FnMut() -> bool>(mut f: F, secs: u64) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

fn msg_raw(subject: &str, from: &str, extra_headers: &str, body: &str) -> String {
    // 额外头里若已带 Date 则不再加默认 Date（避免重复头）
    let date = if extra_headers.contains("Date:") { String::new() } else { "Date: Mon, 01 Jun 2026 10:00:00 +0800\r\n".to_string() };
    format!(
        "From: {from}\r\nTo: tester@example.com\r\nSubject: {subject}\r\n{date}{extra_headers}Content-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
}

fn inbox_query(threaded: bool) -> ListQuery {
    ListQuery { mailbox: MailboxRef::Role { role: FolderRole::Inbox, account_id: None }, search: None, unread_only: false, offset: 0, limit: 100, threaded }
}

fn folder_id(acc: &Account, path: &str) -> String {
    format!("{}:{}", acc.id, path)
}

fn inbox_ids(h: &Harness) -> Vec<MessageSummary> {
    h.engine.list_messages(&inbox_query(false)).unwrap().items
}

// ---------------------------------------------------------------- 用例

#[test]
fn provider_detection() {
    assert_eq!(providers::detect_provider("me@qq.com").unwrap().imap.host, "imap.qq.com");
    assert_eq!(providers::detect_provider("me@163.com").unwrap().smtp.port, 465);
    assert_eq!(providers::detect_provider("me@exmail.qq.com").unwrap().id, "exmail");
    assert_eq!(providers::detect_provider("me@qiye.aliyun.com").unwrap().id, "aliyun-qiye");
    assert_eq!(providers::detect_provider("me@gmail.com").unwrap().id, "gmail");
    assert_eq!(providers::detect_provider("me@outlook.com").unwrap().smtp.port, 587);
    assert_eq!(providers::detect_provider("me@icloud.com").unwrap().id, "icloud");
    assert_eq!(providers::detect_provider("me@yahoo.com").unwrap().id, "yahoo");
    assert_eq!(providers::detect_provider("me@foxmail.com").unwrap().id, "foxmail");
    assert_eq!(providers::detect_provider("me@sina.com").unwrap().id, "sina");
    assert!(providers::detect_provider("me@corp.example").is_none());
    assert!(providers::list_providers().iter().all(|p| !p.auth_hint.is_empty()));
    assert!(providers::needs_imap_id("imap.163.com"));
}

#[test]
fn html_sanitize_blocks_scripts_handlers_and_remote_images() {
    let raw = r#"<html><body><h1 onmouseover="x()">标题</h1><script>steal()</script>
      <img src="https://tracker.example/p.gif"><img src="cid:logo">
      <form action="http://evil"><input></form><iframe src="x"></iframe>
      <a href="javascript:bad()">点我</a></body></html>"#;
    let mut cids = HashMap::new();
    cids.insert("logo".to_string(), "data:image/png;base64,iVBORw0KGgo=".to_string());
    let s = sanitize::sanitize_html(raw, &cids, false);
    for bad in ["<script", "onmouseover", "tracker.example", "<form", "<iframe", "javascript:"] {
        assert!(!s.html.contains(bad), "残留 {bad}: {}", s.html);
    }
    assert!(s.html.contains("标题"));
    assert!(s.html.contains("data:image/png;base64,iVBORw0KGgo="));
    assert!(s.has_remote_images);
    assert!(sanitize::sanitize_html(raw, &cids, true).html.contains("tracker.example"));
}

#[test]
fn chinese_encodings_and_rfc2047_subjects_parse() {
    use base64::Engine as _;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let subj = b64(&encoding_rs::GB18030.encode("项目进度周报").0);
    let from = b64(&encoding_rs::GBK.encode("张经理").0);
    let body = b64(&encoding_rs::GBK.encode("本周进度正常，请查收。").0);
    let raw = format!(
        "From: =?GB2312?B?{from}?= <zhang@example.com>\r\nTo: tester@example.com\r\nSubject: =?GB2312?B?{subj}?=\r\nMessage-ID: <a1@example.com>\r\nContent-Type: text/plain; charset=GBK\r\nContent-Transfer-Encoding: base64\r\n\r\n{body}\r\n"
    );
    let h = mime::parse_headers(raw.as_bytes());
    assert_eq!(h.subject, "项目进度周报");
    assert_eq!(h.from[0].name.as_deref(), Some("张经理"));
    let b = mime::parse_body(raw.as_bytes());
    assert!(b.text.unwrap().contains("本周进度正常"));
    // Big5 直接解码兜底
    let big5 = encoding_rs::BIG5.encode("會議").0.to_vec();
    assert_eq!(mime::decode_with_label(&big5, "big5").as_deref(), Some("會議"));
}

#[tokio::test(flavor = "multi_thread")]
async fn add_account_and_initial_sync() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("欢迎使用", "a@example.com", "Message-ID: <m1@x>\r\n", "第一封"), &[]);
    h.fake.add("INBOX", &msg_raw("已读通知", "b@example.com", "Message-ID: <m2@x>\r\n", "第二封"), &["\\Seen"]);
    h.fake.add("INBOX", &msg_raw("合同", "c@example.com", "Message-ID: <m3@x>\r\n", "第三封"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let items = inbox_ids(&h);
    assert_eq!(items.len(), 3);
    let folders = h.engine.list_folders(Some(&h.account.id)).unwrap();
    assert!(folders.iter().any(|f| f.role == FolderRole::Sent && f.path == "Sent Messages"));
    assert!(folders.iter().any(|f| f.role == FolderRole::Archive));
    assert_eq!(folders.iter().find(|f| f.role == FolderRole::Inbox).unwrap().unread, 2);
    let acc = h.engine.list_accounts().unwrap().pop().unwrap();
    assert_eq!(acc.status, AccountStatus::Ok);
    assert!(acc.last_sync_at.is_some());
    assert_eq!(h.engine.store().schema_version().unwrap(), 6);
    // 密码错误给出授权码提示
    let bad = NewAccount { email: USER.into(), display_name: String::new(), username: USER.into(), imap: h.fake.account(true), smtp: h.fake.account(false) };
    let err = h.engine.test_account(&bad, "wrong").await.unwrap_err().to_string();
    assert!(err.contains("授权码"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn incremental_sync_and_server_side_deletion() {
    let h = setup().await;
    let keep = h.fake.add("INBOX", &msg_raw("一", "a@example.com", "Message-ID: <i1@x>\r\n", "1"), &[]);
    let gone = h.fake.add("INBOX", &msg_raw("二", "a@example.com", "Message-ID: <i2@x>\r\n", "2"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(inbox_ids(&h).len(), 2);
    h.fake.add("INBOX", &msg_raw("三 新", "d@example.com", "Message-ID: <i3@x>\r\n", "3"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(inbox_ids(&h).len(), 3);
    // 其他客户端删除了一封
    h.fake.remove("INBOX", gone);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let items = inbox_ids(&h);
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|m| m.id != format!("{}|{}", folder_id(&h.account, "INBOX"), gone)));
    assert!(items.iter().any(|m| m.id == format!("{}|{}", folder_id(&h.account, "INBOX"), keep)));
}

#[tokio::test(flavor = "multi_thread")]
async fn flags_read_star_sync_both_ways() {
    let h = setup().await;
    let uid = h.fake.add("INBOX", &msg_raw("星标测试", "a@example.com", "Message-ID: <f1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    h.engine.set_seen(vec![id.clone()], true).unwrap();
    h.engine.set_flagged(vec![id.clone()], true).unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.flags("INBOX", uid).contains("\\Seen") && fake.flags("INBOX", uid).contains("\\Flagged"), 10).await, "服务器未同步标记");
    assert!(inbox_ids(&h).iter().find(|m| m.id == id).unwrap().flagged);
    // 另一客户端取消已读，本地同步后应变为未读
    h.fake.state.lock().unwrap().folders.get_mut("INBOX").unwrap().msgs[0].flags.remove("\\Seen");
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(!inbox_ids(&h).iter().find(|m| m.id == id).unwrap().seen);
    // 标记已读后，统一收件箱「未读」过滤
    let unread = h.engine.list_messages(&ListQuery { unread_only: true, ..inbox_query(false) }).unwrap();
    assert_eq!(unread.total, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_keeps_local_flags_while_store_is_pending() {
    let h = setup().await;
    let uid = h.fake.add("INBOX", &msg_raw("排队中", "a@example.com", "Message-ID: <p1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    h.fake.state.lock().unwrap().store_delay_ms = 2000;
    h.engine.set_seen(vec![id.clone()], true).unwrap();
    // 服务器还没收到标记时同步：本地不能退回未读
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(!h.fake.flags("INBOX", uid).contains("\\Seen"), "用例前提：标记应仍在排队");
    assert!(inbox_ids(&h)[0].seen, "同步把刚标的已读覆盖回未读了");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.flags("INBOX", uid).contains("\\Seen"), 10).await);
    // 提交完成后仍以服务器为准：别处改回未读能同步下来
    tokio::time::sleep(Duration::from_millis(500)).await;
    h.fake.state.lock().unwrap().folders.get_mut("INBOX").unwrap().msgs[0].flags.remove("\\Seen");
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(!inbox_ids(&h)[0].seen);
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_and_delete_move_messages() {
    let h = setup().await;
    let a = h.fake.add("INBOX", &msg_raw("归档我", "a@example.com", "Message-ID: <r1@x>\r\n", "x"), &[]);
    let t = h.fake.add("INBOX", &msg_raw("删除我", "a@example.com", "Message-ID: <r2@x>\r\n", "y"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let items = inbox_ids(&h);
    let id_of = |subj: &str| items.iter().find(|m| m.subject == subj).unwrap().id.clone();
    h.engine.archive(vec![id_of("归档我")]).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 1 && !fake.uids("INBOX").contains(&a), 10).await, "归档未到服务器");
    h.engine.trash(vec![id_of("删除我")]).unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Deleted Messages").len() == 1 && !fake.uids("INBOX").contains(&t), 10).await, "删除未移到废纸篓");
    // 本地立即生效
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(inbox_ids(&h).is_empty());
    // 在废纸篓里再删除 = 彻底删除
    let trash = h.engine.list_messages(&ListQuery {
        mailbox: MailboxRef::Folder { folder_id: folder_id(&h.account, "Deleted Messages") },
        search: None, unread_only: false, offset: 0, limit: 10, threaded: false,
    }).unwrap();
    h.engine.trash(vec![trash.items[0].id.clone()]).unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Deleted Messages").is_empty(), 10).await, "彻底删除失败");
}

#[tokio::test(flavor = "multi_thread")]
async fn send_undo_scheduled_and_append_to_sent() {
    let h = setup().await;
    h.engine.start();
    let draft = Draft {
        account_id: h.account.id.clone(),
        to: vec![Address { name: Some("收件人".into()), email: "to@example.com".into() }],
        subject: "测试发送".into(),
        html: "<p>你好，<b>世界</b></p>".into(),
        ..Default::default()
    };
    // 1. 显式设为 10 秒撤回窗口（默认已改为 0，见 round2 第 40 节）：撤回后不发出，返回草稿
    let mut st = h.engine.get_settings().unwrap();
    st.undo_send_seconds = 10;
    h.engine.set_settings(st).unwrap();
    let item = h.engine.send(draft.clone(), None).unwrap();
    assert_eq!(item.status, OutboxStatus::Pending);
    let back = h.engine.cancel_send(&item.id).unwrap();
    assert_eq!(back.subject, "测试发送");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(h.fake.sent().is_empty(), "撤回后不应发出");
    // 2. 立即发送：SMTP 收到，并 APPEND 到已发送
    h.engine.send(draft.clone(), Some(mail_core::now_ms())).unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| !fake.sent().is_empty(), 15).await, "未通过 SMTP 发出");
    let (rcpts, data) = h.fake.sent()[0].clone();
    assert!(rcpts.iter().any(|r| r == "to@example.com"));
    assert!(String::from_utf8_lossy(&data).contains("Subject: 测试发送") || String::from_utf8_lossy(&data).contains("Subject:"));
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Sent Messages").len() == 1, 10).await, "未 APPEND 到已发送");
    let sent_uid = h.fake.uids("Sent Messages")[0];
    assert!(h.fake.flags("Sent Messages", sent_uid).contains("\\Seen"), "已发送副本应带 \\Seen");
    // 3. 定时发送：未到时间不发，到时间才发
    let later = mail_core::now_ms() + 2500;
    h.engine.send(draft, Some(later)).unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(h.fake.sent().len(), 1, "定时邮件提前发出了");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.sent().len() == 2, 12).await, "定时邮件没有按时发出");
    assert!(h.engine.list_outbox().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn send_from_163_does_not_append_a_duplicate_sent_copy() {
    let h = setup().await;
    // 163 邮箱：服务器自己会把 SMTP 发出的邮件存进「已发送」，客户端不能再 APPEND
    let new = NewAccount {
        email: "tester@163.com".into(),
        display_name: "163".into(),
        username: USER.into(),
        imap: h.fake.account(true),
        smtp: h.fake.account(false),
    };
    let acc = h.engine.add_account(new, PASS.into()).await.expect("添加 163 账号");
    // 先同步出文件夹，否则 APPEND 会落到默认名 Sent，测不出重复
    h.engine.sync_account(&acc.id).await.unwrap();
    h.engine.start();
    let draft = Draft {
        account_id: acc.id.clone(),
        to: vec![Address { name: None, email: "to@example.com".into() }],
        subject: "163 发信".into(),
        html: "<p>x</p>".into(),
        ..Default::default()
    };
    h.engine.send(draft, Some(mail_core::now_ms())).unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| !fake.sent().is_empty(), 15).await, "未通过 SMTP 发出");
    // after_sent 在后台任务里执行，给它时间（错误地 APPEND 的话这里会出现一封）
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(fake.uids("Sent Messages").is_empty(), "163 服务器会自动保存已发送，客户端不应再 APPEND（否则出现两封一样的）");
}

#[tokio::test(flavor = "multi_thread")]
async fn sent_mail_shows_immediately_and_server_copy_replaces_placeholder() {
    let h = setup().await;
    // 163：服务器自己保存已发送副本（QQ/网易一样），而且保存是异步的——刚发完同步可能还看不到
    let new = NewAccount {
        email: "tester@163.com".into(),
        display_name: "163".into(),
        username: USER.into(),
        imap: h.fake.account(true),
        smtp: h.fake.account(false),
    };
    let acc = h.engine.add_account(new, PASS.into()).await.expect("添加 163 账号");
    h.engine.sync_account(&acc.id).await.unwrap(); // 先同步出「已发送」文件夹
    h.engine.start();
    let q = ListQuery {
        mailbox: MailboxRef::Role { role: FolderRole::Sent, account_id: Some(acc.id.clone()) },
        search: None,
        unread_only: false,
        offset: 0,
        limit: 10,
        threaded: false,
    };
    let draft = Draft {
        account_id: acc.id.clone(),
        to: vec![Address { name: Some("收件人".into()), email: "to@example.com".into() }],
        subject: "发完立刻可见".into(),
        html: "<p>立刻可见的正文</p>".into(),
        text: Some("立刻可见的正文".into()),
        ..Default::default()
    };
    h.engine.send(draft, Some(mail_core::now_ms())).unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| !fake.sent().is_empty(), 15).await, "未通过 SMTP 发出");
    // 服务器还没保存副本：本地占位已在「已发送」，而且能直接打开正文
    let engine = h.engine.clone();
    let qq = q.clone();
    assert!(
        wait_until(|| engine.list_messages(&qq).map(|l| l.total == 1).unwrap_or(false), 5).await,
        "发完应该在「已发送」立刻看到，不用等服务器保存副本再同步"
    );
    let list = h.engine.list_messages(&q).unwrap();
    assert_eq!(list.items[0].subject, "发完立刻可见");
    let detail = h.engine.get_message(&list.items[0].id).await.unwrap();
    assert!(detail.html.unwrap_or_default().contains("立刻可见的正文"), "占位邮件应能直接打开正文");
    // 服务器副本还没保存的这段时间里同步：占位不能当成「服务器上已删除」被清掉
    h.engine.sync_account(&acc.id).await.unwrap();
    assert_eq!(h.engine.list_messages(&q).unwrap().total, 1, "服务器副本还没保存时，占位不能被同步清掉");
    // 服务器异步保存了副本：QQ 保存时会改写 Message-ID，占位仍要按主题 + 日期对上并被接替
    let raw = String::from_utf8(h.fake.sent()[0].1.clone()).unwrap().replace("@100mail.local>", "@qq-rewritten>");
    assert!(!raw.contains("@100mail.local>"), "测试数据应模拟 QQ 改写 Message-ID");
    let uid = h.fake.add("Sent Messages", &raw, &["\\Seen"]);
    h.engine.sync_account(&acc.id).await.unwrap();
    let list = h.engine.list_messages(&q).unwrap();
    assert_eq!(list.total, 1, "服务器副本同步回来后只应有一条（占位被替换）");
    assert_eq!(list.items[0].id, format!("{}:Sent Messages|{uid}", acc.id), "留下的是服务器真实记录");
}

#[tokio::test(flavor = "multi_thread")]
async fn mark_all_read_marks_every_unread_in_view_and_syncs_to_server() {
    let h = setup().await;
    let u1 = h.fake.add("INBOX", &msg_raw("一", "a@example.com", "Message-ID: <m1@x>\r\n", "x"), &[]);
    let u2 = h.fake.add("INBOX", &msg_raw("二", "b@example.com", "Message-ID: <m2@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("三", "c@example.com", "Message-ID: <m3@x>\r\n", "x"), &["\\Seen"]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let inbox = MailboxRef::Role { role: FolderRole::Inbox, account_id: None };
    let n = h.engine.mark_all_read(inbox.clone(), None).unwrap();
    assert_eq!(n, 2, "只标记视图里的未读邮件");
    assert!(inbox_ids(&h).iter().all(|m| m.seen), "本地应立即全部已读");
    let fake = h.fake.clone();
    assert!(
        wait_until(|| fake.flags("INBOX", u1).contains("\\Seen") && fake.flags("INBOX", u2).contains("\\Seen"), 10).await,
        "服务器没有收到已读标记"
    );
    assert_eq!(h.engine.mark_all_read(inbox, None).unwrap(), 0, "没有未读时返回 0");
}

#[tokio::test(flavor = "multi_thread")]
async fn snooze_returns_to_inbox_unread() {
    let h = setup().await;
    let uid = h.fake.add("INBOX", &msg_raw("稍后看", "a@example.com", "Message-ID: <s1@x>\r\n", "x"), &["\\Seen"]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    let now = mail_core::now_ms();
    h.engine.snooze(vec![id.clone()], now + 3_600_000).unwrap();
    assert!(inbox_ids(&h).is_empty(), "稍后提醒期间不应在收件箱");
    let snoozed = h.engine.list_messages(&ListQuery { mailbox: MailboxRef::Snoozed, ..inbox_query(false) }).unwrap();
    assert_eq!(snoozed.total, 1);
    assert_eq!(h.engine.run_snooze_once(now).await, 0);
    assert_eq!(h.engine.run_snooze_once(now + 3_600_001).await, 1);
    let items = inbox_ids(&h);
    assert_eq!(items.len(), 1);
    assert!(!items[0].seen);
    let fake = h.fake.clone();
    assert!(wait_until(|| !fake.flags("INBOX", uid).contains("\\Seen"), 10).await, "服务器未标为未读");
}

#[tokio::test(flavor = "multi_thread")]
async fn threads_merge_replies_and_search_chinese() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("方案讨论", "a@example.com", "Message-ID: <t0@x>\r\nDate: Mon, 01 Jun 2026 09:00:00 +0800\r\n", "起始"), &[]);
    h.fake.add("INBOX", &msg_raw("Re: 方案讨论", "b@example.com", "Message-ID: <t1@x>\r\nDate: Mon, 01 Jun 2026 09:30:00 +0800\r\nIn-Reply-To: <t0@x>\r\nReferences: <t0@x>\r\n", "回复一"), &[]);
    h.fake.add("INBOX", &msg_raw("Re: Re: 方案讨论", "a@example.com", "Message-ID: <t2@x>\r\nIn-Reply-To: <t1@x>\r\nReferences: <t0@x> <t1@x>\r\n", "回复二"), &[]);
    h.fake.add("INBOX", &msg_raw("会议通知", "c@example.com", "Message-ID: <t9@x>\r\n", "明天开会"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let threaded = h.engine.list_messages(&inbox_query(true)).unwrap();
    assert_eq!(threaded.total, 2, "会话应归并为 2 条");
    let top = threaded.items.iter().find(|m| m.subject.contains("Re: Re")).unwrap();
    assert_eq!(top.thread_count, 3);
    let flat = h.engine.list_messages(&inbox_query(false)).unwrap();
    assert_eq!(flat.total, 4);
    // 中文搜索：两字走 LIKE，三字以上走 FTS trigram
    let s2 = h.engine.list_messages(&ListQuery { search: Some("会议".into()), ..inbox_query(false) }).unwrap();
    assert_eq!(s2.total, 1);
    let s3 = h.engine.list_messages(&ListQuery { search: Some("方案讨".into()), ..inbox_query(true) }).unwrap();
    assert_eq!(s3.total, 1);
    // 线程详情按时间正序
    let thread = h.engine.get_thread(&top.thread_id).await.unwrap();
    assert_eq!(thread.len(), 3);
    assert!(thread[0].summary.date <= thread[2].summary.date);
    assert!(thread[0].html.as_deref().unwrap_or("").contains("起始"));
}

/// 两个字的搜索词也要搜正文（LHZP-3564）：QQ 邮箱搜索「分栏」能找到升级日志，
/// 百邮以前只查标题和前 120 字摘要，正文里的词搜不到。
#[tokio::test(flavor = "multi_thread")]
async fn two_char_search_matches_body_after_download() {
    let h = setup().await;
    // 正文开头 180 多字与「分栏」无关，确保摘要（前 120 字）里没有它
    let body = format!("{}本次更新新增分栏功能：支持行分栏、列分栏和组内分栏。", "这是一封系统通知邮件，请勿直接回复。".repeat(10));
    h.fake.add("INBOX", &msg_raw("升级日志", "a@example.com", "Message-ID: <b1@x>\r\n", &body), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    // 正文还没下载：只按标题和摘要查，搜不到
    let q = || ListQuery { search: Some("分栏".into()), ..inbox_query(false) };
    assert_eq!(h.engine.list_messages(&q()).unwrap().total, 0);
    // 打开邮件后正文进 FTS，能按正文搜到
    let id = inbox_ids(&h)[0].id.clone();
    h.engine.get_message(&id).await.unwrap();
    assert_eq!(h.engine.list_messages(&q()).unwrap().total, 1);
}

/// 列表行的会话封数只算当前视图：废纸篓、草稿箱里的同会话邮件不能算进收件箱的「N 封」。
#[tokio::test(flavor = "multi_thread")]
async fn thread_count_ignores_messages_outside_the_view() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("账单", "a@example.com", "Message-ID: <c0@x>\r\n", "第一封"), &[]);
    h.fake.add(
        "INBOX",
        &msg_raw("Re: 账单", "b@example.com", "Message-ID: <c1@x>\r\nIn-Reply-To: <c0@x>\r\nReferences: <c0@x>\r\n", "回复"),
        &[],
    );
    // 同一会话在废纸篓和草稿箱里还有邮件（真实账号常见：删掉的回复、写了一半的草稿）
    h.fake.add(
        "Deleted Messages",
        &msg_raw("Re: 账单", "a@example.com", "Message-ID: <c2@x>\r\nIn-Reply-To: <c0@x>\r\nReferences: <c0@x>\r\n", "删掉的"),
        &[],
    );
    h.fake.add(
        "Drafts",
        &msg_raw("Re: 账单", "a@example.com", "Message-ID: <c3@x>\r\nIn-Reply-To: <c0@x>\r\nReferences: <c0@x>\r\n", "草稿"),
        &[],
    );
    h.engine.sync_account(&h.account.id).await.unwrap();
    let inbox = h.engine.list_messages(&inbox_query(false)).unwrap();
    assert_eq!(inbox.total, 2);
    assert!(
        inbox.items.iter().all(|m| m.thread_count == 2),
        "收件箱只有 2 封，不应该把废纸篓/草稿箱里的算进来：{:?}",
        inbox.items.iter().map(|m| m.thread_count).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn open_message_downloads_body_and_sanitizes_html() {
    let h = setup().await;
    let html_mail = "From: a@example.com\r\nTo: tester@example.com\r\nSubject: HTML\r\nMessage-ID: <h1@x>\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p onclick=\"x()\">正文</p><script>bad()</script><img src=\"https://t.example/x.png\">\r\n";
    h.fake.add("INBOX", html_mail, &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    let detail = h.engine.get_message(&id).await.unwrap();
    let html = detail.html.unwrap();
    assert!(html.contains("正文"));
    assert!(!html.contains("script") && !html.contains("onclick") && !html.contains("t.example"));
    assert!(detail.has_remote_images);
    let loaded = h.engine.load_remote_images(&id).await.unwrap();
    assert!(loaded.contains("t.example"));
}

#[tokio::test(flavor = "multi_thread")]
async fn draft_is_saved_locally_and_appears_in_drafts_list() {
    let h = setup().await;
    let draft = Draft {
        account_id: h.account.id.clone(),
        subject: "草稿".into(),
        html: "<p>草稿内容</p>".into(),
        to: vec![Address { name: None, email: "x@example.com".into() }],
        ..Default::default()
    };
    let id = h.engine.save_draft(draft).unwrap();
    // 草稿只存本地：不连服务器，列表立即能读到
    let q = ListQuery {
        mailbox: MailboxRef::Role { role: FolderRole::Drafts, account_id: Some(h.account.id.clone()) },
        search: None,
        unread_only: false,
        offset: 0,
        limit: 10,
        threaded: false,
    };
    let list = h.engine.list_messages(&q).unwrap();
    assert_eq!(list.total, 1, "保存后草稿应立即出现在草稿箱列表");
    assert_eq!(list.items[0].id, format!("local:{id}"));
    assert_eq!(list.items[0].subject, "草稿");
    assert_eq!(list.items[0].to[0].email, "x@example.com");
    let detail = h.engine.get_message(&list.items[0].id).await.unwrap();
    assert_eq!(detail.summary.subject, "草稿");
    assert!(detail.html.unwrap().contains("草稿内容"));
    assert!(h.fake.uids("Drafts").is_empty(), "草稿不应再上传到服务器");
    h.engine.delete_draft(&id).unwrap();
    assert_eq!(h.engine.list_messages(&q).unwrap().total, 0, "删除后草稿立即消失");
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_account_clears_local_data() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("x", "a@example.com", "Message-ID: <z@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    h.engine.remove_account(&h.account.id).unwrap();
    assert!(h.engine.list_accounts().unwrap().is_empty());
    assert!(h.events.0.lock().unwrap().iter().any(|e| matches!(e, Event::Accounts(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn server_emptied_folder_removes_local_copies() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("将被清空1", "a@example.com", "Message-ID: <e1@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("将被清空2", "a@example.com", "Message-ID: <e2@x>\r\n", "y"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(inbox_ids(&h).len(), 2);
    // 在网页端清空收件箱：exists 变为 0，本地也必须清掉
    h.fake.state.lock().unwrap().folders.get_mut("INBOX").unwrap().msgs.clear();
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(inbox_ids(&h).is_empty(), "服务器清空后本地残留");
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_creates_missing_archive_folder() {
    let h = setup().await;
    // 服务器没有归档文件夹（很多国内邮箱如此）
    h.fake.state.lock().unwrap().folders.remove("Archive");
    let a = h.fake.add("INBOX", &msg_raw("没有归档夹", "a@example.com", "Message-ID: <n1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "没有归档夹").unwrap().id.clone();
    h.engine.archive(vec![id]).await.unwrap();
    let fake = h.fake.clone();
    assert!(
        wait_until(|| fake.state.lock().unwrap().folders.get("&X1JoYw-").map(|f| f.msgs.len() == 1).unwrap_or(false) && !fake.uids("INBOX").contains(&a), 10).await,
        "归档应在服务器上创建「归档」(&X1JoYw-) 并移入"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_uses_archive_folder_hidden_from_list() {
    let h = setup().await;
    let fake = h.fake.clone();
    {
        let mut st = fake.state.lock().unwrap();
        // QQ 邮箱关闭「收取我的文件夹」后：服务器上有「归档」，但 LIST 不返回它
        st.folders.remove("Archive");
        st.folders.insert("&X1JoYw-".into(), FFolder { attrs: vec![], uidvalidity: 3000, uidnext: 1, msgs: vec![] });
    }
    fake.hide("&X1JoYw-");
    fake.collide_on_create();
    let a = fake.add("INBOX", &msg_raw("隐藏归档", "a@example.com", "Message-ID: <h1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(h.engine.list_folders(Some(&h.account.id)).unwrap().iter().all(|f| f.role != FolderRole::Archive), "LIST 看不见，本地不应有归档");
    let id = inbox_ids(&h).iter().find(|m| m.subject == "隐藏归档").unwrap().id.clone();
    h.engine.archive(vec![id]).await.unwrap();
    assert!(
        wait_until(|| fake.state.lock().unwrap().folders.get("&X1JoYw-").map(|f| f.msgs.len() == 1).unwrap_or(false) && !fake.uids("INBOX").contains(&a), 10).await,
        "应探测到 LIST 看不见的「归档」并移入"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_falls_back_to_ascii_name_when_archive_folder_is_not_selectable() {
    let h = setup().await;
    let fake = h.fake.clone();
    {
        let mut st = fake.state.lock().unwrap();
        st.folders.remove("Archive");
        st.folders.insert("&X1JoYw-".into(), FFolder { attrs: vec![], uidvalidity: 3000, uidnext: 1, msgs: vec![] });
    }
    fake.hide("&X1JoYw-");
    fake.deny_select("&X1JoYw-");
    fake.collide_on_create();
    let a = fake.add("INBOX", &msg_raw("换个归档夹", "a@example.com", "Message-ID: <h2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "换个归档夹").unwrap().id.clone();
    h.engine.archive(vec![id]).await.unwrap();
    assert!(
        wait_until(|| fake.state.lock().unwrap().folders.get("Archive").map(|f| f.msgs.len() == 1).unwrap_or(false) && !fake.uids("INBOX").contains(&a), 10).await,
        "「归档」不可选时应创建并使用 Archive"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_reports_actionable_error_when_no_folder_is_usable() {
    let h = setup().await;
    let fake = h.fake.clone();
    {
        let mut st = fake.state.lock().unwrap();
        st.folders.remove("Archive");
        st.folders.insert("&X1JoYw-".into(), FFolder { attrs: vec![], uidvalidity: 3000, uidnext: 1, msgs: vec![] });
        st.folders.insert("Archive".into(), FFolder { attrs: vec![], uidvalidity: 3001, uidnext: 1, msgs: vec![] });
    }
    fake.hide("&X1JoYw-");
    fake.hide("Archive");
    fake.deny_select("&X1JoYw-");
    fake.deny_select("Archive");
    // 最后兜底的独特名字也不可选（模拟服务器拒绝一切新文件夹）
    fake.deny_select("100mail&X1JoYw-");
    fake.deny_select("100mail-Archive");
    fake.collide_on_create();
    fake.add("INBOX", &msg_raw("都不可用", "a@example.com", "Message-ID: <h3@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "都不可用").unwrap().id.clone();
    let err = h.engine.archive(vec![id]).await.unwrap_err().to_string();
    assert!(err.contains("归档失败"), "{err}");
    assert!(err.contains("收取我的文件夹"), "应给出可操作的提示：{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_probes_hidden_archive_under_noselect_parent() {
    let h = setup().await;
    let fake = h.fake.clone();
    {
        let mut st = fake.state.lock().unwrap();
        st.folders.remove("Archive");
        // QQ 关闭「收取我的文件夹」：用户文件夹都在不可选的「其他文件夹」下，LIST 不返回子文件夹
        st.folders.insert(
            "&UXZO1mWHTvZZOQ-".into(),
            FFolder { attrs: vec!["Noselect"], uidvalidity: 2999, uidnext: 1, msgs: vec![] },
        );
        st.folders.insert(
            "&UXZO1mWHTvZZOQ-/&X1JoYw-".into(),
            FFolder { attrs: vec![], uidvalidity: 3000, uidnext: 1, msgs: vec![] },
        );
        // 顶部同名的「归档」「Archive」存在但不可见、不可选，CREATE 也返回 ALREADYEXISTS
        st.folders.insert("&X1JoYw-".into(), FFolder { attrs: vec![], uidvalidity: 3001, uidnext: 1, msgs: vec![] });
        st.folders.insert("Archive".into(), FFolder { attrs: vec![], uidvalidity: 3002, uidnext: 1, msgs: vec![] });
    }
    for p in ["&UXZO1mWHTvZZOQ-/&X1JoYw-", "&X1JoYw-", "Archive"] {
        fake.hide(p);
    }
    fake.deny_select("&X1JoYw-");
    fake.deny_select("Archive");
    fake.collide_on_create();
    let a = fake.add("INBOX", &msg_raw("父文件夹下的归档", "a@example.com", "Message-ID: <h4@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "父文件夹下的归档").unwrap().id.clone();
    h.engine.archive(vec![id]).await.unwrap();
    let fake2 = fake.clone();
    assert!(
        wait_until(|| fake2.state.lock().unwrap().folders.get("&UXZO1mWHTvZZOQ-/&X1JoYw-").map(|f| f.msgs.len() == 1).unwrap_or(false) && !fake2.uids("INBOX").contains(&a), 10).await,
        "应探测到「其他文件夹」下 LIST 看不见的「归档」并移入"
    );
    let folders = h.engine.list_folders(Some(&h.account.id)).unwrap();
    assert!(
        folders.iter().any(|f| f.role == FolderRole::Archive && f.path == "&UXZO1mWHTvZZOQ-/&X1JoYw-"),
        "本地应记下探测到的归档路径：{folders:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_keeps_archive_folder_hidden_from_list() {
    let h = setup().await;
    let fake = h.fake.clone();
    {
        let mut st = fake.state.lock().unwrap();
        st.folders.remove("Archive");
        st.folders.insert("&X1JoYw-".into(), FFolder { attrs: vec![], uidvalidity: 3000, uidnext: 1, msgs: vec![] });
    }
    fake.hide("&X1JoYw-");
    fake.deny_select("&X1JoYw-");
    fake.collide_on_create();
    fake.add("INBOX", &msg_raw("归档后同步", "a@example.com", "Message-ID: <h5@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "归档后同步").unwrap().id.clone();
    h.engine.archive(vec![id]).await.unwrap();
    let fake2 = fake.clone();
    assert!(
        wait_until(|| fake2.state.lock().unwrap().folders.get("Archive").map(|f| f.msgs.len() == 1).unwrap_or(false), 10).await,
        "归档应移入新建的 Archive"
    );
    assert!(
        h.engine.list_folders(Some(&h.account.id)).unwrap().iter().any(|f| f.role == FolderRole::Archive && f.path == "Archive"),
        "归档后应有本地 Archive 文件夹"
    );
    // QQ 新建的文件夹随即对 LIST 不可见；同步不能把本地归档文件夹（和里面的邮件）删掉
    fake.hide("Archive");
    h.engine.sync_account(&h.account.id).await.unwrap();
    let folders = h.engine.list_folders(Some(&h.account.id)).unwrap();
    assert!(
        folders.iter().any(|f| f.role == FolderRole::Archive && f.path == "Archive"),
        "同步不应删掉 LIST 看不见的归档文件夹：{folders:?}"
    );
}

/// QQ 开启「收取我的文件夹」后，「其他文件夹/已归档」（QQ 网页版自带的归档）会出现在 LIST 里：
/// 应优先用它，而不是再建一个「归档」。
#[tokio::test(flavor = "multi_thread")]
async fn archive_prefers_qq_archived_folder_when_visible() {
    let h = setup().await;
    let fake = h.fake.clone();
    {
        let mut st = fake.state.lock().unwrap();
        st.folders.remove("Archive");
        st.folders.insert(
            "&UXZO1mWHTvZZOQ-".into(),
            FFolder { attrs: vec!["Noselect", "HasChildren"], uidvalidity: 2999, uidnext: 1, msgs: vec![] },
        );
        st.folders.insert(
            "&UXZO1mWHTvZZOQ-/&XfJfUmhj-".into(),
            FFolder { attrs: vec![], uidvalidity: 3000, uidnext: 1, msgs: vec![] },
        );
    }
    let a = fake.add("INBOX", &msg_raw("QQ 归档", "a@example.com", "Message-ID: <hq@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "QQ 归档").unwrap().id.clone();
    let res = h.engine.archive(vec![id]).await.unwrap();
    assert_eq!(res.moved, 1);
    assert!(
        fake.state.lock().unwrap().folders.get("&UXZO1mWHTvZZOQ-/&XfJfUmhj-").map(|f| f.msgs.len() == 1).unwrap_or(false)
            && !fake.uids("INBOX").contains(&a),
        "应把邮件移进 QQ 的「已归档」，而不是再建「归档」"
    );
    assert!(
        !fake.state.lock().unwrap().folders.contains_key("&X1JoYw-"),
        "已有可用归档文件夹时不应新建"
    );
}

/// 服务器把用户文件夹藏起来（QQ 关闭「收取我的文件夹」/ 文件夹区域加锁）：广告 HasChildren、
/// 一个子文件夹都不返回。这时 CREATE 会假装成功但实际用不了，应该直接报可操作的原因，
/// 不能再往账号里塞空文件夹。
#[tokio::test(flavor = "multi_thread")]
async fn archive_locked_custom_folders_reports_without_creating() {
    let h = setup().await;
    let fake = h.fake.clone();
    {
        let mut st = fake.state.lock().unwrap();
        st.folders.remove("Archive");
        st.folders.insert(
            "&UXZO1mWHTvZZOQ-".into(),
            FFolder { attrs: vec!["Noselect", "HasChildren"], uidvalidity: 2999, uidnext: 1, msgs: vec![] },
        );
    }
    let a = fake.add("INBOX", &msg_raw("锁住的文件夹", "a@example.com", "Message-ID: <h6@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "锁住的文件夹").unwrap().id.clone();
    let err = h.engine.archive(vec![id]).await.unwrap_err().to_string();
    assert!(err.contains("自定义文件夹"), "应说明服务器不允许自定义文件夹：{err}");
    assert!(err.contains("收取我的文件夹"), "应给出可操作的位置：{err}");
    assert!(
        !fake.state.lock().unwrap().folders.contains_key("100mail&X1JoYw-"),
        "服务器把文件夹藏起来时不应再尝试创建，避免留下用不了的文件夹"
    );
    assert!(fake.uids("INBOX").contains(&a), "归档失败时邮件应留在收件箱");
}

/// 本地记录的归档文件夹可能已经过期（QQ 关闭「收取我的文件夹」时 CREATE 会假装成功，
/// 记下的路径下一条连接就失效）：归档前要拿服务器核对，过期就重新找，不能一直用它。
#[tokio::test(flavor = "multi_thread")]
async fn archive_revalidates_stale_local_archive_folder() {
    let h = setup().await;
    let fake = h.fake.clone();
    {
        let mut st = fake.state.lock().unwrap();
        st.folders.remove("Archive");
        st.folders.insert("&X1JoYw-".into(), FFolder { attrs: vec![], uidvalidity: 3000, uidnext: 1, msgs: vec![] });
    }
    fake.hide("&X1JoYw-");
    // 第一次归档：服务器隐藏「归档」，但 SELECT 能选中，本地记下它
    fake.add("INBOX", &msg_raw("第一封", "a@example.com", "Message-ID: <h7@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let first = inbox_ids(&h).iter().find(|m| m.subject == "第一封").unwrap().id.clone();
    h.engine.archive(vec![first]).await.unwrap();
    assert!(
        h.engine.list_folders(Some(&h.account.id)).unwrap().iter().any(|f| f.role == FolderRole::Archive && f.path == "&X1JoYw-"),
        "第一次归档后应记下隐藏的归档文件夹"
    );
    // 之后这个文件夹失效（QQ 那种「下一条连接就选不中」）
    fake.deny_select("&X1JoYw-");
    fake.add("INBOX", &msg_raw("第二封", "a@example.com", "Message-ID: <h8@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let second = inbox_ids(&h).iter().find(|m| m.subject == "第二封").unwrap().id.clone();
    let res = h.engine.archive(vec![second]).await.unwrap();
    assert_eq!(res.moved, 1, "过期的归档路径应被清掉并重新创建可用的文件夹");
    let folders = h.engine.list_folders(Some(&h.account.id)).unwrap();
    assert!(
        folders.iter().any(|f| f.role == FolderRole::Archive && f.path == "Archive"),
        "应改用新建的 Archive，而不是继续用失效的路径：{folders:?}"
    );
    assert!(
        !folders.iter().any(|f| f.role == FolderRole::Archive && f.path == "&X1JoYw-"),
        "失效的归档路径不应留在本地：{folders:?}"
    );
}

/// 远程移动失败时 archive 不能报成功：前端不该出现「已归档 N 封」+报错同时显示。
#[tokio::test(flavor = "multi_thread")]
async fn archive_reports_zero_when_remote_move_fails() {
    let h = setup().await;
    let fake = h.fake.clone();
    fake.add("INBOX", &msg_raw("移动失败", "a@example.com", "Message-ID: <h9@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "移动失败").unwrap().id.clone();
    fake.fail_moves(true);
    let res = h.engine.archive(vec![id.clone()]).await.unwrap();
    assert_eq!(res.moved, 0, "服务器拒绝移动时不能报已归档");
    assert!(res.undo_token.is_none(), "没有移动成功的邮件时不应有撤销入口");
    assert!(inbox_ids(&h).iter().any(|m| m.id == id), "移动失败后邮件应回滚到收件箱列表");
}

/// 足够宽的日期范围（从 1970 年到现在之后一天）：测试邮件的 Date 头是 2026 年 6 月，占位是现在发的。
fn all_time() -> DateRange {
    DateRange { after: Some(0), before: Some(mail_core::now_ms() + 86_400_000), skip_pinned: false }
}

/// 服务器上已经不存在的邮件（别的客户端删了/移走了，本地还没同步）：腾讯企业邮 / QQ 会让整条 UID MOVE 报 `Mails not exist`。
/// 按日期归档不能因此整批失败：不存在的那封视为已经没了，其余照常归档，也不计入「已归档」数量。
#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_treats_messages_gone_from_server_as_gone() {
    let h = setup().await;
    let fake = h.fake.clone();
    let a = fake.add("INBOX", &msg_raw("还在一", "a@example.com", "Message-ID: <g1@x>\r\n", "x"), &[]);
    let b = fake.add("INBOX", &msg_raw("已被删除", "b@example.com", "Message-ID: <g2@x>\r\n", "x"), &[]);
    let c = fake.add("INBOX", &msg_raw("还在二", "c@example.com", "Message-ID: <g3@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    // 本地还记着 b，服务器上已经没有了
    fake.remove("INBOX", b);
    fake.reject_missing_uids(true);
    let res = h.engine.archive_by_date(&unified_inbox(), &all_time()).await.unwrap();
    assert_eq!(res.moved, 2, "已经不在服务器上的那封不算已归档，其余两封照常归档");
    assert!(wait_until(|| fake.uids("Archive").len() == 2 && !fake.uids("INBOX").contains(&a) && !fake.uids("INBOX").contains(&c), 10).await, "归档未到服务器");
    assert!(!h.events.0.lock().unwrap().iter().any(|e| matches!(e, Event::OpFailed(_))), "不应报操作失败");
    let engine = h.engine.clone();
    assert!(wait_until(|| engine.list_messages(&inbox_query(false)).map(|l| l.total == 0).unwrap_or(false), 10).await, "本地收件箱应清空");
}

/// 「已发送」里的本地占位（UID 是本地伪造的，服务器上没有）不能拖累同一日期范围里的其他邮件：
/// 占位不参与按日期统计与归档，留在已发送里，等服务器副本同步回来再接替。
/// 用 163 账号：服务器自己保存已发送副本，客户端不 APPEND，占位才会一直留着。
#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_ignores_local_sent_placeholders() {
    let fake = Fake::start().await;
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(Collect::default());
    let engine = Engine::with_store(
        Store::open_in_memory().unwrap(),
        dir.path().join("attachments"),
        Arc::new(MemSecrets::default()),
        events.clone(),
    )
    .unwrap();
    let acc = engine
        .add_account(
            NewAccount {
                email: "tester@163.com".into(),
                display_name: "163".into(),
                username: USER.into(),
                imap: fake.account(true),
                smtp: fake.account(false),
            },
            PASS.into(),
        )
        .await
        .expect("添加 163 账号");
    let a = fake.add("INBOX", &msg_raw("收件一", "a@example.com", "Message-ID: <ph1@x>\r\n", "x"), &[]);
    engine.sync_account(&acc.id).await.unwrap();
    engine.start();
    let draft = Draft {
        account_id: acc.id.clone(),
        to: vec![Address { name: None, email: "to@example.com".into() }],
        subject: "已发送占位".into(),
        html: "<p>占位</p>".into(),
        text: Some("占位".into()),
        ..Default::default()
    };
    engine.send(draft, Some(mail_core::now_ms())).unwrap();
    assert!(wait_until(|| !fake.sent().is_empty(), 15).await, "未通过 SMTP 发出");
    // 服务器还没保存副本：「已发送」里只有本地占位
    let sent_q = ListQuery {
        mailbox: MailboxRef::Folder { folder_id: folder_id(&acc, "Sent Messages") },
        search: None,
        unread_only: false,
        offset: 0,
        limit: 10,
        threaded: false,
    };
    let e2 = engine.clone();
    let q = sent_q.clone();
    assert!(wait_until(|| e2.list_messages(&q).map(|l| l.total == 1).unwrap_or(false), 5).await, "占位应已在已发送里");
    fake.reject_missing_uids(true);
    let everything = MailboxRef::Everything { account_id: None };
    assert_eq!(engine.count_by_date(&everything, &all_time()).unwrap().count, 1, "统计只算收件一，不计本地占位");
    let res = engine.archive_by_date(&everything, &all_time()).await.unwrap();
    assert_eq!(res.moved, 1, "只归档服务器上的收件一");
    assert!(wait_until(|| fake.uids("Archive").len() == 1 && !fake.uids("INBOX").contains(&a), 10).await, "归档未到服务器");
    assert!(!events.0.lock().unwrap().iter().any(|e| matches!(e, Event::OpFailed(_))), "占位不应导致「Mails not exist」失败");
    assert_eq!(engine.list_messages(&sent_q).unwrap().total, 1, "占位保留在已发送里");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_emits_cancelled_not_failed() {
    let h = setup().await;
    let draft = Draft {
        account_id: h.account.id.clone(),
        to: vec![Address { name: None, email: "to@example.com".into() }],
        subject: "撤回测试".into(),
        html: "<p>x</p>".into(),
        ..Default::default()
    };
    let item = h.engine.send(draft, None).unwrap();
    h.engine.cancel_send(&item.id).unwrap();
    let evs = h.events.0.lock().unwrap().clone();
    assert!(evs.iter().any(|e| matches!(e, Event::Outbox(o) if o.status == OutboxStatus::Cancelled)));
    assert!(!evs.iter().any(|e| matches!(e, Event::Outbox(o) if o.status == OutboxStatus::Failed)), "撤回不应发出 failed 事件");
    // 撤回后再次撤回：已不在发件箱
    assert!(h.engine.cancel_send(&item.id).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn resaving_draft_updates_the_same_local_record() {
    let h = setup().await;
    let first = Draft { account_id: h.account.id.clone(), subject: "草稿版本一".into(), html: "<p>1</p>".into(), ..Default::default() };
    let id = h.engine.save_draft(first).unwrap();
    let second = Draft { id: Some(id.clone()), account_id: h.account.id.clone(), subject: "草稿版本二".into(), html: "<p>2</p>".into(), ..Default::default() };
    h.engine.save_draft(second).unwrap();
    let q = ListQuery {
        mailbox: MailboxRef::Role { role: FolderRole::Drafts, account_id: Some(h.account.id.clone()) },
        search: None,
        unread_only: false,
        offset: 0,
        limit: 10,
        threaded: false,
    };
    let list = h.engine.list_messages(&q).unwrap();
    assert_eq!(list.total, 1, "同一草稿 id 重复保存仍应只有一条");
    assert_eq!(list.items[0].subject, "草稿版本二");
    assert!(h.fake.uids("Drafts").is_empty(), "草稿不应上传服务器");
}

#[tokio::test(flavor = "multi_thread")]
async fn plaintext_server_refused_unless_local() {
    let fake = Fake::start().await;
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::with_store(
        Store::open_in_memory().unwrap(),
        dir.path().join("attachments"),
        Arc::new(MemSecrets::default()),
        Arc::new(Collect::default()),
    )
    .unwrap();
    let mut new = NewAccount {
        email: USER.into(),
        display_name: "测试".into(),
        username: USER.into(),
        imap: ServerConfig { host: "mail.example.com".into(), port: 143, security: Security::None },
        smtp: fake.account(false),
    };
    let err = engine.test_account(&new, PASS).await.unwrap_err();
    assert!(err.to_string().contains("无加密"), "{err}");
    // 本机测试服务器允许明文
    new.imap = fake.account(true);
    engine.test_account(&new, PASS).await.expect("本机明文应允许");
}

#[tokio::test(flavor = "multi_thread")]
async fn rapid_read_toggles_end_with_last_value_on_server() {
    let h = setup().await;
    let a = h.fake.add("INBOX", &msg_raw("快速切换", "a@example.com", "Message-ID: <t1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "快速切换").unwrap().id.clone();
    // 连续两次操作：先已读再未读，最终必须是未读（同一账号的远程操作按顺序执行）
    h.engine.set_seen(vec![id.clone()], true).unwrap();
    h.engine.set_seen(vec![id.clone()], false).unwrap();
    let fake = h.fake.clone();
    assert!(
        wait_until(|| {
            let f = fake.flags("INBOX", a);
            !f.contains("\\Seen") && fake.state.lock().unwrap().folders["INBOX"].msgs.len() == 1
        }, 10)
        .await,
        "服务器最终状态应与最后一次操作一致"
    );
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(!fake.flags("INBOX", a).contains("\\Seen"), "晚到的操作不能把服务器改回已读");
}

// ---------------------------------------------------------------- 假 Google（OAuth2 端点）

#[derive(Default)]
struct GState {
    /// 授权地址里的 code_challenge（PKCE 校验用）。
    challenge: Option<String>,
    /// 每次换 token 的 grant_type 记录（用于验证续期）。
    grants: Vec<String>,
    /// true 时 refresh 返回 invalid_grant。
    refresh_invalid: bool,
    /// 返回的 expires_in（秒）。设为 1 时每次取凭据都会续期。
    expires_in: i64,
}

async fn start_google(state: Arc<Mutex<GState>>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = l.accept().await else { break };
            let st = state.clone();
            tokio::spawn(async move { serve_google(sock, st).await });
        }
    });
    port
}

async fn serve_google(sock: TcpStream, state: Arc<Mutex<GState>>) {
    let (r, mut w) = sock.into_split();
    let mut r = BufReader::new(r);
    let mut line = String::new();
    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut auth = String::new();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).await.unwrap_or(0) == 0 {
            break;
        }
        let h = h.trim_end().to_string();
        if h.is_empty() {
            break;
        }
        let lower = h.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
        if lower.starts_with("authorization:") {
            auth = h["authorization:".len()..].trim().to_string();
        }
    }
    let mut body = vec![0u8; len];
    let _ = r.read_exact(&mut body).await;
    let (status, json) = route_google(&method, &target, &auth, &body, &state);
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
        json.len()
    );
    let _ = w.write_all(resp.as_bytes()).await;
    let _ = w.shutdown().await;
}

fn route_google(method: &str, target: &str, auth: &str, body: &[u8], state: &Arc<Mutex<GState>>) -> (&'static str, String) {
    let path = target.split('?').next().unwrap_or("");
    let mut st = state.lock().unwrap();
    match (method, path) {
        ("POST", "/token") => {
            let form: HashMap<String, String> = url::form_urlencoded::parse(body).into_owned().collect();
            let grant = form.get("grant_type").cloned().unwrap_or_default();
            st.grants.push(grant.clone());
            if grant == "authorization_code" {
                let code_ok = form.get("code").map(|c| c == GOOGLE_CODE).unwrap_or(false);
                let pkce_ok = match &st.challenge {
                    Some(ch) => form.get("code_verifier").map(|v| pkce_challenge(v) == *ch).unwrap_or(false),
                    None => false,
                };
                if !code_ok || !pkce_ok {
                    return ("400 Bad Request", r#"{"error":"invalid_grant"}"#.into());
                }
                let j = serde_json::json!({
                    "access_token": GOOD_TOKEN, "expires_in": st.expires_in,
                    "refresh_token": "refresh-1", "token_type": "Bearer"
                });
                ("200 OK", j.to_string())
            } else if st.refresh_invalid {
                ("400 Bad Request", r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#.into())
            } else {
                let j = serde_json::json!({ "access_token": GOOD_TOKEN, "expires_in": st.expires_in, "token_type": "Bearer" });
                ("200 OK", j.to_string())
            }
        }
        ("GET", "/userinfo") => {
            if auth == format!("Bearer {GOOD_TOKEN}") {
                ("200 OK", serde_json::json!({ "email": USER, "name": "测试 Gmail" }).to_string())
            } else {
                ("401 Unauthorized", "{}".into())
            }
        }
        _ => ("404 Not Found", "{}".into()),
    }
}

/// 模拟用户在浏览器里同意授权：记下 PKCE 挑战，然后把 code 与 state 回调到本机回环端口。
fn fake_browser(auth_url: &str, gstate: Arc<Mutex<GState>>) -> mail_core::Result<()> {
    let u = url::Url::parse(auth_url).unwrap();
    let q: HashMap<String, String> = u.query_pairs().into_owned().collect();
    gstate.lock().unwrap().challenge = Some(q["code_challenge"].clone());
    let redirect = url::Url::parse(&q["redirect_uri"]).unwrap();
    let port = redirect.port().unwrap();
    let req_target = format!("/callback?code={GOOGLE_CODE}&state={}", q["state"]);
    tokio::spawn(async move {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(format!("GET {req_target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).await.unwrap();
        let mut buf = vec![0u8; 4096];
        let _ = s.read(&mut buf).await;
    });
    Ok(())
}

struct OauthEnv {
    fake: Fake,
    engine: Arc<Engine>,
    events: Arc<Collect>,
    google: Arc<Mutex<GState>>,
    _dir: tempfile::TempDir,
}

/// 假 Google + 假 IMAP/SMTP + 引擎（已配置 Client ID，服务器指向本机假服务器）。
async fn oauth_env(expires_in: i64) -> OauthEnv {
    let fake = Fake::start().await;
    let google = Arc::new(Mutex::new(GState { expires_in, ..Default::default() }));
    let gport = start_google(google.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(Collect::default());
    let engine = Engine::with_store(
        Store::open_in_memory().unwrap(),
        dir.path().join("attachments"),
        Arc::new(MemSecrets::default()),
        events.clone(),
    )
    .unwrap();
    engine.set_google_client(Some(OAuthClient {
        client_id: "test-client.apps.googleusercontent.com".into(),
        client_secret: Some("test-secret".into()),
        auth_url: format!("http://127.0.0.1:{gport}/auth"),
        token_url: format!("http://127.0.0.1:{gport}/token"),
        userinfo_url: format!("http://127.0.0.1:{gport}/userinfo"),
        imap_override: Some(fake.account(true)),
        smtp_override: Some(fake.account(false)),
    }));
    OauthEnv { fake, engine, events, google, _dir: dir }
}

fn oauth_stages(events: &Collect) -> Vec<OAuthStage> {
    events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            Event::Oauth(o) => Some(o.stage),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------- 第二轮用例：归档

#[tokio::test(flavor = "multi_thread")]
async fn archive_reuses_existing_archive_folder() {
    let h = setup().await;
    let a = h.fake.add("INBOX", &msg_raw("复用归档夹", "a@example.com", "Message-ID: <ra1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    let res = h.engine.archive(vec![id]).await.unwrap();
    assert_eq!(res.moved, 1);
    assert!(res.undo_token.is_some());
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 1 && !fake.uids("INBOX").contains(&a), 10).await, "应移入已有的 Archive");
    // 没有重复创建「归档」
    assert!(!h.fake.state.lock().unwrap().folders.contains_key("&X1JoYw-"));
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_prefers_all_mail_when_server_has_no_archive() {
    // Gmail 风格：没有 Archive，但有 \All（所有邮件）；归档 = 移出收件箱
    let h = setup().await;
    {
        let mut st = h.fake.state.lock().unwrap();
        st.folders.remove("Archive");
        st.folders.insert("[Gmail]/All Mail".into(), FFolder { attrs: vec!["All"], uidvalidity: 3000, uidnext: 1, msgs: vec![] });
    }
    let a = h.fake.add("INBOX", &msg_raw("全部邮件", "a@example.com", "Message-ID: <ga1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    h.engine.archive(vec![id]).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("[Gmail]/All Mail").len() == 1 && !fake.uids("INBOX").contains(&a), 10).await, "应移到 \\All");
    assert!(!h.fake.state.lock().unwrap().folders.contains_key("&X1JoYw-"), "有 \\All 时不应创建归档");
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_undo_moves_mail_back_and_token_is_single_use() {
    let h = setup().await;
    let a = h.fake.add("INBOX", &msg_raw("撤销我", "a@example.com", "Message-ID: <u1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    let res = h.engine.archive(vec![id]).await.unwrap();
    let token = res.undo_token.clone().expect("有撤销 token");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 1 && !fake.uids("INBOX").contains(&a), 10).await, "归档未完成");
    h.engine.undo_move(&token).await.unwrap();
    let fake = h.fake.clone();
    assert!(
        wait_until(|| {
            let st = fake.state.lock().unwrap();
            st.folders["Archive"].msgs.is_empty() && st.folders["INBOX"].msgs.iter().any(|m| String::from_utf8_lossy(&m.raw).contains("撤销我"))
        }, 10)
        .await,
        "撤销后应回到收件箱"
    );
    // token 已用掉：再次撤销报错
    let err = h.engine.undo_move(&token).await.unwrap_err().to_string();
    assert_eq!(err, "撤销时间已过，请到「归档」里手动移回");
    assert!(h.engine.undo_move("no-such-token").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_with_empty_selection_is_an_error() {
    let h = setup().await;
    let err = h.engine.archive(vec![]).await.unwrap_err().to_string();
    assert_eq!(err, "没有选中邮件");
}

// ---------------------------------------------------------------- 第二轮用例：黑名单

#[tokio::test(flavor = "multi_thread")]
async fn blocked_sender_never_reaches_inbox_and_is_trashed() {
    let h = setup().await;
    let rule = h.engine.add_block_rule("Spam+news@XX.com", None).unwrap();
    assert_eq!(rule.pattern, "spam@xx.com", "归一化：小写、去 +tag");
    let again = h.engine.add_block_rule("spam@xx.com", None).unwrap();
    assert_eq!(again.id, rule.id, "同 pattern 同账号应幂等");
    let blocked = h.fake.add("INBOX", &msg_raw("广告", "Spam <spam@xx.com>", "Message-ID: <b1@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("正常邮件", "a@example.com", "Message-ID: <b2@x>\r\n", "y"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let items = inbox_ids(&h);
    assert_eq!(items.len(), 1, "被拦截的邮件不应进收件箱");
    assert_eq!(items[0].subject, "正常邮件");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Deleted Messages").len() == 1 && !fake.uids("INBOX").contains(&blocked), 10).await, "应移到服务器废纸篓");
    let evs = h.events.0.lock().unwrap().clone();
    assert!(evs.iter().any(|e| matches!(e, Event::Blocked(b) if b.count == 1)), "应发 mail://blocked");
    assert!(!evs.iter().any(|e| matches!(e, Event::NewMail(n) if n.latest.subject == "广告")), "不应通知被拦截的邮件");
    let log = h.engine.list_block_log(100).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].from, "spam@xx.com");
    assert_eq!(log[0].action, BlockAction::Trash);
    assert!(!log[0].restored);
    assert!(log[0].dest_folder_id.is_some());
    let rules = h.engine.list_blocklist().unwrap();
    assert_eq!(rules[0].hits, 1);
    assert!(rules[0].last_hit_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn domain_rule_blocks_subdomains_and_reply_to_addresses() {
    let h = setup().await;
    h.engine.add_block_rule("@xx.com", None).unwrap();
    h.fake.add("INBOX", &msg_raw("子域名", "news@mail.xx.com", "Message-ID: <d1@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("回复到", "friend@yy.org", "Message-ID: <d2@x>\r\nReply-To: promo@xx.com\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("相似域名不拦", "a@evilxx.com", "Message-ID: <d3@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("正常", "friend@yy.org", "Message-ID: <d4@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let subjects: Vec<String> = inbox_ids(&h).into_iter().map(|m| m.subject).collect();
    assert!(subjects.contains(&"相似域名不拦".to_string()));
    assert!(subjects.contains(&"正常".to_string()));
    assert!(!subjects.contains(&"子域名".to_string()));
    assert!(!subjects.contains(&"回复到".to_string()));
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Deleted Messages").len() == 2, 10).await);
    assert_eq!(h.engine.list_block_log(100).unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn block_action_junk_and_delete() {
    let h = setup().await;
    let mut s = h.engine.get_settings().unwrap();
    assert_eq!(s.block_action, BlockAction::Trash, "默认移到废纸篓");
    assert_eq!(s.ui_scale, UiScale::Standard);
    s.block_action = BlockAction::Junk;
    h.engine.set_settings(s.clone()).unwrap();
    h.engine.add_block_rule("junk@bad.com", None).unwrap();
    let j = h.fake.add("INBOX", &msg_raw("去垃圾箱", "junk@bad.com", "Message-ID: <j1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Junk E-mail").len() == 1 && !fake.uids("INBOX").contains(&j), 10).await, "应移到垃圾邮件");
    // 彻底删除：服务器上不留下任何副本
    s.block_action = BlockAction::Delete;
    h.engine.set_settings(s).unwrap();
    h.engine.add_block_rule("gone@bad.com", None).unwrap();
    let d = h.fake.add("INBOX", &msg_raw("彻底删除", "gone@bad.com", "Message-ID: <j2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| !fake.uids("INBOX").contains(&d), 10).await, "应从收件箱删除");
    assert!(h.fake.uids("Deleted Messages").is_empty() && h.fake.uids("Junk E-mail").len() == 1, "彻底删除不进任何文件夹");
    let log = h.engine.list_block_log(10).unwrap();
    let deleted = log.iter().find(|e| e.subject == "彻底删除").unwrap();
    assert_eq!(deleted.action, BlockAction::Delete);
    let err = h.engine.restore_blocked(&deleted.id, true).await.unwrap_err().to_string();
    assert_eq!(err, "这封邮件已被彻底删除，无法恢复");
}

#[tokio::test(flavor = "multi_thread")]
async fn block_senders_applies_to_existing_mail_and_is_idempotent() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("旧广告1", "Ad <ad@shop.com>", "Message-ID: <e1@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("旧广告2", "ad@shop.com", "Message-ID: <e2@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("朋友", "friend@example.com", "Message-ID: <e3@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let ids: Vec<String> = inbox_ids(&h).into_iter().filter(|m| m.from.email == "ad@shop.com").map(|m| m.id).collect();
    assert_eq!(ids.len(), 2);
    let prev = h.engine.preview_block(&ids, BlockScope::Address).unwrap();
    assert_eq!(prev.pattern, "ad@shop.com");
    assert_eq!(prev.existing_count, 2);
    let dom = h.engine.preview_block(&ids, BlockScope::Domain).unwrap();
    assert_eq!(dom.pattern, "@shop.com");
    let res = h.engine.block_senders(ids.clone(), BlockScope::Address, true, None).unwrap();
    assert_eq!(res.affected, 2);
    assert_eq!(res.rule.pattern, "ad@shop.com");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Deleted Messages").len() == 2, 10).await, "已有邮件应移到废纸篓");
    let items = inbox_ids(&h);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].subject, "朋友");
    assert_eq!(h.engine.list_block_log(100).unwrap().len(), 2);
    // 同一发件人再拉黑一次：规则幂等
    let again = h.engine.block_senders(vec![], BlockScope::Address, false, None);
    assert!(again.is_err());
    // 选中的邮件来自不同发件人
    let mixed = vec![ids[0].clone(), "missing-id".to_string()];
    assert!(h.engine.preview_block(&mixed, BlockScope::Address).is_err());
    assert_eq!(h.engine.list_blocklist().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_moves_blocked_mail_back_and_removes_rule() {
    let h = setup().await;
    h.engine.add_block_rule("@bad.com", None).unwrap();
    h.fake.add("INBOX", &msg_raw("误拦", "bad@bad.com", "Message-ID: <r1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(inbox_ids(&h).is_empty());
    let log = h.engine.list_block_log(10).unwrap();
    assert_eq!(log.len(), 1);
    h.engine.restore_blocked(&log[0].id, true).await.unwrap();
    let fake = h.fake.clone();
    assert!(
        wait_until(|| fake.state.lock().unwrap().folders["INBOX"].msgs.iter().any(|m| String::from_utf8_lossy(&m.raw).contains("误拦")), 10).await,
        "应移回收件箱"
    );
    assert!(h.engine.list_blocklist().unwrap().is_empty(), "默认同时移出黑名单");
    assert!(h.engine.list_block_log(10).unwrap()[0].restored);
    // 同步后既不会被再次拦截，也不会重复出现在废纸篓
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(inbox_ids(&h).iter().any(|m| m.subject == "误拦"));
    assert!(h.fake.uids("Deleted Messages").is_empty(), "恢复后废纸篓里不应再有这封邮件");
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_keeping_rule_does_not_reblock_that_mail() {
    let h = setup().await;
    h.engine.add_block_rule("@keep.com", None).unwrap();
    h.fake.add("INBOX", &msg_raw("保留规则", "x@keep.com", "Message-ID: <k1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let log = h.engine.list_block_log(10).unwrap();
    h.engine.restore_blocked(&log[0].id, false).await.unwrap();
    assert_eq!(h.engine.list_blocklist().unwrap().len(), 1, "规则保留");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.state.lock().unwrap().folders["INBOX"].msgs.iter().any(|m| String::from_utf8_lossy(&m.raw).contains("保留规则")), 10).await);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(inbox_ids(&h).iter().any(|m| m.subject == "保留规则"), "恢复过的邮件之后不再拦截");
}

#[tokio::test(flavor = "multi_thread")]
async fn blocklist_validation_import_and_removal() {
    let h = setup().await;
    for bad in ["spam.com", "@", "a@b", "@bad_domain"] {
        assert_eq!(h.engine.add_block_rule(bad, None).unwrap_err().to_string(), "格式不对：邮箱写作 spam@xx.com，域名写作 @xx.com", "{bad}");
    }
    assert_eq!(h.engine.add_block_rule("  ", None).unwrap_err().to_string(), "请输入要拉黑的邮箱地址或域名");
    assert_eq!(h.engine.add_block_rule("x@y.com", Some("no-such")).unwrap_err().to_string(), "找不到这个账号，可能已被删除");
    let lines: Vec<String> = ["a@b.cc", "", "  ", "bad line", "@x.org", "A@B.cc"].iter().map(|s| s.to_string()).collect();
    let res = h.engine.import_block_rules(&lines, None).unwrap();
    assert_eq!((res.added, res.existing), (2, 1));
    assert_eq!(res.invalid, vec!["bad line".to_string()]);
    let rules = h.engine.list_blocklist().unwrap();
    assert_eq!(rules.len(), 2);
    h.engine.remove_block_rule(&rules[0].id).unwrap();
    assert_eq!(h.engine.list_blocklist().unwrap().len(), 1);
    assert_eq!(h.engine.remove_block_rule("nope").unwrap_err().to_string(), "找不到这条屏蔽规则");
    // 账号删除时，只属于该账号的规则一并删除
    let scoped = h.engine.add_block_rule("only@mine.com", Some(&h.account.id)).unwrap();
    assert!(scoped.account_id.is_some());
    h.engine.remove_account(&h.account.id).unwrap();
    assert!(h.engine.list_blocklist().unwrap().iter().all(|r| r.pattern != "only@mine.com"));
}

#[tokio::test(flavor = "multi_thread")]
async fn blocking_respects_account_scope() {
    let h = setup().await;
    // 规则只属于另一个账号：本账号收到的邮件不拦截
    h.engine.add_block_rule("@scoped.com", Some("other-account")).unwrap_err();
    h.engine.add_block_rule("@scoped.com", Some(&h.account.id)).unwrap();
    h.fake.add("INBOX", &msg_raw("范围内", "a@scoped.com", "Message-ID: <s1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(inbox_ids(&h).is_empty());
    assert_eq!(h.engine.list_block_log(10).unwrap().len(), 1);
}

// ---------------------------------------------------------------- 第三轮修复用例

fn add_gmail_all_mail(h: &Harness) {
    h.fake.state.lock().unwrap().folders.insert(
        "[Gmail]/All Mail".into(),
        FFolder { attrs: vec!["All"], uidvalidity: 3000, uidnext: 1, msgs: vec![] },
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_archive_does_not_pull_back_a_message_id_that_only_contains_the_value() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("短ID", "a@example.com", "Message-ID: <12@mail.example.com>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("长ID", "a@example.com", "Message-ID: <112@mail.example.com>\r\n", "y"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let ids = inbox_ids(&h);
    let id_short = ids.iter().find(|m| m.subject == "短ID").unwrap().id.clone();
    let id_long = ids.iter().find(|m| m.subject == "长ID").unwrap().id.clone();
    h.engine.archive(vec![id_long]).await.unwrap();
    let tok_short = h.engine.archive(vec![id_short]).await.unwrap().undo_token.expect("有撤销 token");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 2 && fake.uids("INBOX").is_empty(), 10).await, "两封都应归档");
    h.engine.undo_move(&tok_short).await.unwrap();
    let fake = h.fake.clone();
    assert!(
        wait_until(|| {
            let st = fake.state.lock().unwrap();
            let inbox_short = st.folders["INBOX"].msgs.iter().any(|m| String::from_utf8_lossy(&m.raw).contains("短ID"));
            let archived_long = st.folders["Archive"].msgs.len() == 1
                && String::from_utf8_lossy(&st.folders["Archive"].msgs[0].raw).contains("长ID");
            inbox_short && archived_long
        }, 10)
        .await,
        "撤销只应移回 12@ 那封，112@ 那封必须留在归档"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_archive_without_message_id_reports_why_and_drops_token() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("无ID", "a@example.com", "", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    let token = h.engine.archive(vec![id]).await.unwrap().undo_token.expect("有撤销 token");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 1, 10).await, "归档未完成");
    let err = h.engine.undo_move(&token).await.unwrap_err().to_string();
    assert_eq!(err, "这1封邮件没有 Message-ID，无法在服务器上定位，请到「归档」里手动移回");
    // token 已丢弃：再次撤销是「时间已过」而不是同样的错误
    let err2 = h.engine.undo_move(&token).await.unwrap_err().to_string();
    assert_eq!(err2, "撤销时间已过，请到「归档」里手动移回");
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_matches_any_mailbox_in_multi_from_header() {
    let h = setup().await;
    h.engine.add_block_rule("spam@blocked.com", None).unwrap();
    h.fake.add("INBOX", &msg_raw("多个发件人", "friend@ok.com, Spam <spam@blocked.com>", "Message-ID: <mf1@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("正常", "friend@ok.com", "Message-ID: <mf2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let subjects: Vec<String> = inbox_ids(&h).into_iter().map(|m| m.subject).collect();
    assert_eq!(subjects, vec!["正常".to_string()], "From 里第二个邮箱命中规则也必须拦截");
    assert_eq!(h.engine.list_block_log(10).unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn gmail_dotted_and_googlemail_variants_match_one_rule() {
    let h = setup().await;
    h.engine.add_block_rule("spam@gmail.com", None).unwrap();
    h.fake.add("INBOX", &msg_raw("点号变体", "s.pa.m@googlemail.com", "Message-ID: <g1@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("正常", "friend@ok.com", "Message-ID: <g2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let subjects: Vec<String> = inbox_ids(&h).into_iter().map(|m| m.subject).collect();
    assert_eq!(subjects, vec!["正常".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn same_message_in_all_mail_is_blocked_and_logged_once() {
    let h = setup().await;
    add_gmail_all_mail(&h);
    h.engine.add_block_rule("spam@blocked.com", None).unwrap();
    let raw = msg_raw("重复副本", "spam@blocked.com", "Message-ID: <dup@x>\r\n", "x");
    h.fake.add("INBOX", &raw, &[]);
    h.fake.add("[Gmail]/All Mail", &raw, &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let log = h.engine.list_block_log(100).unwrap();
    assert_eq!(log.len(), 1, "All Mail 里的另一份 UID 不应再拦截一次");
    assert_eq!(h.engine.list_blocklist().unwrap()[0].hits, 1);
    assert!(inbox_ids(&h).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn block_existing_logs_once_per_message_across_copies() {
    let h = setup().await;
    add_gmail_all_mail(&h);
    let raw = msg_raw("副本", "ad@shop.com", "Message-ID: <cp@x>\r\n", "x");
    h.fake.add("INBOX", &raw, &[]);
    h.fake.add("[Gmail]/All Mail", &raw, &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let mut ids: Vec<String> = inbox_ids(&h).into_iter().map(|m| m.id).collect();
    let all_mail = h
        .engine
        .list_messages(&ListQuery {
            mailbox: MailboxRef::Folder { folder_id: folder_id(&h.account, "[Gmail]/All Mail") },
            search: None,
            unread_only: false,
            offset: 0,
            limit: 10,
            threaded: false,
        })
        .unwrap()
        .items;
    ids.extend(all_mail.iter().map(|m| m.id.clone()));
    assert_eq!(ids.len(), 2);
    h.engine.block_senders(ids, BlockScope::Address, true, None).unwrap();
    let fake = h.fake.clone();
    let engine = h.engine.clone();
    assert!(
        wait_until(|| fake.uids("Deleted Messages").len() == 2 && engine.list_block_log(100).unwrap().len() == 1, 10).await,
        "两份副本都应移走，但日志只记一条"
    );
    assert_eq!(h.engine.list_blocklist().unwrap()[0].hits, 1);
}

// ---------------------------------------------------------------- 第二轮用例：Gmail OAuth2

#[tokio::test(flavor = "multi_thread")]
async fn oauth_not_configured_reports_client_id_missing() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::with_store(
        Store::open_in_memory().unwrap(),
        dir.path().join("attachments"),
        Arc::new(MemSecrets::default()),
        Arc::new(Collect::default()),
    )
    .unwrap();
    assert!(!engine.oauth_configured("gmail"));
    let err = engine.oauth_start("gmail", |_| Ok(())).await.unwrap_err().to_string();
    assert_eq!(err, "需要配置 Google Client ID");
}

#[tokio::test(flavor = "multi_thread")]
async fn oauth_login_exchanges_code_with_pkce_and_syncs_over_xoauth2() {
    let env = oauth_env(1).await;
    assert!(env.engine.oauth_configured("gmail"));
    let g = env.google.clone();
    let acc = env.engine.oauth_start("gmail", move |u| fake_browser(u, g.clone())).await.unwrap();
    assert_eq!(acc.auth_type, AuthType::OAuth2);
    assert_eq!(acc.email, USER);
    assert_eq!(acc.display_name, "测试 Gmail");
    assert_eq!(acc.username, USER);
    assert_eq!(oauth_stages(&env.events), vec![OAuthStage::Waiting, OAuthStage::Exchanging, OAuthStage::Done]);
    // 换 token 用的是 authorization_code（PKCE 校验已在假 Google 内完成）
    assert_eq!(env.google.lock().unwrap().grants.first().map(String::as_str), Some("authorization_code"));
    // 同步：假 IMAP 只接受 XOAUTH2 令牌。expires_in=1 会触发 refresh_token 续期
    env.fake.add("INBOX", &msg_raw("Gmail 邮件", "a@example.com", "Message-ID: <g1@x>\r\n", "x"), &[]);
    env.engine.sync_account(&acc.id).await.unwrap();
    assert!(env.google.lock().unwrap().grants.iter().any(|g| g == "refresh_token"), "应使用 refresh token 续期");
    let inbox = env.engine.list_messages(&ListQuery { mailbox: MailboxRef::Role { role: FolderRole::Inbox, account_id: Some(acc.id.clone()) }, search: None, unread_only: false, offset: 0, limit: 10, threaded: false }).unwrap();
    assert_eq!(inbox.total, 1);
    assert!(matches!(env.engine.account_credential(&acc.id).await.unwrap(), Credential::XOAuth2(_)));
    // 同一邮箱不能重复添加
    let g = env.google.clone();
    let dup = env.engine.oauth_start("gmail", move |u| fake_browser(u, g.clone())).await.unwrap_err().to_string();
    assert_eq!(dup, "这个邮箱已经添加过了");
    // 授权码账号与 OAuth 账号不能互相切换登录方式
    let mut changed = acc.clone();
    changed.auth_type = AuthType::Password;
    assert!(env.engine.update_account(changed, None).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn oauth_sends_mail_over_xoauth2_smtp() {
    let env = oauth_env(3600).await;
    env.engine.start();
    let g = env.google.clone();
    let acc = env.engine.oauth_start("gmail", move |u| fake_browser(u, g.clone())).await.unwrap();
    let draft = Draft {
        account_id: acc.id.clone(),
        to: vec![Address { name: None, email: "to@example.com".into() }],
        subject: "OAuth 发信".into(),
        html: "<p>hi</p>".into(),
        ..Default::default()
    };
    env.engine.send(draft, Some(mail_core::now_ms())).unwrap();
    let fake = env.fake.clone();
    assert!(wait_until(|| !fake.sent().is_empty(), 15).await, "XOAUTH2 SMTP 发信失败");
    assert!(!env.fake.sent()[0].1.is_empty());
    assert_eq!(env.fake.sent()[0].0, vec!["to@example.com".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn oauth_refresh_rejected_reports_expired_authorization() {
    let env = oauth_env(1).await;
    let g = env.google.clone();
    let acc = env.engine.oauth_start("gmail", move |u| fake_browser(u, g.clone())).await.unwrap();
    env.google.lock().unwrap().refresh_invalid = true;
    let err = env.engine.sync_account(&acc.id).await.unwrap_err().to_string();
    assert_eq!(err, "Google 授权已失效，请在账号设置中重新授权");
}

#[tokio::test(flavor = "multi_thread")]
async fn oauth_cancel_stops_waiting_for_callback() {
    let env = oauth_env(3600).await;
    let eng = env.engine.clone();
    let task = tokio::spawn(async move { eng.oauth_start("gmail", |_| Ok(())).await });
    tokio::time::sleep(Duration::from_millis(400)).await;
    env.engine.oauth_cancel();
    let err = task.await.unwrap().unwrap_err().to_string();
    assert_eq!(err, "已取消 Google 授权");
    assert!(oauth_stages(&env.events).contains(&OAuthStage::Failed));
    // 取消后可以立刻再次授权（不会残留取消信号）
    let g = env.google.clone();
    let ok = env.engine.oauth_start("gmail", move |u| fake_browser(u, g.clone())).await;
    assert!(ok.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn oauth_callback_with_bad_state_is_ignored() {
    let env = oauth_env(3600).await;
    let eng = env.engine.clone();
    let g = env.google.clone();
    // 浏览器回调带错误的 state（另一个页面的请求）：忽略，直到正确的回调到来
    let task = tokio::spawn(async move {
        eng.oauth_start("gmail", move |u| {
            let port = url::Url::parse(&url::Url::parse(u).unwrap().query_pairs().find(|(k, _)| k == "redirect_uri").unwrap().1).unwrap().port().unwrap();
            tokio::spawn(async move {
                let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                s.write_all(b"GET /callback?code=evil&state=wrong HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
                let mut buf = vec![0u8; 1024];
                let _ = s.read(&mut buf).await;
            });
            fake_browser(u, g.clone())
        })
        .await
    });
    let acc = task.await.unwrap().unwrap();
    assert_eq!(acc.auth_type, AuthType::OAuth2);
}

#[test]
fn oauth_config_and_qq_code_helpers() {
    assert_eq!(mail_core::oauth::match_auth_code(" abcdefghijklmnop "), Some("abcdefghijklmnop".to_string()));
    assert_eq!(mail_core::oauth::match_auth_code("ABCDEFGHIJKLMNOP").as_deref(), Some("ABCDEFGHIJKLMNOP"));
    assert!(providers::list_providers().iter().any(|p| p.id == "gmail" && p.oauth_provider == Some(mail_core::model::OAuthProvider::Gmail)));
    assert!(providers::list_providers().iter().filter(|p| p.oauth_provider.is_some()).count() == 1);
}

// ---------------------------------------------------------------- 第三轮用例：按日期批量归档

/// 2026-06-01 00:00 UTC 的毫秒时间戳。
const JUN1_UTC_MS: i64 = 1_780_272_000_000;

/// 北京时间（+0800）6 月 `day` 日 0 点，用作日期范围边界。
fn cst_midnight(day: i64) -> i64 {
    JUN1_UTC_MS + (day - 1) * 86_400_000 - 8 * 3_600_000
}

/// 指定主题与日期（6 月 `day` 日 10:00 +0800）的邮件，Message-ID 为 <mid@x>。
fn raw_on(subject: &str, mid: &str, day: usize) -> String {
    msg_raw(subject, "bulk@example.com", &format!("Message-ID: <{mid}@x>\r\nDate: {day:02} Jun 2026 10:00:00 +0800\r\n"), "正文")
}

/// 第 i 封批量邮件：6 月 (1 + i % 28) 日，主题「批量{i}」。
fn bulk_raw(i: usize) -> String {
    raw_on(&format!("批量{i}"), &format!("bulk{i}"), day_of(i) as usize)
}

fn day_of(i: usize) -> i64 {
    (1 + i % 28) as i64
}

fn unified_inbox() -> MailboxRef {
    MailboxRef::Role { role: FolderRole::Inbox, account_id: None }
}

/// 把 n 封批量邮件放进服务器 INBOX 并同步到本地。首次同步只拉最近 300 封，所以每 300 封同步一次。
async fn seed_bulk(h: &Harness, n: usize) {
    for start in (0..n).step_by(300) {
        for i in start..(start + 300).min(n) {
            h.fake.add("INBOX", &bulk_raw(i), &[]);
        }
        h.engine.sync_account(&h.account.id).await.unwrap();
    }
}

/// 某个文件夹里所有邮件的主题（用来断言「移走的是哪些邮件」）。
fn subjects_in(fake: &Fake, folder: &str) -> BTreeSet<String> {
    let st = fake.state.lock().unwrap();
    st.folders[folder]
        .msgs
        .iter()
        .map(|m| {
            String::from_utf8_lossy(&m.raw)
                .lines()
                .find_map(|l| l.strip_prefix("Subject: "))
                .unwrap_or("")
                .to_string()
        })
        .collect()
}

fn subjects_expected(nums: &[usize]) -> BTreeSet<String> {
    nums.iter().map(|i| format!("批量{i}")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_moves_only_the_range_out_of_1000_mails() {
    let h = setup().await;
    seed_bulk(&h, 1000).await;
    assert_eq!(h.fake.uids("INBOX").len(), 1000);
    let range = DateRange { after: Some(cst_midnight(10)), before: Some(cst_midnight(20)), skip_pinned: false };
    // 6 月 10 日到 19 日（含）
    let expected: Vec<usize> = (0..1000).filter(|i| (10..20).contains(&day_of(*i))).collect();
    let n = expected.len();
    assert_eq!(h.engine.count_by_date(&unified_inbox(), &range).unwrap(), DateCount { count: n as i64, skipped_pinned: 0 });

    let res = h.engine.archive_by_date(&unified_inbox(), &range).await.unwrap();
    assert_eq!(res.moved, n as i64);
    assert!(res.undo_token.is_some());
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == n, 30).await, "按日期归档未到服务器");
    assert_eq!(subjects_in(&h.fake, "Archive"), subjects_expected(&expected));
    assert_eq!(h.fake.uids("INBOX").len(), 1000 - n);
    // 本地也已移出：收件箱视图的总数
    assert_eq!(h.engine.list_messages(&inbox_query(false)).unwrap().total as usize, 1000 - n);
    // 范围外的边界（6 月 9 日、20 日）还在收件箱
    let later = (0..1000).filter(|i| day_of(*i) >= 20).count() as i64;
    assert_eq!(h.engine.count_by_date(&unified_inbox(), &DateRange { after: Some(cst_midnight(20)), before: None, skip_pinned: false }).unwrap().count, later);
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_skips_pinned_and_snoozed_and_counts_them() {
    let h = setup().await;
    seed_bulk(&h, 60).await;
    let range = DateRange { after: Some(cst_midnight(10)), before: Some(cst_midnight(20)), skip_pinned: true };
    let in_range: Vec<usize> = (0..60).filter(|i| (10..20).contains(&day_of(*i))).collect();
    // 先记下每封的 id（稍后提醒的邮件会从收件箱视图消失）
    let all = h.engine.list_messages(&inbox_query(false)).unwrap().items;
    let id_of = |i: usize| all.iter().find(|m| m.subject == format!("批量{i}")).unwrap().id.clone();
    // 范围内 i%3==0 的置顶；范围内其余的前两封稍后提醒
    let pinned: Vec<usize> = in_range.iter().copied().filter(|i| i % 3 == 0).collect();
    let snoozed: Vec<usize> = in_range.iter().copied().filter(|i| i % 3 != 0).take(2).collect();
    let pinned_ids: Vec<String> = pinned.iter().map(|&i| id_of(i)).collect();
    let snoozed_ids: Vec<String> = snoozed.iter().map(|&i| id_of(i)).collect();
    h.engine.set_pinned(pinned_ids, true).unwrap();
    h.engine.snooze(snoozed_ids, 4_102_444_800_000).unwrap();

    // 稍后提醒一律不计；置顶按 skipPinned 计入 skippedPinned
    let remaining = in_range.len() - snoozed.len() - pinned.len();
    assert_eq!(
        h.engine.count_by_date(&unified_inbox(), &range).unwrap(),
        DateCount { count: remaining as i64, skipped_pinned: pinned.len() as i64 }
    );
    let no_skip = DateRange { skip_pinned: false, ..range.clone() };
    assert_eq!(
        h.engine.count_by_date(&unified_inbox(), &no_skip).unwrap(),
        DateCount { count: (in_range.len() - snoozed.len()) as i64, skipped_pinned: 0 }
    );

    let res = h.engine.archive_by_date(&unified_inbox(), &range).await.unwrap();
    assert_eq!(res.moved, remaining as i64);
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == remaining, 30).await, "归档未完成");
    let moved: Vec<usize> = in_range.iter().copied().filter(|i| !pinned.contains(i) && !snoozed.contains(i)).collect();
    assert_eq!(subjects_in(&h.fake, "Archive"), subjects_expected(&moved));
    // 置顶与稍后提醒的邮件仍在服务器收件箱里
    let inbox = subjects_in(&h.fake, "INBOX");
    for i in pinned.iter().chain(snoozed.iter()) {
        assert!(inbox.contains(&format!("批量{i}")), "批量{i} 不应被归档");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_undo_restores_all_1000_with_batched_search() {
    let h = setup().await;
    seed_bulk(&h, 1000).await;
    let all_range = DateRange { after: Some(cst_midnight(1)), before: Some(cst_midnight(29)), skip_pinned: false };
    let res = h.engine.archive_by_date(&unified_inbox(), &all_range).await.unwrap();
    assert_eq!(res.moved, 1000);
    let token = res.undo_token.expect("有撤销 token");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 1000 && fake.uids("INBOX").is_empty(), 30).await, "归档未完成");

    let searches_before = h.fake.count("UID SEARCH");
    h.engine.undo_move(&token).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("INBOX").len() == 1000 && fake.uids("Archive").is_empty(), 30).await, "撤销未完成");
    let all: Vec<usize> = (0..1000).collect();
    assert_eq!(subjects_in(&h.fake, "INBOX"), subjects_expected(&all));
    // 1000 个 Message-ID 每 50 个一次 OR 搜索，而不是每封一次
    assert_eq!(h.fake.count("UID SEARCH") - searches_before, 20);
    // 撤销后同步一次，本地视图应看到全部 1000 封
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(h.engine.list_messages(&inbox_query(false)).unwrap().total, 1000);
    // token 已用掉
    assert!(h.engine.undo_move(&token).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_unified_inbox_sends_each_account_to_its_own_archive() {
    let h = setup().await;
    let fake2 = Fake::start().await;
    let acc2 = h
        .engine
        .add_account(
            NewAccount {
                email: "second@example.com".into(),
                display_name: "第二个".into(),
                username: USER.into(),
                imap: fake2.account(true),
                smtp: fake2.account(false),
            },
            PASS.into(),
        )
        .await
        .expect("添加第二个账号");
    for i in 0..5 {
        h.fake.add("INBOX", &raw_on(&format!("甲{i}"), &format!("a{i}"), 12), &[]);
        fake2.add("INBOX", &raw_on(&format!("乙{i}"), &format!("b{i}"), 12), &[]);
    }
    h.engine.sync_account(&h.account.id).await.unwrap();
    h.engine.sync_account(&acc2.id).await.unwrap();
    assert_eq!(h.engine.list_messages(&inbox_query(false)).unwrap().total, 10);

    let range = DateRange { after: Some(cst_midnight(10)), before: Some(cst_midnight(20)), skip_pinned: false };
    let res = h.engine.archive_by_date(&unified_inbox(), &range).await.unwrap();
    assert_eq!(res.moved, 10);
    let (f1, f2) = (h.fake.clone(), fake2.clone());
    assert!(wait_until(|| f1.uids("Archive").len() == 5 && f2.uids("Archive").len() == 5, 30).await, "两个账号都应完成归档");
    let want1: BTreeSet<String> = (0..5).map(|i| format!("甲{i}")).collect();
    let want2: BTreeSet<String> = (0..5).map(|i| format!("乙{i}")).collect();
    assert_eq!(subjects_in(&h.fake, "Archive"), want1, "账号一的归档里只能有账号一的邮件");
    assert_eq!(subjects_in(&fake2, "Archive"), want2, "账号二的归档里只能有账号二的邮件");
    assert!(h.fake.uids("INBOX").is_empty() && fake2.uids("INBOX").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_creates_missing_archive_folder() {
    let h = setup().await;
    h.fake.state.lock().unwrap().folders.remove("Archive");
    seed_bulk(&h, 30).await;
    let res = h.engine.archive_by_date(&unified_inbox(), &DateRange { after: Some(cst_midnight(1)), before: Some(cst_midnight(29)), skip_pinned: false }).await.unwrap();
    assert_eq!(res.moved, 30);
    let fake = h.fake.clone();
    assert!(
        wait_until(|| fake.state.lock().unwrap().folders.get("&X1JoYw-").map(|f| f.msgs.len() == 30).unwrap_or(false), 30).await,
        "应在服务器上创建「归档」(&X1JoYw-) 并移入 30 封"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_sends_batched_uid_move_not_one_per_mail() {
    let all = DateRange { after: Some(cst_midnight(1)), before: Some(cst_midnight(29)), skip_pinned: false };
    // 服务器支持 MOVE：1000 封 = 2 条 UID MOVE（每批 500）
    let h = setup().await;
    seed_bulk(&h, 1000).await;
    let res = h.engine.archive_by_date(&unified_inbox(), &all).await.unwrap();
    assert_eq!(res.moved, 1000);
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 1000, 30).await, "归档未完成");
    assert_eq!(h.fake.count("UID MOVE"), 2, "1000 封应只发 2 条 UID MOVE");
    assert_eq!(h.fake.count("UID COPY"), 0);

    // 服务器不支持 MOVE：COPY + STORE \Deleted + EXPUNGE 也按批，每批一组
    let h2 = setup().await;
    h2.fake.disable_move();
    seed_bulk(&h2, 1000).await;
    let res = h2.engine.archive_by_date(&unified_inbox(), &all).await.unwrap();
    assert_eq!(res.moved, 1000);
    let fake = h2.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 1000 && fake.uids("INBOX").is_empty(), 30).await, "无 MOVE 的归档未完成");
    assert_eq!(h2.fake.count("UID MOVE"), 0);
    assert_eq!(h2.fake.count("UID COPY"), 2, "无 MOVE 时也应按 500 分批 COPY");
    assert_eq!(h2.fake.count("UID STORE"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_validates_the_range() {
    let h = setup().await;
    let none = DateRange::default();
    assert_eq!(h.engine.count_by_date(&unified_inbox(), &none).unwrap_err().to_string(), "请选择日期范围");
    let rev = DateRange { after: Some(cst_midnight(20)), before: Some(cst_midnight(10)), skip_pinned: false };
    assert_eq!(h.engine.archive_by_date(&unified_inbox(), &rev).await.unwrap_err().to_string(), "日期范围不对：开始日期要早于结束日期");
    // 范围内没有邮件：不是错误，返回 moved=0 且没有 token
    let empty = DateRange { after: Some(cst_midnight(10)), before: Some(cst_midnight(11)), skip_pinned: false };
    assert_eq!(h.engine.archive_by_date(&unified_inbox(), &empty).await.unwrap(), MoveResult { undo_token: None, moved: 0 });
}

// ---------------------------------------------------------------- 第三轮：归档一致性 / 撤销 / 重启重放

#[tokio::test(flavor = "multi_thread")]
async fn archive_without_uidplus_keeps_mail_when_foreign_deleted_mail_exists() {
    let h = setup().await;
    h.fake.disable_move();
    h.fake.disable_uidplus();
    let mine = h.fake.add("INBOX", &msg_raw("归档我", "a@example.com", "Message-ID: <nu1@x>\r\n", "x"), &[]);
    let foreign = h.fake.add("INBOX", &msg_raw("别人的待删", "b@example.com", "Message-ID: <nu2@x>\r\n", "y"), &["\\Deleted"]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h).iter().find(|m| m.subject == "归档我").expect("本地有这封").id.clone();
    h.engine.archive(vec![id]).await.unwrap();
    let events = h.events.clone();
    assert!(
        wait_until(|| events.0.lock().unwrap().iter().any(|e| matches!(e, Event::OpFailed(_))), 10).await,
        "没有 UIDPLUS 且有别人的 \\Deleted 邮件时应报错"
    );
    // 两封都还在收件箱：没有复制到归档，也没有用裸 EXPUNGE 误删别人的邮件
    assert!(h.fake.uids("INBOX").contains(&mine) && h.fake.uids("INBOX").contains(&foreign));
    assert!(h.fake.uids("Archive").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn count_and_archive_by_date_agree_inside_archive_folder() {
    let h = setup().await;
    seed_bulk(&h, 30).await;
    let range = DateRange { after: Some(cst_midnight(1)), before: Some(cst_midnight(29)), skip_pinned: false };
    let ids: Vec<String> = inbox_ids(&h).iter().take(5).map(|m| m.id.clone()).collect();
    let res = h.engine.archive(ids).await.unwrap();
    assert_eq!(res.moved, 5);
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 5, 10).await, "单条归档未完成");
    // 在「归档」视图里：归档里的邮件不计入，按日期归档也不会移动任何邮件
    let archive_view = MailboxRef::Role { role: FolderRole::Archive, account_id: None };
    assert_eq!(h.engine.count_by_date(&archive_view, &range).unwrap(), DateCount { count: 0, skipped_pinned: 0 });
    assert_eq!(h.engine.archive_by_date(&archive_view, &range).await.unwrap(), MoveResult { undo_token: None, moved: 0 });
    // 收件箱视图：统计数就是实际移动的封数
    let counted = h.engine.count_by_date(&unified_inbox(), &range).unwrap().count;
    assert_eq!(counted, 25);
    let moved = h.engine.archive_by_date(&unified_inbox(), &range).await.unwrap();
    assert_eq!(moved.moved, counted);
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_by_date_undo_reports_mail_that_cannot_be_moved_back() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("有ID一", "a@example.com", "Message-ID: <nid1@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("有ID二", "a@example.com", "Message-ID: <nid2@x>\r\n", "x"), &[]);
    h.fake.add("INBOX", &msg_raw("无ID", "a@example.com", "", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let range = DateRange { after: Some(cst_midnight(1)), before: Some(cst_midnight(29)), skip_pinned: false };
    let res = h.engine.archive_by_date(&unified_inbox(), &range).await.unwrap();
    assert_eq!(res.moved, 3);
    let token = res.undo_token.expect("有撤销 token");
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 3, 10).await, "归档未完成");
    h.engine.undo_move(&token).await.unwrap();
    let events = h.events.clone();
    assert!(
        wait_until(
            || events.0.lock().unwrap().iter().any(|e| matches!(e, Event::OpFailed(f) if f.message.contains("没有 Message-ID"))),
            10
        )
        .await,
        "没有移回的邮件必须报告，不能静默成功"
    );
    assert_eq!(h.fake.uids("INBOX").len(), 2);
    assert_eq!(h.fake.uids("Archive").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_right_after_archive_by_date_restores_everything() {
    let h = setup().await;
    seed_bulk(&h, 1000).await;
    let all_range = DateRange { after: Some(cst_midnight(1)), before: Some(cst_midnight(29)), skip_pinned: false };
    let res = h.engine.archive_by_date(&unified_inbox(), &all_range).await.unwrap();
    assert_eq!(res.moved, 1000);
    let token = res.undo_token.expect("有撤销 token");
    // 不等两批 UID MOVE 完成就撤销：撤销要等队列执行完，才能一次把 1000 封全部移回
    h.engine.undo_move(&token).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("INBOX").len() == 1000 && fake.uids("Archive").is_empty(), 30).await, "撤销未完成");
    assert!(h.engine.undo_move(&token).await.is_err(), "token 已用掉");
}

#[tokio::test(flavor = "multi_thread")]
async fn pending_remote_move_survives_restart() {
    let h = setup().await;
    let a = h.fake.add("INBOX", &msg_raw("重启前", "a@example.com", "Message-ID: <rp1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let id = inbox_ids(&h)[0].id.clone();
    // 模拟「本地行已删、远程移动还没做完就退出」：待执行记录已写入，服务器上的邮件仍在收件箱
    let st = h.engine.store();
    let snap = st.get_message(&id).unwrap().expect("本地有这封");
    st.put_pending_job("job-restart", &h.account.id, r#"{"kind":"path","path":"Archive"}"#, &[snap], 1).unwrap();
    st.delete_messages(&[id.clone()]).unwrap();
    assert!(inbox_ids(&h).is_empty());
    // 启动时重放：邮件应被移到归档，待执行记录随之清理
    h.engine.start();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Archive").len() == 1 && !fake.uids("INBOX").contains(&a), 15).await, "重启后应继续完成移动");
    assert!(wait_until(|| h.engine.store().list_pending_jobs().unwrap().is_empty(), 5).await, "完成后待执行记录应删除");
}


// ---------------------------------------------------------------- 命令行（100mail CLI）端到端

use mail_core::cli_support::{self, CliAccess, CliLevel, CliSession, Compose, FileSecrets, ListSpec, MemorySecrets};

/// 用假服务器添加一个账号（引擎会测试连接并写库），之后命令行会话从同一个数据目录读取。
async fn cli_add_account(fake: &Fake, dir: &std::path::Path, secrets: Arc<dyn Secrets>) -> Account {
    let engine = Engine::open(dir, secrets, Arc::new(Collect::default())).unwrap();
    let new = NewAccount {
        email: USER.into(),
        display_name: "测试".into(),
        username: USER.into(),
        imap: fake.account(true),
        smtp: fake.account(false),
    };
    engine.add_account(new, PASS.into()).await.expect("添加账号")
}

/// 写入授权后打开一个新的命令行会话（授权在每次执行时读取，和界面里的设置是同一份数据）。
fn cli_session(dir: &std::path::Path, secrets: Arc<dyn Secrets>, access: CliAccess) -> CliSession {
    let store = Store::open(dir.join("mail.db")).unwrap();
    cli_support::save_access(&store, &access).unwrap();
    drop(store);
    CliSession::open(dir, secrets).unwrap()
}

fn grant(accounts: Vec<String>, level: CliLevel) -> CliAccess {
    CliAccess { enabled: true, accounts, level }
}

fn list_inbox(s: &CliSession) -> Result<cli_support::Listing, mail_core::Error> {
    s.list(&ListSpec { account: None, folder: "inbox".into(), unread_only: false, limit: 20 })
}

fn id_of(l: &cli_support::Listing, subject: &str) -> String {
    l.items.iter().find(|m| m.subject == subject).map(|m| m.id.clone()).unwrap_or_else(|| panic!("找不到邮件 {subject}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_access_levels_and_end_to_end() {
    let fake = Fake::start().await;
    fake.add("INBOX", &msg_raw("周报", "boss@example.com", "Message-ID: <weekly-1@example.com>\r\n", "本周进度正常。"), &[]);
    fake.add("INBOX", &msg_raw("合同确认", "client@example.com", "Message-ID: <contract-1@example.com>\r\n", "请确认附件里的合同。"), &[]);
    let dir = tempfile::tempdir().unwrap();
    let mem = Arc::new(MemorySecrets::default());
    let secrets: Arc<dyn Secrets> = mem.clone();
    let acc = cli_add_account(&fake, dir.path(), secrets.clone()).await;

    // 1. 默认关闭：任何命令都拒绝，并告诉用户去哪里开启
    let s = cli_session(dir.path(), secrets.clone(), CliAccess::default());
    let err = list_inbox(&s).unwrap_err().to_string();
    assert!(err.contains("尚未开启") && err.contains("设置 → AI 智能体"), "{err}");

    // 2. 开启但没有共享账号：提示去勾选
    let s = cli_session(dir.path(), secrets.clone(), grant(vec![], CliLevel::Send));
    let err = list_inbox(&s).unwrap_err().to_string();
    assert!(err.contains("还没有共享任何账号"), "{err}");

    // 3. 只读：查看、搜索、读正文可以；整理和发送被拒绝。先用「可整理」档同步一次（新账号本地还没有邮件）
    let s = cli_session(dir.path(), secrets.clone(), grant(vec![acc.id.clone()], CliLevel::Organize));
    // 首次同步前：列表为空，但必须带提示（不能让 AI 误以为收件箱是空的）
    let before_sync = list_inbox(&s).unwrap();
    assert_eq!(before_sync.total, 0);
    assert!(before_sync.notices.iter().any(|n| n.contains("还没有同步过")), "{:?}", before_sync.notices);
    assert_eq!(s.sync(None).await.unwrap().len(), 1);
    assert!(list_inbox(&s).unwrap().notices.is_empty(), "同步后不应再提示");
    let s = cli_session(dir.path(), secrets.clone(), grant(vec![acc.id.clone()], CliLevel::Read));
    let shared = s.shared_accounts().unwrap();
    assert_eq!(shared.len(), 1);
    let inbox = list_inbox(&s).unwrap();
    assert_eq!(inbox.total, 2);
    let weekly = id_of(&inbox, "周报");
    let contract = id_of(&inbox, "合同确认");
    let found = s.search("from:boss@example.com", None, 10).unwrap();
    assert_eq!(found.items.len(), 1);
    assert_eq!(found.items[0].subject, "周报");
    let detail = s.show(&weekly).await.unwrap();
    assert_eq!(detail.summary.thread_count, inbox.items.iter().find(|m| m.subject == "周报").unwrap().thread_count);
    assert!(detail.text.clone().unwrap_or_default().contains("本周进度正常"));
    // 读正文不改变已读状态（服务器上仍然没有 \Seen）
    assert!(!fake.flags("INBOX", uid_of(&weekly)).contains("\\Seen"));
    let err = s.authorize_message(&contract, CliLevel::Send).unwrap_err().to_string();
    assert!(err.contains("权限不足") && err.contains("可发送"), "{err}");
    let err = s.archive(&[contract.clone()]).await.unwrap_err().to_string();
    assert!(err.contains("权限不足") && err.contains("可整理") && err.contains("设置 → AI 智能体"), "{err}");
    let err = s.mark(&[contract.clone()], true).await.unwrap_err().to_string();
    assert!(err.contains("权限不足"), "{err}");
    let c = Compose { from: acc.email.clone(), to: vec!["to@example.com".into()], subject: "x".into(), body: "x".into(), ..Default::default() };
    let err = s.send(&c, false).await.unwrap_err().to_string();
    assert!(err.contains("权限不足") && err.contains("可发送"), "{err}");
    assert!(fake.sent().is_empty());

    // 4. 不在共享列表里的账号：拒绝（即使写的是邮箱）
    let s0 = cli_session(dir.path(), secrets.clone(), grant(vec![], CliLevel::Send));
    let err = s0.search("周报", Some(&acc.email), 5).unwrap_err().to_string();
    assert!(err.contains("没有共享给命令行"), "{err}");
    let err = s0.search("周报", Some("nobody@example.com"), 5).unwrap_err().to_string();
    assert!(err.contains("找不到账号"), "{err}");

    // 5. 可整理：归档、标已读、同步；发送仍被拒绝
    let s = cli_session(dir.path(), secrets.clone(), grant(vec![acc.id.clone()], CliLevel::Organize));
    assert_eq!(s.archive(&[contract.clone()]).await.unwrap(), 1);
    let f = fake.clone();
    assert!(wait_until(|| f.uids("Archive").len() == 1, 5).await, "归档没有到服务器");
    assert_eq!(s.mark(&[weekly.clone()], true).await.unwrap(), 1);
    let f = fake.clone();
    let uid = uid_of(&weekly);
    assert!(wait_until(|| f.flags("INBOX", uid).contains("\\Seen"), 5).await, "已读没有同步到服务器");
    assert_eq!(s.sync(None).await.unwrap().len(), 1);
    let err = s.send(&c, false).await.unwrap_err().to_string();
    assert!(err.contains("权限不足"), "{err}");
    // 归档后列表里只剩周报
    let inbox = list_inbox(&s).unwrap();
    assert_eq!(inbox.items.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), vec!["周报"]);

    // 6. 可发送：真正经 SMTP 发出（假服务器收到），进入已发送；草稿只存本地；回复带引用
    let s = cli_session(dir.path(), secrets.clone(), grant(vec![acc.id.clone()], CliLevel::Send));
    let c = Compose {
        from: acc.email.clone(),
        to: vec!["friend@example.com".into()],
        subject: "CLI 测试".into(),
        body: "你好，这是命令行发的。".into(),
        ..Default::default()
    };
    let out = s.send(&c, false).await.unwrap();
    assert!(out.sent && out.draft_id.is_none());
    assert_eq!(fake.sent().len(), 1);
    assert!(fake.sent()[0].0.iter().any(|r| r == "friend@example.com"));
    assert_eq!(fake.uids("Sent Messages").len(), 1, "发出的邮件没有进入已发送");
    // 已发送副本必须带 \Seen（APPEND 的标志列表要用括号包起来，否则严格服务器会拒绝）
    let sent_uid = fake.uids("Sent Messages")[0];
    assert!(fake.flags("Sent Messages", sent_uid).contains("\\Seen"), "已发送副本没有 \\Seen");
    let out = s.send(&c, true).await.unwrap();
    assert!(!out.sent);
    assert!(out.draft_id.is_some());
    assert!(fake.uids("Drafts").is_empty(), "草稿只存本地，不应上传服务器草稿箱");
    let weekly_reply = s.reply(&weekly, false, "收到，谢谢。", false).await.unwrap();
    assert!(weekly_reply.sent);
    assert_eq!(fake.sent().len(), 2);
    let h = mail_core::mime::parse_headers(&fake.sent()[1].1);
    assert_eq!(h.subject, "Re: 周报");
    assert!(h.in_reply_to.is_some(), "回复缺少 In-Reply-To");
    // 没有收件人、地址格式不对：报中文错误
    let empty = Compose { from: acc.email.clone(), subject: "x".into(), body: "x".into(), ..Default::default() };
    assert!(s.send(&empty, false).await.unwrap_err().to_string().contains("收件人"));
    let bad = Compose { to: vec!["not-an-address".into()], ..empty.clone() };
    assert!(s.send(&bad, false).await.unwrap_err().to_string().contains("收件人地址不对"));
    assert_eq!(fake.sent().len(), 2, "失败的发送不应该发出任何邮件");
}

/// 服务器 UID：邮件 id 形如 `账号:路径|uid`。
fn uid_of(id: &str) -> u32 {
    id.rsplit('|').next().unwrap().parse().unwrap()
}

#[test]
fn file_secrets_round_trip_uses_vault_key_format() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secrets.json");
    let s = FileSecrets::open(&path).unwrap();
    s.set("acc-1", "pw-1").unwrap();
    s.set_refresh_token("acc-1", "rt-1").unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.contains("\"pw:acc-1\"") && raw.contains("\"rt:acc-1\""), "{raw}");
    let again = FileSecrets::open(&path).unwrap();
    assert_eq!(again.get("acc-1").unwrap().as_deref(), Some("pw-1"));
    assert_eq!(again.get_refresh_token("acc-1").unwrap().as_deref(), Some("rt-1"));
    again.delete("acc-1").unwrap();
    assert!(FileSecrets::open(&path).unwrap().get("acc-1").unwrap().is_none());
}

/// 演示用（不随 cargo test 运行）：起假服务器 + 临时数据目录，保持运行，供 100mail CLI 命令行演示。
/// 运行：MAIL100_DEMO_DIR=/tmp/xxx cargo test -p mail-core --test fake_server cli_demo_serve -- --ignored --nocapture
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn cli_demo_serve() {
    let dir = std::path::PathBuf::from(std::env::var_os("MAIL100_DEMO_DIR").expect("需要设置 MAIL100_DEMO_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    let fake = Fake::start().await;
    fake.add("INBOX", &msg_raw("周报", "boss@example.com", "", "本周进度正常，周五前把接口文档发我。"), &[]);
    fake.add("INBOX", &msg_raw("合同确认", "client@example.com", "", "请确认附件里的合同条款。"), &[]);
    fake.add("INBOX", &msg_raw("会议邀请", "hr@example.com", "", "周四下午 3 点评审会议室预订。"), &[]);
    let file_secrets: Arc<dyn Secrets> = Arc::new(FileSecrets::open(&dir.join("secrets.json")).unwrap());
    cli_add_account(&fake, &dir.join("data"), file_secrets).await;
    std::fs::write(dir.join("ports.txt"), format!("imap 127.0.0.1:{} smtp 127.0.0.1:{}\n", fake.imap_port, fake.smtp_port)).unwrap();
    println!("假服务器已就绪：imap {} smtp {}", fake.imap_port, fake.smtp_port);
    tokio::time::sleep(Duration::from_secs(3 * 60 * 60)).await;
    drop(fake);
}

/// 演示用（替代界面里「设置 → AI 智能体」的开关）：写入授权。
/// 环境变量：MAIL100_DEMO_DIR、MAIL100_DEMO_LEVEL（read / organize / send）、MAIL100_DEMO_ENABLE（1 开启，0 关闭）。
#[test]
#[ignore]
fn cli_demo_grant() {
    let dir = std::path::PathBuf::from(std::env::var_os("MAIL100_DEMO_DIR").expect("需要设置 MAIL100_DEMO_DIR"));
    let level = match std::env::var("MAIL100_DEMO_LEVEL").unwrap_or_else(|_| "read".into()).as_str() {
        "organize" => CliLevel::Organize,
        "send" => CliLevel::Send,
        _ => CliLevel::Read,
    };
    let enable = std::env::var("MAIL100_DEMO_ENABLE").map(|v| v == "1").unwrap_or(true);
    let store = Store::open(dir.join("data/mail.db")).unwrap();
    let accounts: Vec<String> = store.list_accounts().unwrap().into_iter().map(|a| a.id).collect();
    cli_support::save_access(&store, &CliAccess { enabled: enable, accounts, level }).unwrap();
    println!("授权已写入：enabled={enable} level={level:?}");
}

// ---------------------------------------------------------------- 通知：mail://new-mail 事件

/// 刚到的收件箱邮件（1 小时内），会参与新邮件通知。
fn add_recent(h: &Harness, raw: &str, flags: &[&str]) -> u32 {
    h.fake.add_at("INBOX", raw, flags, &internal_date_hours_ago(1))
}

/// `hours_ago` 小时前的时间，IMAP INTERNALDATE 格式（英文月份缩写）。
fn internal_date_hours_ago(hours_ago: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::hours(hours_ago)).format("%d-%b-%Y %H:%M:%S +0000").to_string()
}

fn new_mail_events(h: &Harness) -> Vec<NewMailEvent> {
    h.events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            Event::NewMail(n) => Some(n.clone()),
            _ => None,
        })
        .collect()
}

/// 收件箱先放一封已读旧邮件并同步一次，之后的同步才是“非首次同步”，才会发新邮件事件。
async fn seed_inbox(h: &Harness) {
    h.fake.add("INBOX", &msg_raw("种子", "seed@example.com", "Message-ID: <seed@x>\r\n", "x"), &["\\Seen"]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    h.events.0.lock().unwrap().clear();
}

#[tokio::test(flavor = "multi_thread")]
async fn read_and_stale_mail_do_not_trigger_new_mail_event() {
    let h = setup().await;
    seed_inbox(&h).await;
    add_recent(&h, &msg_raw("新未读", "a@example.com", "Message-ID: <n1@x>\r\n", "x"), &[]);
    add_recent(&h, &msg_raw("已读", "b@example.com", "Message-ID: <n2@x>\r\n", "x"), &["\\Seen"]);
    h.fake.add_at("INBOX", &msg_raw("旧未读", "c@example.com", "Message-ID: <n3@x>\r\n", "x"), &[], &internal_date_hours_ago(7));
    h.engine.sync_account(&h.account.id).await.unwrap();
    let evs = new_mail_events(&h);
    assert_eq!(evs.len(), 1, "只应有一次新邮件事件");
    assert_eq!(evs[0].count, 1, "已读邮件和超过 6 小时的旧邮件都不计入通知");
    let subjects: Vec<&str> = evs[0].items.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, vec!["新未读"], "items 只含真正要通知的邮件");
    assert_eq!(inbox_ids(&h).len(), 4, "已读和旧邮件照常入库，只是不通知");
}

#[tokio::test(flavor = "multi_thread")]
async fn new_mail_items_are_newest_three_by_date() {
    let h = setup().await;
    seed_inbox(&h).await;
    // UID 顺序与日期顺序故意打乱：items 必须按邮件日期从新到旧排，而不是按 UID
    for d in [3, 1, 5, 2, 4] {
        let hdr = format!("Date: {d:02} Dec 2026 09:00:00 +0000\r\nMessage-ID: <day{d}@x>\r\n");
        add_recent(&h, &msg_raw(&format!("第{d}天"), "a@example.com", &hdr, "x"), &[]);
    }
    h.engine.sync_account(&h.account.id).await.unwrap();
    let evs = new_mail_events(&h);
    assert_eq!(evs.len(), 1, "一次同步只发一个事件");
    let ev = &evs[0];
    assert_eq!(ev.count, 5, "count 仍是总数");
    assert!(ev.items.len() <= 3, "items 最多 3 封");
    let subjects: Vec<&str> = ev.items.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, vec!["第5天", "第4天", "第3天"], "items 按日期从新到旧");
    assert_eq!(ev.latest.subject, "第5天", "latest 是最新的一封");
}

#[tokio::test(flavor = "multi_thread")]
async fn new_mail_items_hold_all_when_two_or_fewer() {
    let h = setup().await;
    seed_inbox(&h).await;
    add_recent(&h, &msg_raw("甲", "a@example.com", "Message-ID: <q1@x>\r\n", "x"), &[]);
    add_recent(&h, &msg_raw("乙", "b@example.com", "Message-ID: <q2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let evs = new_mail_events(&h);
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].count, 2);
    assert_eq!(evs[0].items.len(), 2, "不足 3 封时 items 全部给出");
}

// ---------------------------------------------------------------- 第 37 节：账号停用；第 38 节：收件规则

fn rule_cond(domain: Option<&str>, subject: Option<&str>) -> RuleConditions {
    RuleConditions { from_address: None, from_domain: domain.map(Into::into), subject_contains: subject.map(Into::into) }
}

fn folder_action(path: &str) -> RuleAction {
    RuleAction::Folder { path: path.into() }
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_account_is_hidden_everywhere_and_comes_back_on_enable() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("停用前的邮件", "a@example.com", "Message-ID: <en1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(inbox_ids(&h).len(), 1);

    let acc = h.engine.set_account_enabled(&h.account.id, false).unwrap();
    assert!(!acc.enabled);
    // 本地邮件和账号保留，但收件箱聚合、搜索、按日期统计都不包含它
    assert!(inbox_ids(&h).is_empty(), "收件箱聚合不应包含停用账号");
    let found = h
        .engine
        .list_messages(&ListQuery {
            mailbox: MailboxRef::Everything { account_id: None },
            search: Some("停用前".into()),
            unread_only: false,
            offset: 0,
            limit: 50,
            threaded: false,
        })
        .unwrap();
    assert!(found.items.is_empty(), "搜索不应包含停用账号");
    let range = DateRange { before: Some(chrono::Utc::now().timestamp_millis() + 86_400_000), after: None, skip_pinned: false };
    assert_eq!(h.engine.count_by_date(&unified_inbox(), &range).unwrap().count, 0, "按日期统计不含停用账号");
    assert_eq!(h.engine.list_accounts().unwrap().len(), 1, "账号本身还在设置里");

    // 停用期间的同步不拉新邮件
    h.fake.add("INBOX", &msg_raw("停用期间的邮件", "b@example.com", "Message-ID: <en2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(h.engine.store().folder_uids(&folder_id(&h.account, "INBOX")).unwrap().len(), 1, "停用期间不应拉取新邮件");

    // 重新启用：立即可见，新邮件也能拉到
    h.engine.set_account_enabled(&h.account.id, true).unwrap();
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(inbox_ids(&h).len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_account_loop_stays_idle_until_enabled() {
    let h = setup().await;
    h.engine.set_account_enabled(&h.account.id, false).unwrap();
    h.fake.add("INBOX", &msg_raw("后台循环", "a@example.com", "Message-ID: <loop1@x>\r\n", "x"), &[]);
    h.engine.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(inbox_ids(&h).is_empty(), "停用时后台循环不应同步");
    h.engine.set_account_enabled(&h.account.id, true).unwrap();
    assert!(wait_until(|| inbox_ids(&h).len() == 1, 10).await, "启用后应立即同步");
}

/// 同步途中停用或退出软件，会把「同步中」留在库里；停用的账号不再同步，得主动清掉，否则刷新图标一直转。
#[tokio::test(flavor = "multi_thread")]
async fn disabled_account_does_not_stay_syncing() {
    let h = setup().await;
    let status = || h.engine.list_accounts().unwrap()[0].status;
    let mut acc = h.engine.list_accounts().unwrap().remove(0);
    acc.enabled = false;
    acc.status = AccountStatus::Syncing;
    h.engine.store().put_account(&acc).unwrap();
    h.engine.start();
    assert!(wait_until(|| status() == AccountStatus::Ok, 5).await, "启动后应清掉停用账号残留的「同步中」");
    assert!(!h.engine.list_accounts().unwrap()[0].enabled, "账号仍是停用");
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_refuses_disabled_account_even_when_shared() {
    let fake = Fake::start().await;
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn Secrets> = Arc::new(MemSecrets::default());
    let acc = cli_add_account(&fake, dir.path(), secrets.clone()).await;
    fake.add("INBOX", &msg_raw("命令行邮件", "a@example.com", "Message-ID: <cli-dis@x>\r\n", "x"), &[]);
    let s = cli_session(dir.path(), secrets.clone(), grant(vec![acc.id.clone()], CliLevel::Read));
    s.engine().sync_account(&acc.id).await.unwrap();
    assert_eq!(list_inbox(&s).unwrap().items.len(), 1);
    s.engine().set_account_enabled(&acc.id, false).unwrap();
    assert!(list_inbox(&s).is_err(), "停用的账号即使共享也不能读");
    assert!(s.shared_accounts().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_moves_new_mail_to_folder_and_leaves_others() {
    let h = setup().await;
    let saved = h.engine.add_rule(rule_cond(Some("build.com"), Some("打包失败")), folder_action("Builds"), None, false).await.unwrap();
    assert_eq!(saved.affected, 0);
    let hit = h.fake.add("INBOX", &msg_raw("Run 打包失败 #12", "ci@build.com", "Message-ID: <r1@x>\r\n", "x"), &[]);
    let miss = h.fake.add("INBOX", &msg_raw("Run 打包失败 #13", "ci@other.com", "Message-ID: <r2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Builds").len() == 1 && !fake.uids("INBOX").contains(&hit), 10).await, "命中的应移到 Builds");
    assert!(fake.uids("INBOX").contains(&miss), "没命中的留在收件箱");
    let subjects: Vec<String> = inbox_ids(&h).into_iter().map(|m| m.subject).collect();
    assert_eq!(subjects, vec!["Run 打包失败 #13".to_string()]);
    assert!(wait_until(|| h.engine.list_rules().unwrap()[0].hits == 1, 5).await, "命中次数 +1");
    assert!(h.engine.list_rules().unwrap()[0].last_hit_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_applies_to_already_received_mail_in_batch() {
    let h = setup().await;
    for i in 0..3 {
        h.fake.add("INBOX", &msg_raw(&format!("旧打包失败{i}"), "ci@build.com", &format!("Message-ID: <old{i}@x>\r\n"), "x"), &[]);
    }
    h.fake.add("INBOX", &msg_raw("别的通知", "ci@build.com", "Message-ID: <old9@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let cond = rule_cond(Some("build.com"), Some("打包失败"));
    assert_eq!(h.engine.preview_rule(&cond, None).unwrap(), 3, "预览：已收到的命中 3 封");
    let res = h.engine.add_rule(cond.clone(), folder_action("Builds"), None, true).await.unwrap();
    assert_eq!(res.affected, 3);
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Builds").len() == 3 && fake.uids("INBOX").len() == 1, 15).await, "3 封应全部移走");
    assert!(wait_until(|| h.engine.list_rules().unwrap()[0].hits == 3, 10).await, "命中次数只计服务器处理成功的");
    assert_eq!(inbox_ids(&h).len(), 1);
    assert_eq!(h.engine.preview_rule(&cond, None).unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_conditions_all_must_match_and_block_comes_first() {
    let h = setup().await;
    h.engine.add_block_rule("spam@build.com", None).unwrap();
    h.engine.add_rule(rule_cond(Some("build.com"), Some("failed")), folder_action("Builds"), None, false).await.unwrap();
    let ok = h.fake.add("INBOX", &msg_raw("Build failed", "ci@build.com", "Message-ID: <c1@x>\r\n", "x"), &[]);
    let no_subject = h.fake.add("INBOX", &msg_raw("Build ok", "ci@build.com", "Message-ID: <c2@x>\r\n", "x"), &[]);
    let no_domain = h.fake.add("INBOX", &msg_raw("Build failed", "ci@other.net", "Message-ID: <c3@x>\r\n", "x"), &[]);
    let blocked = h.fake.add("INBOX", &msg_raw("Build failed", "spam@build.com", "Message-ID: <c4@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Builds").len() == 1 && fake.uids("Deleted Messages").len() == 1, 10).await);
    let inbox = fake.uids("INBOX");
    assert!(inbox.contains(&no_subject) && inbox.contains(&no_domain), "条件不全满足的留在收件箱");
    assert!(!inbox.contains(&ok) && !inbox.contains(&blocked));
    assert_eq!(inbox_ids(&h).len(), 2);
    // 先屏蔽：被屏蔽的邮件进废纸篓，不会再被规则移到 Builds
    assert_eq!(fake.uids("Builds").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_mark_read_archive_and_new_folder_name_is_encoded() {
    let h = setup().await;
    h.engine.add_rule(rule_cond(None, Some("本周周报")), RuleAction::MarkRead, None, false).await.unwrap();
    h.engine.add_rule(rule_cond(Some("hr.com"), None), RuleAction::Archive, None, false).await.unwrap();
    let saved = h
        .engine
        .add_rule(rule_cond(None, Some("打包")), RuleAction::NewFolder { name: "打包失败".into() }, None, false)
        .await
        .unwrap();
    let encoded = mail_core::imap::encode_mailbox_name("打包失败");
    assert_eq!(saved.rule.action, RuleAction::Folder { path: encoded.clone() }, "新文件夹存进库的是编码后的路径");
    assert!(h.fake.state.lock().unwrap().folders.contains_key(&encoded), "新文件夹应已在服务器上创建");

    let weekly = h.fake.add("INBOX", &msg_raw("本周周报", "a@example.com", "Message-ID: <w1@x>\r\n", "x"), &[]);
    let hr = h.fake.add("INBOX", &msg_raw("入职须知", "hr@hr.com", "Message-ID: <w2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let fake = h.fake.clone();
    // 服务器上已有名为 Archive 的归档文件夹，规则应解析到它（不另建「归档」）
    assert!(wait_until(|| fake.uids("Archive").len() == 1, 10).await, "hr.com 的邮件应归档");
    assert!(!fake.uids("INBOX").contains(&hr));
    // 标已读：留在收件箱，服务器和本地都是已读
    assert!(fake.uids("INBOX").contains(&weekly));
    assert!(fake.flags("INBOX", weekly).contains("\\Seen"), "服务器上应标为已读");
    assert!(inbox_ids(&h).iter().any(|m| m.subject == "本周周报" && m.seen), "本地也应是已读");
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_move_failure_keeps_mail_in_inbox_and_next_sync_retries() {
    let h = setup().await;
    h.engine.add_rule(rule_cond(None, Some("重试")), folder_action("Retry"), None, false).await.unwrap();
    let uid = h.fake.add("INBOX", &msg_raw("重试一下", "a@example.com", "Message-ID: <f1@x>\r\n", "x"), &[]);
    h.fake.fail_moves(true);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(h.fake.uids("INBOX").contains(&uid), "移动失败：邮件仍在服务器收件箱");
    assert!(h.fake.uids("Retry").is_empty());
    assert!(
        h.events.0.lock().unwrap().iter().any(|e| matches!(e, Event::OpFailed(_))),
        "应发 mail://op-failed 提示用户"
    );
    assert!(inbox_ids(&h).is_empty(), "失败的邮件不入本地库，游标也退回到它之前");
    h.fake.fail_moves(false);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| fake.uids("Retry").len() == 1 && !fake.uids("INBOX").contains(&uid), 10).await, "下次同步应重新处理，不能漏");
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_crud_validation_pause_and_remove() {
    let h = setup().await;
    assert!(h.engine.add_rule(RuleConditions::default(), RuleAction::Trash, None, false).await.is_err(), "没有条件");
    assert!(h.engine.add_rule(rule_cond(None, Some("x")), folder_action("INBOX"), None, false).await.is_err(), "不能移到收件箱");
    assert!(h.engine.add_rule(rule_cond(None, Some("x")), RuleAction::Trash, Some("missing".into()), false).await.is_err());
    let rule = h.engine.add_rule(rule_cond(Some("news.com"), None), RuleAction::Trash, None, false).await.unwrap().rule;

    // 暂停：不执行
    let mut paused = rule.clone();
    paused.enabled = false;
    h.engine.update_rule(paused, false).await.unwrap();
    let kept = h.fake.add("INBOX", &msg_raw("周刊一", "a@news.com", "Message-ID: <u1@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert!(h.fake.uids("INBOX").contains(&kept), "暂停的规则不执行");

    // 编辑并启用：改成按主题匹配
    let mut edited = rule.clone();
    edited.enabled = true;
    edited.conditions = rule_cond(None, Some("周刊"));
    edited.action = RuleAction::Trash;
    let res = h.engine.update_rule(edited, false).await.unwrap();
    assert_eq!(res.rule.hits, 0, "编辑不清空命中次数");
    let moved = h.fake.add("INBOX", &msg_raw("周刊二", "b@other.org", "Message-ID: <u2@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let fake = h.fake.clone();
    assert!(wait_until(|| !fake.uids("INBOX").contains(&moved), 10).await, "编辑后按新条件执行");

    h.engine.remove_rule(&rule.id).unwrap();
    assert!(h.engine.list_rules().unwrap().is_empty());
    assert!(h.engine.remove_rule(&rule.id).is_err());
}

// ---------------------------------------------------------------- UID 稀疏的服务器（163 等）

fn sent_ids(h: &Harness) -> Vec<MessageSummary> {
    let q = ListQuery { mailbox: MailboxRef::Role { role: FolderRole::Sent, account_id: None }, search: None, unread_only: false, offset: 0, limit: 500, threaded: false };
    h.engine.list_messages(&q).unwrap().items
}

/// 往已发送里放 n 封、每封之间 UID 跳 gap（163 的已发送 UID 像 1555060760 这样稀疏）
fn add_sparse_sent(h: &Harness, n: usize, gap: u32, tag: &str) {
    for i in 0..n {
        h.fake.skip_uids("Sent Messages", gap);
        h.fake.add("Sent Messages", &msg_raw(&format!("{tag}{i}"), "tester@example.com", &format!("Message-ID: <{tag}{i}@x>\r\n"), "x"), &["\\Seen"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sparse_uids_first_sync_gets_recent_messages() {
    let h = setup().await;
    // 原来按「UIDNEXT 往前 300 个 UID」取，范围里只有最后一封；按 25 个 UID 一批拉要几千次 FETCH
    add_sparse_sent(&h, 8, 20_000, "s");
    let before = h.fake.count("UID FETCH");
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(sent_ids(&h).len(), 8, "已发送应同步到全部 8 封");
    let fetches = h.fake.count("UID FETCH") - before;
    assert!(fetches < 20, "UID 稀疏时不该按 UID 范围一批批空拉：{fetches} 次 UID FETCH");

    // 之后新发的（UID 又跳了一大段）也要很快拉到
    add_sparse_sent(&h, 2, 50_000, "n");
    let before = h.fake.count("UID FETCH");
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(sent_ids(&h).len(), 10);
    let fetches = h.fake.count("UID FETCH") - before;
    assert!(fetches < 20, "增量同步也不该空拉：{fetches} 次 UID FETCH");
}

#[tokio::test(flavor = "multi_thread")]
async fn sparse_uids_backfill_once_for_folders_synced_by_old_version() {
    let h = setup().await;
    add_sparse_sent(&h, 6, 20_000, "b");
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(sent_ids(&h).len(), 6);
    // 模拟老版本同步过的状态：游标已经在最后，本地却没有邮件；也没做过补拉
    let fid = folder_id(&h.account, "Sent Messages");
    let last = *h.fake.uids("Sent Messages").last().unwrap();
    h.engine.store().clear_folder(&fid).unwrap();
    h.engine.store().update_folder_sync(&fid, 1000, last).unwrap();
    assert_eq!(sent_ids(&h).len(), 0);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(sent_ids(&h).len(), 6, "应补拉回最近的邮件");
    // 服务器上有、本地没有的，之后每轮都会在后台补回来（不再只补一次）
    h.engine.store().clear_folder(&fid).unwrap();
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(sent_ids(&h).len(), 6, "本地缺的旧邮件会在后台补齐");
}

#[tokio::test(flavor = "multi_thread")]
async fn dense_uids_still_sync_by_range() {
    let h = setup().await;
    for i in 0..30 {
        h.fake.add("INBOX", &msg_raw(&format!("连续{i}"), "a@example.com", &format!("Message-ID: <d{i}@x>\r\n"), "x"), &[]);
    }
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(inbox_ids(&h).len(), 30);
    h.fake.add("INBOX", &msg_raw("新邮件", "a@example.com", "Message-ID: <d-new@x>\r\n", "x"), &[]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(inbox_ids(&h).len(), 31);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_user_folder() {
    let h = setup().await;
    h.engine.sync_account(&h.account.id).await.unwrap();
    let f = h.engine.create_folder(&h.account.id, " 项目资料 ").await.unwrap();
    assert_eq!(f.name, "项目资料");
    assert_eq!(f.role, FolderRole::Other);
    // 服务器上按修改版 UTF-7 建好
    assert!(h.fake.state.lock().unwrap().folders.contains_key(&mail_core::imap::encode_mailbox_name("项目资料")));
    // 本地马上能看到；同步一轮后还在、名字正确
    assert!(h.engine.list_folders(Some(&h.account.id)).unwrap().iter().any(|x| x.name == "项目资料"));
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(h.engine.list_folders(Some(&h.account.id)).unwrap().iter().filter(|x| x.name == "项目资料").count(), 1);
    // 重名、空名、非法字符都拒绝
    assert!(h.engine.create_folder(&h.account.id, "项目资料").await.is_err());
    assert!(h.engine.create_folder(&h.account.id, "  ").await.is_err());
    assert!(h.engine.create_folder(&h.account.id, "a/b").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn contacts_list_and_with_search() {
    let h = setup().await;
    h.fake.add("INBOX", &msg_raw("一", "张三 <zhang@example.com>", "Message-ID: <c1@x>\r\n", "1"), &[]);
    h.fake.add("INBOX", &msg_raw("二", "张三 <zhang@example.com>", "Message-ID: <c2@x>\r\n", "2"), &[]);
    h.fake.add("INBOX", &msg_raw("三", "李四 <li@example.com>", "Message-ID: <c3@x>\r\n", "3"), &[]);
    // 自己发给张三的（已发送里）
    h.fake.add(
        "Sent Messages",
        "From: tester@example.com\r\nTo: 张三 <zhang@example.com>\r\nSubject: 回复张三\r\nMessage-ID: <c4@x>\r\nDate: Mon, 01 Jun 2026 11:00:00 +0800\r\n\r\nhi\r\n",
        &["\\Seen"],
    );
    h.engine.sync_account(&h.account.id).await.unwrap();
    let all = h.engine.list_contacts("").unwrap();
    let zhang = all.iter().position(|c| c.email == "zhang@example.com").expect("张三在通讯录里");
    let li = all.iter().position(|c| c.email == "li@example.com").expect("李四在通讯录里");
    assert!(zhang < li, "往来多的排前面");
    assert_eq!(all[zhang].name.as_deref(), Some("张三"));
    assert_eq!(all[zhang].count, 3, "收到 2 封 + 已发送里发给他 1 封");
    assert!(all.iter().all(|c| c.email != "tester@example.com"), "自己不算联系人");
    // 按名字、邮箱搜
    assert_eq!(h.engine.list_contacts("李").unwrap().len(), 1);
    assert_eq!(h.engine.list_contacts("ZHANG@").unwrap().len(), 1);
    // 往来邮件：收到的 + 发给他的
    let q = ListQuery { mailbox: MailboxRef::Everything { account_id: None }, search: Some("with:zhang@example.com".into()), unread_only: false, offset: 0, limit: 50, threaded: false };
    let subjects: Vec<String> = h.engine.list_messages(&q).unwrap().items.into_iter().map(|m| m.subject).collect();
    assert_eq!(subjects.len(), 3, "{subjects:?}");
    assert!(subjects.iter().any(|s| s == "回复张三"));
    // 删除
    h.engine.delete_contact("Zhang@Example.com").unwrap();
    assert!(h.engine.list_contacts("zhang").unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn body_backfill_makes_archived_body_searchable() {
    let h = setup().await;
    h.fake.add("Archive", &msg_raw("Duns 状态更新", "Apple Developer <developer@email.apple.com>", "Message-ID: <duns@x>\r\n", "贵公司的 D-U-N-S 编号为 413289605"), &["\\Seen"]);
    h.engine.sync_account(&h.account.id).await.unwrap();
    let search = |s: &str| {
        let q = ListQuery { mailbox: MailboxRef::Everything { account_id: None }, search: Some(s.into()), unread_only: false, offset: 0, limit: 50, threaded: false };
        h.engine.list_messages(&q).unwrap().total
    };
    assert_eq!(search("D-U-N-S"), 0, "归档邮件同步时只有邮件头，正文还没下载");
    // 发件人名字、邮箱不用正文也能搜到
    assert_eq!(search("Apple Developer"), 1);
    assert_eq!(search("email.apple"), 1);
    let n = h.engine.backfill_bodies(&h.account.id).await.unwrap();
    assert!(n >= 1, "补下了 {n} 封");
    assert_eq!(search("D-U-N-S"), 1, "补下正文后正文里的词能搜到");
    assert_eq!(search("413289605"), 1);
    assert_eq!(h.engine.backfill_bodies(&h.account.id).await.unwrap(), 0, "都下完了就不再连服务器");
}

fn internal_date_days_ago(days: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days)).format("%d-%b-%Y %H:%M:%S +0000").to_string()
}

/// 初次同步只拉最新 300 封；服务器上更早的（能看到多少由服务器的「收取最近 N 的邮件」决定）在后台补齐，
/// 所有文件夹都补，不限封数，补进来的不弹通知。
#[tokio::test(flavor = "multi_thread")]
async fn backfills_all_server_mail_beyond_initial_window() {
    let h = setup().await;
    for i in 0..330 {
        h.fake.add_at("INBOX", &msg_raw(&format!("收{i}"), "b@example.com", &format!("Message-ID: <r{i}@x>\r\n"), "x"), &[], &internal_date_days_ago(200));
    }
    for i in 0..320 {
        h.fake.add("Sent Messages", &msg_raw(&format!("发{i}"), "tester@example.com", &format!("Message-ID: <s{i}@x>\r\n"), "x"), &["\\Seen"]);
    }
    h.engine.sync_account(&h.account.id).await.unwrap();
    let inbox = folder_id(&h.account, "INBOX");
    let sent = folder_id(&h.account, "Sent Messages");
    assert_eq!(h.engine.store().folder_uids(&inbox).unwrap().len(), 330, "收件箱服务器上的都要补齐");
    assert_eq!(h.engine.store().folder_uids(&sent).unwrap().len(), 320, "其他文件夹也要补齐");
    assert!(new_mail_events(&h).is_empty(), "补齐的旧邮件不弹通知");

    // 补完后再同步不再拉邮件头
    let before = h.fake.count("UID FETCH");
    h.engine.sync_account(&h.account.id).await.unwrap();
    let per_round = h.fake.count("UID FETCH") - before;
    let before = h.fake.count("UID FETCH");
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(h.fake.count("UID FETCH") - before, per_round);
    assert!(per_round < 10, "补完后不该再一批批拉：{per_round} 次 UID FETCH");
    assert_eq!(h.engine.store().folder_uids(&inbox).unwrap().len(), 330);
}

/// 设置「最近 300 封」：不补；「最近 3 个月」：只补这段时间里的。
#[tokio::test(flavor = "multi_thread")]
async fn sync_range_setting_limits_backfill() {
    let h = setup().await;
    for i in 0..20 {
        h.fake.add_at("INBOX", &msg_raw(&format!("老{i}"), "a@example.com", &format!("Message-ID: <o{i}@x>\r\n"), "x"), &[], &internal_date_days_ago(200));
    }
    for i in 0..20 {
        h.fake.add_at("INBOX", &msg_raw(&format!("中{i}"), "a@example.com", &format!("Message-ID: <m{i}@x>\r\n"), "x"), &[], &internal_date_days_ago(30));
    }
    for i in 0..300 {
        h.fake.add_at("INBOX", &msg_raw(&format!("新{i}"), "a@example.com", &format!("Message-ID: <n{i}@x>\r\n"), "x"), &[], &internal_date_days_ago(1));
    }
    let inbox = folder_id(&h.account, "INBOX");
    let count = || h.engine.store().folder_uids(&inbox).unwrap().len();

    let mut s = h.engine.store().get_settings().unwrap();
    s.sync_range = SyncRange::Recent;
    h.engine.set_settings(s.clone()).unwrap();
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(count(), 300, "最近 300 封：不补更早的");

    s.sync_range = SyncRange::Months3;
    h.engine.set_settings(s.clone()).unwrap();
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(count(), 320, "最近 3 个月：只补 3 个月内的");

    s.sync_range = SyncRange::All;
    h.engine.set_settings(s).unwrap();
    h.engine.sync_account(&h.account.id).await.unwrap();
    assert_eq!(count(), 340, "全部：服务器上有的都补");
}
