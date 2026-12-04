//! 命令行参数解析（不依赖外部库，错误信息用中文）。

use std::path::PathBuf;

#[derive(Debug, Default)]
pub struct Opts {
    pub data_dir: Option<PathBuf>,
    pub human: bool,
    pub help: bool,
    pub version: bool,
    pub account: Option<String>,
    pub folder: Option<String>,
    pub unread: bool,
    pub limit: Option<String>,
    pub html: bool,
    pub all: bool,
    pub draft: bool,
    pub from: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: Option<String>,
    pub body: Option<String>,
    pub body_file: Option<PathBuf>,
    pub attach: Vec<PathBuf>,
}

#[derive(Debug)]
pub struct Parsed {
    pub command: Option<String>,
    pub positional: Vec<String>,
    pub opts: Opts,
}

const VALUE_FLAGS: &[&str] = &[
    "--data-dir", "--account", "--folder", "--limit", "--from", "--to", "--cc", "--bcc", "--subject", "--body", "--body-file", "--attach",
];
const BOOL_FLAGS: &[&str] = &["--human", "--help", "-h", "--version", "-V", "--unread", "--html", "--all", "--draft"];

/// 每个子命令接受的选项（全局的 --data-dir --human --help 所有命令都接受）。
fn allowed(cmd: &str) -> Option<&'static [&'static str]> {
    Some(match cmd {
        "accounts" => &[],
        "list" => &["--account", "--folder", "--unread", "--limit"],
        "search" => &["--account", "--limit"],
        "show" => &["--html"],
        "send" => &["--from", "--to", "--cc", "--bcc", "--subject", "--body", "--body-file", "--attach", "--draft"],
        "reply" => &["--all", "--body", "--body-file", "--draft"],
        "archive" | "mark-read" | "mark-unread" => &[],
        "sync" => &["--account"],
        _ => return None,
    })
}

pub const COMMANDS: &[&str] = &["accounts", "list", "search", "show", "send", "reply", "archive", "mark-read", "mark-unread", "sync"];

pub fn parse(argv: Vec<String>) -> Result<Parsed, String> {
    let mut command: Option<String> = None;
    let mut positional = Vec::new();
    let mut o = Opts::default();
    let mut it = argv.into_iter();
    while let Some(raw) = it.next() {
        if !raw.starts_with('-') || raw == "-" {
            if command.is_none() {
                command = Some(raw);
            } else {
                positional.push(raw);
            }
            continue;
        }
        // --name=value 形式
        let (name, inline) = match raw.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ => (raw.clone(), None),
        };
        if BOOL_FLAGS.contains(&name.as_str()) {
            if inline.is_some() {
                return Err(format!("选项 {name} 不需要值"));
            }
            match name.as_str() {
                "--human" => o.human = true,
                "--help" | "-h" => o.help = true,
                "--version" | "-V" => o.version = true,
                "--unread" => o.unread = true,
                "--html" => o.html = true,
                "--all" => o.all = true,
                "--draft" => o.draft = true,
                _ => {}
            }
            continue;
        }
        if VALUE_FLAGS.contains(&name.as_str()) {
            let value = match inline {
                Some(v) => v,
                None => it.next().ok_or_else(|| format!("选项 {name} 需要一个值"))?,
            };
            match name.as_str() {
                "--data-dir" => o.data_dir = Some(PathBuf::from(value)),
                "--account" => o.account = Some(value),
                "--folder" => o.folder = Some(value),
                "--limit" => o.limit = Some(value),
                "--from" => o.from = Some(value),
                "--to" => o.to.push(value),
                "--cc" => o.cc.push(value),
                "--bcc" => o.bcc.push(value),
                "--subject" => o.subject = Some(value),
                "--body" => o.body = Some(value),
                "--body-file" => o.body_file = Some(PathBuf::from(value)),
                "--attach" => o.attach.push(PathBuf::from(value)),
                _ => {}
            }
            continue;
        }
        return Err(format!("未知选项：{raw}"));
    }
    if let Some(cmd) = &command {
        if !COMMANDS.contains(&cmd.as_str()) {
            return Err(format!("未知命令：{cmd}。可用命令：{}", COMMANDS.join("、")));
        }
        let ok = allowed(cmd).unwrap_or(&[]);
        for (flag, used) in used_flags(&o) {
            if used && !ok.contains(&flag) {
                return Err(format!("{cmd} 不支持选项 {flag}"));
            }
        }
    }
    Ok(Parsed { command, positional, opts: o })
}

/// 本次用到了哪些选项（用于按命令校验）。
fn used_flags(o: &Opts) -> Vec<(&'static str, bool)> {
    vec![
        ("--account", o.account.is_some()),
        ("--folder", o.folder.is_some()),
        ("--unread", o.unread),
        ("--limit", o.limit.is_some()),
        ("--html", o.html),
        ("--all", o.all),
        ("--draft", o.draft),
        ("--from", o.from.is_some()),
        ("--to", !o.to.is_empty()),
        ("--cc", !o.cc.is_empty()),
        ("--bcc", !o.bcc.is_empty()),
        ("--subject", o.subject.is_some()),
        ("--body", o.body.is_some()),
        ("--body-file", o.body_file.is_some()),
        ("--attach", !o.attach.is_empty()),
    ]
}

pub const HELP: &str = "\
100mail 命令行工具（百邮 100mail 的 CLI，给 AI 工具和终端用）

用法：100mail <命令> [选项]

默认输出 JSON（便于 AI 读取）；加 --human 输出人类可读的文本。
出错时非零退出：用法错误退出码 2，其它错误退出码 1；JSON 格式为 {\"error\": \"中文说明\"}。

只能访问你在 百邮 设置 → AI 智能体 里允许的账号，并受权限档位限制：
  只读         accounts、list、search、show
  可整理       + archive、mark-read、mark-unread、sync
  可发送       + send、reply（含 --draft）

命令：
  accounts                              列出共享给命令行的账号
  list [--account <邮箱|id>] [--folder <文件夹>] [--unread] [--limit 20]
                                        列出文件夹里的邮件（默认收件箱，所有共享账号合并，按时间倒序）
                                        文件夹：inbox、sent、drafts、archive、trash、junk，或服务器上的路径
  search \"<查询>\" [--account <邮箱|id>] [--limit 20]
                                        搜索，语法与界面相同：from:、to:、subject:、has:attachments、
                                        in:、is:unread、is:read、is:flagged、since:2026-05-01、before:、\"短语\"
  show <邮件 id> [--html]                读取一封邮件的正文（默认纯文本，不改变已读状态）
  send --from <邮箱> --to <地址>[,地址…] --subject \"...\" [--cc] [--bcc]
       [--body \"...\" | --body-file <文件> | 标准输入] [--attach <文件>]… [--draft]
                                        发送邮件；加 --draft 只存到草稿箱
                                        发出或存草稿后，本地的「已发送」「草稿」要运行 sync 才会更新
  reply <邮件 id> [--all] [--body ... | --body-file ... | 标准输入] [--draft]
                                        回复（--all 回复全部）；引用原文
  archive <邮件 id>…                     归档（移出收件箱）
  mark-read <邮件 id>… / mark-unread <邮件 id>…
                                        标已读 / 标未读
  sync [--account <邮箱|id>]            立即从服务器拉取一次新邮件

全局选项：
  --human                               人类可读输出
  --data-dir <目录>                     数据目录（默认 ~/Library/Application Support/com.prompt2app.100mail）
  -h, --help                            显示帮助
  -V, --version                         显示版本

正文来源（三选一，优先级从上到下）：--body、--body-file、标准输入。
  AI 调用请优先用 --body 或 --body-file；标准输入只在管道已经关闭时可靠：
  没有 --body/--body-file 且标准输入 5 秒内没有关闭，会报错退出、不发送。
  空正文会被拒绝；确实要发空正文请写 --body \"\"。

示例：
  100mail accounts
  100mail list --unread --limit 5
  100mail search \"from:boss@example.com since:2026-05-01\" --human
  100mail show <id>
  echo \"好的，收到\" | 100mail reply <id> --all --draft
  100mail send --from me@example.com --to a@example.com --subject \"周报\" --body-file report.md
";

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Result<Parsed, String> {
        parse(v.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn parses_subcommand_flags_and_positionals() {
        let r = p(&["list", "--account", "a@x.com", "--unread", "--limit=5"]).unwrap();
        assert_eq!(r.command.as_deref(), Some("list"));
        assert_eq!(r.opts.account.as_deref(), Some("a@x.com"));
        assert!(r.opts.unread);
        assert_eq!(r.opts.limit.as_deref(), Some("5"));
        let r = p(&["archive", "id1|1", "id2|2"]).unwrap();
        assert_eq!(r.positional, vec!["id1|1", "id2|2"]);
    }

    #[test]
    fn repeatable_recipients_and_attachments() {
        let r = p(&["send", "--from", "me@x.com", "--to", "a@x.com", "--to", "b@x.com", "--attach", "f1", "--attach", "f2", "--draft"]).unwrap();
        assert_eq!(r.opts.to.len(), 2);
        assert_eq!(r.opts.attach.len(), 2);
        assert!(r.opts.draft);
    }

    #[test]
    fn rejects_unknown_command_flag_and_missing_value() {
        assert!(p(&["frobnicate"]).unwrap_err().contains("未知命令"));
        assert!(p(&["list", "--bogus"]).unwrap_err().contains("未知选项"));
        assert!(p(&["list", "--to", "a@x.com"]).unwrap_err().contains("不支持选项 --to"));
        assert!(p(&["list", "--limit"]).unwrap_err().contains("需要一个值"));
    }
}
