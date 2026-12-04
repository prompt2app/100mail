//! 100mail 命令行工具：给 AI 工具和终端用，查看、搜索、发送邮件。
//! 只读 mail-core；不启动后台同步，不开端口。授权见 `mail_core::cli_support`（在百邮 设置 → AI 智能体 里设置）。

mod args;
mod keychain;

use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use mail_core::cli_support::{self, CliLevel, CliSession, Compose, Listing, ListSpec, SendOutcome};
use mail_core::engine::Secrets;
use mail_core::model::{Account, MessageSummary};
use serde_json::{json, Value};

/// 成功时的输出：JSON（默认）与人类可读文本（--human），ok=false 时退出码为 1。
struct Done {
    json: Value,
    text: String,
    ok: bool,
}

#[derive(Debug)]
struct Failure {
    code: i32,
    message: String,
}

fn fail(e: impl std::fmt::Display) -> Failure {
    Failure { code: 1, message: e.to_string() }
}

fn usage(msg: impl Into<String>) -> Failure {
    Failure { code: 2, message: msg.into() }
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let code = run().await;
    std::process::exit(code);
}

async fn run() -> i32 {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let human_hint = raw.iter().any(|a| a == "--human");
    let parsed = match args::parse(raw) {
        Ok(p) => p,
        Err(e) => {
            report_error(human_hint, &usage(e));
            return 2;
        }
    };
    if parsed.opts.version {
        println!("100mail {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    if parsed.opts.help {
        print!("{}", args::HELP);
        return 0;
    }
    let Some(_) = parsed.command.clone() else {
        print!("{}", args::HELP);
        return 2;
    };
    let human = parsed.opts.human;
    match execute(parsed).await {
        Ok(done) => {
            if human {
                print!("{}", done.text);
            } else {
                println!("{}", serde_json::to_string_pretty(&done.json).unwrap_or_else(|_| "{}".into()));
            }
            if done.ok {
                0
            } else {
                1
            }
        }
        Err(f) => {
            report_error(human, &f);
            f.code
        }
    }
}

/// 错误：默认 `{"error": "..."}` 输出到标准输出（给 AI 读）；--human 时输出到标准错误。
fn report_error(human: bool, f: &Failure) {
    if human {
        eprintln!("错误：{}", f.message);
    } else {
        println!("{}", json!({ "error": f.message }));
    }
}

fn data_dir(arg: Option<PathBuf>) -> Result<PathBuf, Failure> {
    if let Some(p) = arg {
        return Ok(p);
    }
    if let Some(p) = std::env::var_os("MAIL100_DATA_DIR") {
        return Ok(PathBuf::from(p));
    }
    // 与桌面应用的 app_data_dir 一致：macOS ~/Library/Application Support/<id>，Windows %APPDATA%\<id>
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA").ok_or_else(|| fail("找不到 APPDATA 目录"))?;
        Ok(PathBuf::from(appdata).join("com.prompt2app.100mail"))
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").ok_or_else(|| fail("找不到 HOME 目录"))?;
        Ok(PathBuf::from(home).join("Library/Application Support/com.prompt2app.100mail"))
    }
}

/// 密钥来源：默认 macOS 钥匙串。
fn secrets() -> Result<Arc<dyn Secrets>, Failure> {
    if let Some(s) = secrets_file_override()? {
        return Ok(s);
    }
    Ok(Arc::new(keychain::KeychainSecrets::new()))
}

/// MAIL100_SECRETS_FILE 指向明文 JSON 密钥文件，只在测试构建（debug_assertions）里生效。
/// 正式版（release）忽略它并打印警告，避免密码和 token 被明文写进任意文件。
#[cfg(debug_assertions)]
fn secrets_file_override() -> Result<Option<Arc<dyn Secrets>>, Failure> {
    match std::env::var_os("MAIL100_SECRETS_FILE") {
        Some(p) => {
            eprintln!("提示：使用明文密钥文件 {}（仅测试构建支持）", PathBuf::from(&p).display());
            Ok(Some(Arc::new(mail_core::cli_support::FileSecrets::open(&PathBuf::from(p)).map_err(fail)?)))
        }
        None => Ok(None),
    }
}

#[cfg(not(debug_assertions))]
fn secrets_file_override() -> Result<Option<Arc<dyn Secrets>>, Failure> {
    if std::env::var_os("MAIL100_SECRETS_FILE").is_some() {
        eprintln!("警告：正式版忽略 MAIL100_SECRETS_FILE（明文密钥文件仅限测试构建），密码从钥匙串读取");
    }
    Ok(None)
}

fn limit(o: &args::Opts, default: i64) -> Result<i64, Failure> {
    match &o.limit {
        None => Ok(default),
        Some(s) => match s.parse::<i64>() {
            Ok(n) if (1..=200).contains(&n) => Ok(n),
            _ => Err(usage("--limit 需要 1 到 200 之间的数字")),
        },
    }
}

/// 没有 --body / --body-file 时，等待标准输入关闭的最长时间。
/// AI 工具的子进程常带着一个不关闭的 stdin，不设上限就会一直挂住。
const STDIN_WAIT: Duration = Duration::from_secs(5);

/// 正文来源：--body > --body-file > 标准输入（标准输入不是终端时才读，且最多等 STDIN_WAIT 秒）。
/// 显式的 `--body ""` 允许发送空正文；文件和标准输入为空（或只有空白）一律拒绝。
fn read_body(o: &args::Opts) -> Result<String, Failure> {
    if let Some(b) = &o.body {
        return Ok(b.clone());
    }
    if let Some(p) = &o.body_file {
        let s = std::fs::read_to_string(p).map_err(|e| usage(format!("读取正文文件失败 {}：{e}", p.display())))?;
        return non_empty_body(s, &format!("正文文件 {} 里", p.display()));
    }
    if std::io::stdin().is_terminal() {
        return Err(usage("缺少正文：请用 --body \"…\"、--body-file <文件>，或通过标准输入（如 echo \"…\" | 100mail …）提供正文"));
    }
    let s = read_limited(std::io::stdin(), STDIN_WAIT)?;
    non_empty_body(s, "标准输入里")
}

/// `source` 是完整的来源说法，已包含结尾的「里」，例如「标准输入里」「正文文件 a.md 里」。
fn non_empty_body(s: String, source: &str) -> Result<String, Failure> {
    if s.trim().is_empty() {
        return Err(usage(format!(
            "正文为空：{source}没有正文内容，已取消发送。如确实要发送空正文，请显式使用 --body \"\""
        )));
    }
    Ok(s)
}

/// 在限定时间内读完输入直到 EOF。超时后直接返回错误（读取线程随进程退出而结束）。
fn read_limited<R: Read + Send + 'static>(mut reader: R, limit: Duration) -> Result<String, Failure> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let r = reader.read_to_string(&mut s).map(|_| s);
        let _ = tx.send(r);
    });
    match rx.recv_timeout(limit) {
        Ok(Ok(s)) => Ok(s),
        Ok(Err(e)) => Err(fail(format!("读取标准输入失败：{e}"))),
        Err(RecvTimeoutError::Timeout) => Err(usage(format!(
            "标准输入 {} 秒内没有关闭，已放弃读取正文，未发送任何邮件。请改用 --body \"…\" 或 --body-file <文件>；用管道时确保它会结束（如 echo \"…\" | 100mail …）",
            limit.as_secs_f32()
        ))),
        Err(RecvTimeoutError::Disconnected) => Err(fail("读取标准输入失败")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 模拟「打开但不关闭」的管道：读取会一直阻塞。
    struct NeverClosed(std::sync::mpsc::Receiver<()>);
    impl Read for NeverClosed {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }

    #[test]
    fn open_pipe_times_out_with_chinese_error_instead_of_hanging() {
        let (_keep_open, rx) = mpsc::channel::<()>();
        let started = std::time::Instant::now();
        let err = read_limited(NeverClosed(rx), Duration::from_millis(100)).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(err.code, 2);
        assert!(err.message.contains("没有关闭") && err.message.contains("未发送任何邮件"), "{}", err.message);
    }

    #[test]
    fn reads_complete_input_before_limit() {
        let got = read_limited(std::io::Cursor::new("你好\n".as_bytes().to_vec()), Duration::from_secs(5)).unwrap();
        assert_eq!(got, "你好\n");
    }

    #[test]
    fn empty_or_blank_body_is_rejected() {
        for blank in ["", "  ", "\n\t \n"] {
            let err = non_empty_body(blank.to_string(), "标准输入里").unwrap_err();
            assert_eq!(err.code, 2);
            assert!(err.message.contains("正文为空") && err.message.contains("--body"), "{}", err.message);
        }
        assert_eq!(non_empty_body("正文\n".into(), "标准输入里").unwrap(), "正文\n");
        let file_err = non_empty_body(" ".into(), "正文文件 empty.md 里").unwrap_err();
        assert!(file_err.message.contains("正文文件 empty.md 里没有正文内容"), "{}", file_err.message);
    }
}

fn one_id(positional: &[String]) -> Result<String, Failure> {
    match positional {
        [id] => Ok(id.clone()),
        [] => Err(usage("请提供邮件 id（可从 list 或 search 的输出里取得）")),
        _ => Err(usage("这个命令一次只能处理一封邮件")),
    }
}

fn ids(positional: &[String]) -> Result<Vec<String>, Failure> {
    if positional.is_empty() {
        return Err(usage("请至少提供一个邮件 id（可从 list 或 search 的输出里取得）"));
    }
    Ok(positional.to_vec())
}

async fn execute(parsed: args::Parsed) -> Result<Done, Failure> {
    let cmd = parsed.command.clone().unwrap_or_default();
    let o = parsed.opts;
    let pos = parsed.positional;
    let session = CliSession::open(&data_dir(o.data_dir.clone())?, secrets()?).map_err(fail)?;

    match cmd.as_str() {
        "accounts" => {
            session.ensure(CliLevel::Read).map_err(fail)?;
            let accs = session.shared_accounts().map_err(fail)?;
            let level = session.access().level;
            let json: Vec<Value> = accs.iter().map(|a| account_json(a, level)).collect();
            let mut text = String::new();
            if accs.is_empty() {
                text.push_str("还没有共享任何账号。请在百邮 设置 → AI 智能体 中勾选。\n");
            }
            for a in &accs {
                text.push_str(&format!("{}\t{}\t{}\t{}\n", a.id, a.email, a.display_name, level.label()));
            }
            Ok(Done { json: Value::Array(json), text, ok: true })
        }
        "list" => {
            let spec = ListSpec {
                account: o.account.clone(),
                folder: o.folder.clone().unwrap_or_else(|| "inbox".into()),
                unread_only: o.unread,
                limit: limit(&o, 20)?,
            };
            let l = session.list(&spec).map_err(fail)?;
            Ok(listing_done(&l))
        }
        "search" => {
            // 没有参数或只有空白都是用法错误（退出码 2），与核心层的校验保持同一句提示
            let query = pos.join(" ");
            if query.trim().is_empty() {
                return Err(usage("请输入搜索内容，例如：100mail search \"from:boss@example.com is:unread\""));
            }
            let l = session.search(&query, o.account.as_deref(), limit(&o, 20)?).map_err(fail)?;
            Ok(listing_done(&l))
        }
        "show" => {
            let id = one_id(&pos)?;
            let d = session.show(&id).await.map_err(fail)?;
            let mut v = serde_json::to_value(&d).map_err(fail)?;
            v["dateIso"] = json!(cli_support::iso_time(d.summary.date));
            if !o.html {
                if let Some(obj) = v.as_object_mut() {
                    obj.remove("html");
                }
            }
            let mut text = format!(
                "主题：{}\n发件人：{}\n收件人：{}\n时间：{}\nID：{}\n",
                d.summary.subject,
                addr_text(&d.summary.from.name, &d.summary.from.email),
                d.summary.to.iter().map(|a| a.email.clone()).collect::<Vec<_>>().join(", "),
                cli_support::human_time(d.summary.date),
                d.summary.id
            );
            if !d.attachments.is_empty() {
                let names: Vec<String> = d.attachments.iter().filter(|a| !a.inline).map(|a| a.filename.clone()).collect();
                text.push_str(&format!("附件：{}\n", names.join(", ")));
            }
            text.push('\n');
            text.push_str(d.text.as_deref().unwrap_or("（没有正文）"));
            text.push('\n');
            Ok(Done { json: v, text, ok: true })
        }
        "send" => {
            let from = o.from.clone().ok_or_else(|| usage("send 需要 --from <发件邮箱>"))?;
            if o.to.is_empty() && !o.draft {
                return Err(usage("send 需要 --to <收件人邮箱>"));
            }
            // 先授权再读正文：拒绝时立即返回，不等待标准输入
            session.resolve_account(&from, CliLevel::Send).map_err(fail)?;
            let c = Compose {
                from,
                to: o.to.clone(),
                cc: o.cc.clone(),
                bcc: o.bcc.clone(),
                subject: o.subject.clone().unwrap_or_default(),
                body: read_body(&o)?,
                attachments: o.attach.clone(),
            };
            let out = session.send(&c, o.draft).await.map_err(fail)?;
            let warnings = session.take_warnings();
            Ok(send_done(&out, warnings))
        }
        "reply" => {
            let id = one_id(&pos)?;
            // 先授权再读正文：拒绝时立即返回，不等待标准输入
            session.authorize_message(&id, CliLevel::Send).map_err(fail)?;
            let body = read_body(&o)?;
            let out = session.reply(&id, o.all, &body, o.draft).await.map_err(fail)?;
            let warnings = session.take_warnings();
            Ok(send_done(&out, warnings))
        }
        "archive" => {
            let list = ids(&pos)?;
            let moved = session.archive(&list).await.map_err(fail)?;
            let warnings = session.take_warnings();
            Ok(Done {
                json: json!({ "ok": true, "moved": moved, "warnings": warnings }),
                text: format!("已归档 {moved} 封\n"),
                ok: true,
            })
        }
        "mark-read" | "mark-unread" => {
            let list = ids(&pos)?;
            let seen = cmd == "mark-read";
            let n = session.mark(&list, seen).await.map_err(fail)?;
            let warnings = session.take_warnings();
            let label = if seen { "已标为已读" } else { "已标为未读" };
            Ok(Done {
                json: json!({ "ok": true, "updated": n, "warnings": warnings }),
                text: format!("{label} {n} 封\n"),
                ok: true,
            })
        }
        "sync" => {
            let results = session.sync(o.account.as_deref()).await.map_err(fail)?;
            let warnings = session.take_warnings();
            let mut all_ok = true;
            let mut json_items = Vec::new();
            let mut text = String::new();
            for (acc, r) in &results {
                match r {
                    Ok(()) => {
                        json_items.push(json!({ "accountId": acc.id, "email": acc.email, "ok": true }));
                        text.push_str(&format!("{}：同步完成\n", acc.email));
                    }
                    Err(e) => {
                        all_ok = false;
                        json_items.push(json!({ "accountId": acc.id, "email": acc.email, "ok": false, "error": e.to_string() }));
                        text.push_str(&format!("{}：同步失败：{e}\n", acc.email));
                    }
                }
            }
            Ok(Done { json: json!({ "ok": all_ok, "results": json_items, "warnings": warnings }), text, ok: all_ok })
        }
        other => Err(usage(format!("未知命令：{other}"))),
    }
}

fn account_json(a: &Account, level: CliLevel) -> Value {
    json!({
        "id": a.id,
        "email": a.email,
        "displayName": a.display_name,
        "status": a.status,
        "lastSyncAt": a.last_sync_at,
        "lastError": a.last_error,
        "level": level,
    })
}

fn summary_json(m: &MessageSummary) -> Value {
    let mut v = serde_json::to_value(m).unwrap_or(Value::Null);
    v["dateIso"] = json!(cli_support::iso_time(m.date));
    v
}

fn addr_text(name: &Option<String>, email: &str) -> String {
    match name {
        Some(n) if !n.is_empty() => format!("{n} <{email}>"),
        _ => email.to_string(),
    }
}

fn listing_done(l: &Listing) -> Done {
    let items: Vec<Value> = l.items.iter().map(summary_json).collect();
    let mut text = String::new();
    for n in &l.notices {
        text.push_str(&format!("提示：{n}\n"));
    }
    text.push_str(&format!("共 {} 封，显示 {} 封\n", l.total, l.items.len()));
    for m in &l.items {
        let state = if !m.seen { "未读" } else { "" };
        text.push_str(&format!(
            "{}  {}  {}  {}  {}\n",
            cli_support::human_time(m.date),
            addr_text(&m.from.name, &m.from.email),
            m.subject,
            state,
            m.id
        ));
    }
    Done {
        json: json!({ "total": l.total, "count": l.items.len(), "items": items, "notices": l.notices }),
        text,
        ok: true,
    }
}

/// 发出后本地的「已发送」列表不会立即更新，要同步一次才看得到（草稿同理）。
const SENT_NOTICE: &str = "邮件已发出。本地的「已发送」列表要运行 100mail sync（需要「可整理」权限）后才会显示，在那之前 list --folder sent 可能是空的";
const DRAFT_NOTICE: &str = "草稿已保存到本地并同步到服务器草稿箱。本地的「草稿」列表要运行 100mail sync（需要「可整理」权限）后才会显示，在那之前 list --folder drafts 可能是空的";

fn send_done(out: &SendOutcome, warnings: Vec<String>) -> Done {
    let notice = if out.sent { SENT_NOTICE } else { DRAFT_NOTICE };
    let json = json!({
        "ok": true,
        "sent": out.sent,
        "draftId": out.draft_id,
        "accountId": out.account_id,
        "to": out.to,
        "cc": out.cc,
        "subject": out.subject,
        "warnings": warnings,
        "notices": [notice],
    });
    let mut text = if out.sent {
        format!("已发送：{}（收件人：{}）\n", out.subject, out.to.join(", "))
    } else {
        format!("已存入草稿箱：{}（草稿 id：{}）\n", out.subject, out.draft_id.clone().unwrap_or_default())
    };
    text.push_str(&format!("提示：{notice}\n"));
    Done { json, text, ok: true }
}
