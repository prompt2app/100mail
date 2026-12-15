//! IMAP 客户端（async-imap + tokio-rustls + webpki-roots）。
//! 支持 TLS 直连（993）与 STARTTLS（143）；明文 (`Security::None`) 仅用于测试服务器。

use std::collections::HashSet;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use async_imap::types::Flag;
use futures::TryStreamExt;
use rustls_pki_types::ServerName;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

use crate::model::{FolderRole, Security, ServerConfig};
use crate::oauth::{xoauth2_sasl, Credential};
use crate::{Error, Result};

/// 直连明文 TCP 或 TLS 流的统一类型。
#[derive(Debug)]
pub enum MailStream {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl AsyncRead for MailStream {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            MailStream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            MailStream::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for MailStream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            MailStream::Plain(s) => Pin::new(s).poll_write(cx, buf),
            MailStream::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            MailStream::Plain(s) => Pin::new(s).poll_flush(cx),
            MailStream::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            MailStream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            MailStream::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

type Session = async_imap::Session<MailStream>;

const IO_TIMEOUT: Duration = Duration::from_secs(25);
/// 登录之后每个 IMAP 命令的上限；网络半死时不能永久挂起（否则账号循环、发件箱会被卡住）。
const OP_TIMEOUT: Duration = Duration::from_secs(60);
/// 拉取正文、APPEND 等大数据量操作的上限。
const DATA_TIMEOUT: Duration = Duration::from_secs(180);
/// 每次 FETCH 邮件头的 UID 跨度。
pub const FETCH_BATCH: u32 = 25;

/// 从 start 开始的一批 UID 集合；最后一批用 *（有的服务器 UIDNEXT 不准）。返回 (集合, 是否最后一批)。
pub fn header_batch(start: u32, uidnext: u32) -> (String, bool) {
    let start = start.max(1);
    let last = uidnext <= 1 || start.saturating_add(FETCH_BATCH) >= uidnext;
    if last {
        (format!("{start}:*"), true)
    } else {
        (format!("{start}:{}", start + FETCH_BATCH - 1), false)
    }
}

fn ierr(e: impl std::fmt::Display) -> Error {
    Error::msg(format!("IMAP 错误：{e}"))
}

fn timeout_err() -> Error {
    Error::msg("服务器响应超时，网络可能已断开，请稍后重试")
}

/// 给一个 IMAP 异步操作加超时，并把 async-imap 的错误转成中文错误。
macro_rules! tmo {
    ($limit:expr, $fut:expr) => {
        match tokio::time::timeout($limit, $fut).await {
            Ok(r) => r.map_err(ierr),
            Err(_) => Err(timeout_err()),
        }
    };
}

/// 把 Unicode 文件夹名编码为 IMAP 修改版 UTF-7（上面 decode_mailbox_name 的逆过程），用于 CREATE 新文件夹。
/// ASCII 可见字符原样保留，`&` 写作 `&-`，其余字符按 UTF-16BE 编码后放进 `&...-` 段。
pub fn encode_mailbox_name(name: &str) -> String {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";
    fn flush(pending: &mut Vec<u16>, out: &mut String) {
        if pending.is_empty() {
            return;
        }
        let mut bytes: Vec<u8> = Vec::new();
        for u in pending.drain(..) {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
        out.push('&');
        let mut acc: u32 = 0;
        let mut bits: u32 = 0;
        for b in bytes {
            acc = ((acc << 8) | b as u32) & 0xffff;
            bits += 8;
            while bits >= 6 {
                bits -= 6;
                out.push(B64[((acc >> bits) & 0x3f) as usize] as char);
            }
        }
        if bits > 0 {
            out.push(B64[((acc << (6 - bits)) & 0x3f) as usize] as char);
        }
        out.push('-');
    }
    let mut out = String::new();
    let mut pending: Vec<u16> = Vec::new();
    for ch in name.chars() {
        let code = ch as u32;
        if (0x20..=0x7e).contains(&code) {
            flush(&mut pending, &mut out);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut buf = [0u16; 2];
            pending.extend_from_slice(ch.encode_utf16(&mut buf));
        }
    }
    flush(&mut pending, &mut out);
    out
}

/// 把 IMAP 修改版 UTF-7（RFC 3501 5.1.3）解码为 Unicode，用于文件夹显示名与角色识别。
/// 解码失败时原样返回，不会因为怪异名字而丢文件夹。
pub fn decode_mailbox_name(raw: &str) -> String {
    fn b64val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a') as u32 + 26),
            b'0'..=b'9' => Some((c - b'0') as u32 + 52),
            b'+' => Some(62),
            b',' => Some(63),
            _ => None,
        }
    }
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            // 普通段原样保留（按 UTF-8 切片，'&' 是 ASCII，切点一定是字符边界）
            let next = bytes[i..].iter().position(|&c| c == b'&').map(|p| i + p).unwrap_or(bytes.len());
            out.push_str(&raw[i..next]);
            i = next;
            continue;
        }
        // "&-" 表示字面量 '&'
        if i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            out.push('&');
            i += 2;
            continue;
        }
        let start = i + 1;
        let end = match bytes[start..].iter().position(|&c| c == b'-') {
            Some(p) => start + p,
            None => return raw.to_string(),
        };
        let mut units: Vec<u16> = Vec::new();
        let mut acc: u32 = 0;
        let mut bits = 0;
        for &c in &bytes[start..end] {
            let Some(v) = b64val(c) else { return raw.to_string() };
            acc = (acc << 6) | v;
            bits += 6;
            if bits >= 16 {
                bits -= 16;
                units.push(((acc >> bits) & 0xFFFF) as u16);
                acc &= (1 << bits) - 1;
            }
        }
        match String::from_utf16(&units) {
            Ok(s) => out.push_str(&s),
            Err(_) => return raw.to_string(),
        }
        i = end + 1;
    }
    out
}

/// 取文件夹名的最后一段：按服务器返回的层级分隔符切分（LIST 的 delimiter），而不是硬编码 `.`。
pub fn last_segment<'a>(path: &'a str, delimiter: Option<&str>) -> &'a str {
    match delimiter.filter(|d| !d.is_empty()) {
        Some(d) => path.rsplit(d).next().unwrap_or(path),
        None => path,
    }
}

/// 服务器上的文件夹（LIST 结果）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFolder {
    /// 服务器原始路径（SELECT 等命令用它，保持 modified UTF-7 编码）。
    pub path: String,
    /// 解码后的显示名（最后一段）。
    pub name: String,
    pub attributes: Vec<String>,
    pub role: FolderRole,
    pub selectable: bool,
}

/// 服务器上邮件的标记。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemoteFlags {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub deleted: bool,
}

/// 增量同步拉到的一封邮件（头部 + 标记 + 片段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteHeader {
    pub uid: u32,
    pub flags: RemoteFlags,
    pub internal_date: i64,
    pub size: u32,
    pub header: Vec<u8>,
    pub text_head: Vec<u8>,
}

/// SELECT 后的文件夹状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectInfo {
    pub uidvalidity: u32,
    pub uidnext: u32,
    pub exists: u32,
}

pub struct ImapConn {
    session: Option<Session>,
    caps: HashSet<String>,
    selected: Option<String>,
}

/// 角色识别：先看 SPECIAL-USE 属性，再看常见的中英文文件夹名（名字先解码 UTF-7）。
/// 批量 UID MOVE / COPY 每批的最大 UID 数。
pub const MOVE_BATCH: usize = 500;
/// 一次 SEARCH 里 OR 串最多包含的 Message-ID 数。每个 term 约为 Message-ID 长度 + 31 字节，
/// 50 个约 4 KB，并让嵌套 OR 的深度保持在服务器能接受的范围内。
pub const SEARCH_BATCH: usize = 50;

/// `HEADER <name> "<value>"` 搜索条件；Message-ID 自动补全尖括号。
fn header_term(header: &str, value: &str) -> String {
    let value = if header.eq_ignore_ascii_case("Message-ID") {
        format!("<{}>", value.trim().trim_matches(|c| c == '<' || c == '>'))
    } else {
        value.to_string()
    };
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("HEADER {header} \"{escaped}\"")
}

pub fn classify_folder(path: &str, delimiter: Option<&str>, attributes: &[String]) -> FolderRole {
    for a in attributes {
        match a.as_str() {
            "sent" => return FolderRole::Sent,
            "drafts" => return FolderRole::Drafts,
            "trash" => return FolderRole::Trash,
            "junk" => return FolderRole::Junk,
            "archive" => return FolderRole::Archive,
            "all" => return FolderRole::All,
            _ => {}
        }
    }
    if path.eq_ignore_ascii_case("INBOX") {
        return FolderRole::Inbox;
    }
    let last = decode_mailbox_name(last_segment(path, delimiter)).trim().to_lowercase();
    let is = |names: &[&str]| names.iter().any(|n| last == *n);
    if is(&["已发送", "已发送邮件", "sent", "sent messages", "sent items", "sent mail", "发件箱"]) {
        FolderRole::Sent
    } else if is(&["草稿", "草稿箱", "drafts", "draft"]) {
        FolderRole::Drafts
    } else if is(&["已删除", "已删除邮件", "废纸篓", "回收站", "trash", "deleted", "deleted messages", "deleted items", "bin"]) {
        FolderRole::Trash
    } else if is(&["垃圾邮件", "垃圾箱", "junk", "junk e-mail", "spam", "bulk mail", "junk email"]) {
        FolderRole::Junk
    } else if is(&["归档", "存档", "已归档", "100mail归档", "archive", "archives", "archived"]) {
        FolderRole::Archive
    } else if is(&["所有邮件", "all mail"]) {
        FolderRole::All
    } else {
        FolderRole::Other
    }
}

/// 把 async-imap 的 NameAttribute（Debug 形式）规范成小写关键字，如 `Sent` / `customsent` → `sent`。
fn norm_attr(dbg: &str) -> String {
    let s: String = dbg.chars().filter(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
    s.strip_prefix("custom").unwrap_or(&s).to_string()
}

fn tls_config() -> std::sync::Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    std::sync::Arc::new(ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
}

async fn tls_wrap(host: &str, tcp: TcpStream) -> Result<MailStream> {
    let name = ServerName::try_from(host.to_string()).map_err(|_| Error::msg(format!("服务器名无效：{host}")))?;
    let connector = TlsConnector::from(tls_config());
    let tls = tokio::time::timeout(IO_TIMEOUT, connector.connect(name, tcp))
        .await
        .map_err(|_| Error::msg("连接超时，请检查服务器地址与端口"))?
        .map_err(|e| Error::msg(format!("TLS 握手失败：{e}")))?;
    Ok(MailStream::Tls(Box::new(tls)))
}

impl ImapConn {
    /// 连接并用授权码登录。`username` 默认为邮箱地址。登录失败给出授权码提示。
    pub async fn connect(cfg: &ServerConfig, username: &str, password: &str) -> Result<ImapConn> {
        Self::connect_auth(cfg, username, &Credential::Password(password.to_string())).await
    }

    /// 连接并按凭据登录：密码（LOGIN）或 OAuth2 访问令牌（AUTHENTICATE XOAUTH2）。
    pub async fn connect_auth(cfg: &ServerConfig, username: &str, cred: &Credential) -> Result<ImapConn> {
        let tcp = tokio::time::timeout(IO_TIMEOUT, TcpStream::connect((cfg.host.as_str(), cfg.port)))
            .await
            .map_err(|_| Error::msg("连接超时，请检查服务器地址与端口"))?
            .map_err(|e| Error::msg(format!("无法连接 {}:{}：{e}", cfg.host, cfg.port)))?;
        let stream = match cfg.security {
            Security::Tls => tls_wrap(&cfg.host, tcp).await?,
            Security::None | Security::Starttls => MailStream::Plain(tcp),
        };
        let mut client = async_imap::Client::new(stream);
        tokio::time::timeout(IO_TIMEOUT, client.read_response())
            .await
            .map_err(|_| Error::msg("服务器没有响应问候语"))?
            .map_err(ierr)?;
        if cfg.security == Security::Starttls {
            tokio::time::timeout(IO_TIMEOUT, client.run_command_and_check_ok("STARTTLS", None))
                .await
                .map_err(|_| Error::msg("STARTTLS 超时"))?
                .map_err(|e| Error::msg(format!("服务器不支持 STARTTLS：{e}")))?;
            let plain = match client.into_inner() {
                MailStream::Plain(t) => t,
                MailStream::Tls(_) => return Err(Error::msg("内部错误：连接已是 TLS")),
            };
            let tls = tls_wrap(&cfg.host, plain).await?;
            client = async_imap::Client::new(tls);
        }
        if crate::providers::needs_imap_id(&cfg.host) {
            // 网易/QQ 系要求客户端先发 ID，否则部分操作会被拒绝。失败不致命。
            let _ = tokio::time::timeout(
                IO_TIMEOUT,
                client.run_command_and_check_ok(r#"ID ("name" "100mail" "version" "0.1.0" "vendor" "100mail")"#, None),
            )
            .await;
        }
        let mut session = match cred {
            Credential::Password(password) => match tokio::time::timeout(IO_TIMEOUT, client.login(username, password)).await {
                Err(_) => return Err(timeout_err()),
                Ok(Ok(s)) => s,
                Ok(Err((e, _))) => {
                    return Err(Error::msg(format!(
                        "登录失败：请确认使用的是授权码而不是登录密码（{e}）"
                    )))
                }
            },
            Credential::XOAuth2(token) => {
                let auth = XOAuth2Auth { sasl: xoauth2_sasl(username, token) };
                match tokio::time::timeout(IO_TIMEOUT, client.authenticate("XOAUTH2", auth)).await {
                    Err(_) => return Err(timeout_err()),
                    Ok(Ok(s)) => s,
                    Ok(Err((e, _))) => return Err(Error::msg(format!("登录失败：Google 授权无效或已过期（{e}）"))),
                }
            }
        };
        let caps = tmo!(IO_TIMEOUT, session.capabilities())?;
        let caps: HashSet<String> = caps.iter().map(|c| format!("{c:?}").to_uppercase()).collect();
        Ok(ImapConn { session: Some(session), caps, selected: None })
    }

    fn sess(&mut self) -> Result<&mut Session> {
        self.session.as_mut().ok_or_else(|| Error::msg("IMAP 连接已关闭"))
    }

    pub fn has_cap(&self, name: &str) -> bool {
        let n = name.to_uppercase();
        self.caps.iter().any(|c| c.contains(&n))
    }

    pub async fn list_folders(&mut self) -> Result<Vec<RemoteFolder>> {
        self.list_folders_pattern("", "*").await
    }

    /// 带 reference / pattern 的 LIST。QQ 邮箱关闭「收取我的文件夹」时 `LIST "" "*"` 不返回
    /// 用户文件夹，别的 pattern（例如显式列「其他文件夹」下）可能返回；诊断和兜底时用。
    pub async fn list_folders_pattern(&mut self, reference: &str, pattern: &str) -> Result<Vec<RemoteFolder>> {
        let s = self.sess()?;
        let stream = tmo!(OP_TIMEOUT, s.list(Some(reference), Some(pattern)))?;
        let names: Vec<_> = tmo!(OP_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        Ok(names
            .iter()
            .map(|n| {
                let attributes: Vec<String> = n.attributes().iter().map(|a| norm_attr(&format!("{a:?}"))).collect();
                let selectable = !attributes.iter().any(|a| a == "noselect");
                let path = n.name().to_string();
                let delim = n.delimiter();
                let role = classify_folder(&path, delim, &attributes);
                let name = decode_mailbox_name(last_segment(&path, delim));
                RemoteFolder { path, name, attributes, role, selectable }
            })
            .collect())
    }

    /// LSUB 只返回已订阅的文件夹，某些服务器在这里会露出 LIST 隐藏的用户文件夹。
    pub async fn lsub_folders(&mut self, reference: &str, pattern: &str) -> Result<Vec<RemoteFolder>> {
        let s = self.sess()?;
        let stream = tmo!(OP_TIMEOUT, s.lsub(Some(reference), Some(pattern)))?;
        let names: Vec<_> = tmo!(OP_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        Ok(names
            .iter()
            .map(|n| {
                let attributes: Vec<String> = n.attributes().iter().map(|a| norm_attr(&format!("{a:?}"))).collect();
                let selectable = !attributes.iter().any(|a| a == "noselect");
                let path = n.name().to_string();
                let delim = n.delimiter();
                let role = classify_folder(&path, delim, &attributes);
                let name = decode_mailbox_name(last_segment(&path, delim));
                RemoteFolder { path, name, attributes, role, selectable }
            })
            .collect())
    }

    pub async fn select(&mut self, path: &str) -> Result<SelectInfo> {
        let s = self.sess()?;
        let mb = tmo!(OP_TIMEOUT, s.select(path))?;
        self.selected = Some(path.to_string());
        Ok(SelectInfo {
            uidvalidity: mb.uid_validity.unwrap_or(0),
            uidnext: mb.uid_next.unwrap_or(1),
            exists: mb.exists,
        })
    }

    /// 拉取 UID >= from_uid 的邮件头部、标记、大小、内部日期与正文开头 2KB。
    ///
    /// 分批拉取：每批 FETCH_BATCH 个 UID，各自有超时。之前一次 FETCH 300 封，
    /// 腾讯企业邮箱（imap.exmail.qq.com）60 秒内传不完，整个收件箱同步超时失败、连接也被拖坏。
    pub async fn fetch_headers_from(&mut self, from_uid: u32, uidnext: u32) -> Result<Vec<RemoteHeader>> {
        let from_uid = from_uid.max(1);
        let mut out = Vec::new();
        let mut start = from_uid;
        loop {
            let (set, last) = header_batch(start, uidnext);
            let batch = self.fetch_headers_set(&set, from_uid).await?;
            out.extend(batch);
            if last {
                break;
            }
            start += FETCH_BATCH;
        }
        out.sort_by_key(|h| h.uid);
        out.dedup_by_key(|h| h.uid);
        Ok(out)
    }

    /// 拉取一个 UID 集合（如 "100:124" 或 "125:*"）的邮件头，只保留 UID >= from_uid 的。
    pub async fn fetch_headers_set(&mut self, set: &str, from_uid: u32) -> Result<Vec<RemoteHeader>> {
        let q = "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER] BODY.PEEK[TEXT]<0.2048>)";
        let t = std::time::Instant::now();
        let s = self.sess()?;
        let stream = tmo!(OP_TIMEOUT, s.uid_fetch(set, q))?;
        // 数据传输用更长的上限：慢服务器一批 25 封也可能要几十秒
        let fetches: Vec<_> = tmo!(DATA_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        tracing::debug!("FETCH {set}：{} 封，{} ms", fetches.len(), t.elapsed().as_millis());
        let mut out = Vec::new();
        for f in fetches.iter() {
            let Some(uid) = f.uid else { continue };
            if uid < from_uid {
                continue;
            }
            out.push(RemoteHeader {
                uid,
                flags: flags_of(f),
                internal_date: f.internal_date().map(|d| d.timestamp_millis()).unwrap_or(0),
                size: f.size.unwrap_or(0),
                header: f.header().map(|b| b.to_vec()).unwrap_or_default(),
                text_head: f.text().map(|b| b.to_vec()).unwrap_or_default(),
            });
        }
        out.sort_by_key(|h| h.uid);
        Ok(out)
    }

    /// 按序号取最后 n 封的 UID（不靠 UID 范围）。QQ 等服务器偶尔 UID FETCH n:* 看不到刚到的新邮件，
    /// 但序号（EXISTS）已经算上了它，用序号能把它找出来。
    pub async fn recent_uids_by_seq(&mut self, exists: u32, n: u32) -> Result<Vec<u32>> {
        if exists == 0 {
            return Ok(vec![]);
        }
        let start = exists.saturating_sub(n.saturating_sub(1)).max(1);
        let s = self.sess()?;
        let stream = tmo!(OP_TIMEOUT, s.fetch(format!("{start}:{exists}"), "(UID)"))?;
        let fetches: Vec<_> = tmo!(OP_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        Ok(fetches.iter().filter_map(|f| f.uid).collect())
    }

    /// 只拉标记（同步已读/星标变化）。uids 为空直接返回。
    pub async fn fetch_flags(&mut self, uids: &[u32]) -> Result<Vec<(u32, RemoteFlags)>> {
        if uids.is_empty() {
            return Ok(vec![]);
        }
        let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        let s = self.sess()?;
        let stream = tmo!(OP_TIMEOUT, s.uid_fetch(set, "(UID FLAGS)"))?;
        let fetches: Vec<_> = tmo!(OP_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        Ok(fetches.iter().filter_map(|f| f.uid.map(|u| (u, flags_of(f)))).collect())
    }

    /// 服务器上 UID ≥ from 的邮件（升序）。163 等服务器 UID 稀疏，按 UID 范围分批会发出大量空 FETCH，
    /// 先用它列出真实存在的 UID 再按列表拉。`n:*` 在没有更大 UID 时也会返回最大那封，要过滤掉。
    pub async fn search_uids_from(&mut self, from: u32) -> Result<Vec<u32>> {
        let s = self.sess()?;
        let set = tmo!(OP_TIMEOUT, s.uid_search(format!("UID {from}:*")))?;
        let mut v: Vec<u32> = set.into_iter().filter(|u| *u >= from).collect();
        v.sort_unstable();
        Ok(v)
    }

    /// 服务器上内部日期在 `since`（IMAP 日期格式，如 `14-Sep-2026`）当天及之后的邮件 UID。
    pub async fn search_uids_since(&mut self, since: &str) -> Result<HashSet<u32>> {
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.uid_search(format!("SINCE {since}")))
    }

    pub async fn search_all_uids(&mut self) -> Result<HashSet<u32>> {
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.uid_search("ALL"))
    }

    /// 按头部关键字搜索 UID（如 Message-ID），用于草稿副本的替换与删除。
    /// IMAP 的 HEADER 搜索是子串匹配，所以 Message-ID 会包上尖括号再搜（`<12@x>` 不会命中 `<112@x>`）。
    /// 传入的值可以带或不带尖括号。
    pub async fn search_uids_by_header(&mut self, header: &str, value: &str) -> Result<HashSet<u32>> {
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.uid_search(header_term(header, value)))
    }

    /// 一次 SEARCH 查出多个 Message-ID 的 UID（OR 串，实际由调用方每次最多 `SEARCH_BATCH` 个）。
    pub async fn search_uids_by_message_ids(&mut self, ids: &[String]) -> Result<HashSet<u32>> {
        let mut terms = ids.iter().map(|v| format!("({})", header_term("Message-ID", v)));
        let Some(first) = terms.next() else { return Ok(HashSet::new()) };
        let query = terms.fold(first, |acc, t| format!("OR ({acc}) {t}"));
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.uid_search(query))
    }

    pub async fn fetch_raw(&mut self, uid: u32) -> Result<Vec<u8>> {
        let s = self.sess()?;
        let stream = tmo!(DATA_TIMEOUT, s.uid_fetch(uid.to_string(), "BODY.PEEK[]"))?;
        let fetches: Vec<_> = tmo!(DATA_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        fetches
            .iter()
            .find_map(|f| f.body().map(|b| b.to_vec()))
            .ok_or_else(|| Error::msg("服务器没有返回邮件正文（可能已被其他客户端删除）"))
    }

    /// 邮件大小和 MIME 结构（RFC822.SIZE + BODYSTRUCTURE），一次往返；不下载正文和附件。
    pub async fn fetch_structure(&mut self, uid: u32) -> Result<(u64, PartNode)> {
        let s = self.sess()?;
        let stream = tmo!(OP_TIMEOUT, s.uid_fetch(uid.to_string(), "(UID RFC822.SIZE BODYSTRUCTURE)"))?;
        let fetches: Vec<_> = tmo!(OP_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        let f = fetches
            .iter()
            .find(|f| f.bodystructure().is_some())
            .ok_or_else(|| Error::msg("服务器没有返回邮件结构（可能已被其他客户端删除）"))?;
        let size = f.size.unwrap_or(0) as u64;
        let tree = PartNode::from_imap(f.bodystructure().expect("checked"), "");
        Ok((size, tree))
    }

    /// 按段号下载邮件的若干部分（`1.2`、`1.2.MIME` 这种写法），一次往返；返回 段号 → 原始字节（未解码）。
    pub async fn fetch_sections(&mut self, uid: u32, sections: &[String]) -> Result<std::collections::HashMap<String, Vec<u8>>> {
        use async_imap::imap_proto::{MessageSection, SectionPath};
        let mut out = std::collections::HashMap::new();
        if sections.is_empty() {
            return Ok(out);
        }
        let q = format!("({})", sections.iter().map(|x| format!("BODY.PEEK[{x}]")).collect::<Vec<_>>().join(" "));
        let s = self.sess()?;
        let stream = tmo!(DATA_TIMEOUT, s.uid_fetch(uid.to_string(), q))?;
        let fetches: Vec<_> = tmo!(DATA_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        for sec in sections {
            let (nums, kind) = match sec.strip_suffix(".MIME") {
                Some(n) => (n, Some(MessageSection::Mime)),
                None => (sec.as_str(), None),
            };
            let Ok(path): std::result::Result<Vec<u32>, _> = nums.split('.').map(str::parse).collect() else { continue };
            let sp = SectionPath::Part(path, kind);
            if let Some(b) = fetches.iter().find_map(|f| f.section(&sp)) {
                out.insert(sec.clone(), b.to_vec());
            }
        }
        Ok(out)
    }

    /// 给邮件加/去标记，如 `\\Seen`、`\\Flagged`、`\\Answered`。
    pub async fn store_flag(&mut self, uids: &[u32], flag: &str, add: bool) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        let op = if add { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
        let s = self.sess()?;
        let stream = tmo!(OP_TIMEOUT, s.uid_store(set, format!("{op} ({flag})")))?;
        let _: Vec<_> = tmo!(OP_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        Ok(())
    }

    /// 批量移动：按 `MOVE_BATCH` 分批，每批一条 UID MOVE；没有 MOVE 扩展时每批为 COPY + STORE \Deleted + EXPUNGE。
    pub async fn move_uids(&mut self, uids: &[u32], dest: &str) -> Result<()> {
        for chunk in uids.chunks(MOVE_BATCH) {
            self.move_chunk(chunk, dest).await?;
        }
        Ok(())
    }

    async fn move_chunk(&mut self, uids: &[u32], dest: &str) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        if self.has_cap("MOVE") {
            let s = self.sess()?;
            tmo!(OP_TIMEOUT, s.uid_mv(&set, dest))?;
        } else {
            // 先检查能否清理：否则 COPY 成功、源邮件被标记 \Deleted 之后才失败，留下副本和残留标记
            self.check_expungeable(uids).await?;
            let s = self.sess()?;
            tmo!(OP_TIMEOUT, s.uid_copy(&set, dest))?;
            self.store_flag(uids, "\\Deleted", true).await?;
            self.expunge_uids(uids).await?;
        }
        Ok(())
    }

    pub async fn expunge_uids(&mut self, uids: &[u32]) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        if self.has_cap("UIDPLUS") {
            let s = self.sess()?;
            let stream = tmo!(OP_TIMEOUT, s.uid_expunge(set))?;
            let _: Vec<_> = tmo!(OP_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        } else {
            self.check_expungeable(uids).await?;
            let s = self.sess()?;
            let stream = tmo!(OP_TIMEOUT, s.expunge())?;
            let _: Vec<_> = tmo!(OP_TIMEOUT, stream.try_collect::<Vec<_>>())?;
        }
        Ok(())
    }

    /// 确认 uids 可以安全地过期：没有 UIDPLUS 时，若存在不在 uids 里的 \Deleted 邮件，裸 EXPUNGE 会误删它们，因此拒绝。
    /// 调用方应在打上 \Deleted 或 COPY 之前调用，避免失败后留下半成品。
    pub async fn check_expungeable(&mut self, uids: &[u32]) -> Result<()> {
        if self.has_cap("UIDPLUS") {
            return Ok(());
        }
        let want: HashSet<u32> = uids.iter().copied().collect();
        let s = self.sess()?;
        let deleted = tmo!(OP_TIMEOUT, s.uid_search("DELETED"))?;
        if deleted.iter().any(|u| !want.contains(u)) {
            return Err(Error::msg(
                "服务器不支持 UIDPLUS，且该文件夹里还有其他待清理的邮件；为避免误删，本次未彻底删除",
            ));
        }
        Ok(())
    }

    /// 创建文件夹；已存在时服务器会报错，由调用方决定是否忽略。
    pub async fn create(&mut self, path: &str) -> Result<()> {
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.create(path))
    }

    /// 删除文件夹（里面的邮件随之删除）。
    pub async fn delete_mailbox(&mut self, path: &str) -> Result<()> {
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.delete(path))
    }

    /// 取消订阅文件夹。失败不致命，由调用方忽略。
    pub async fn unsubscribe(&mut self, path: &str) -> Result<()> {
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.unsubscribe(path))
    }

    /// 订阅文件夹（让网页端和手机端可见）。失败不致命，由调用方忽略。
    pub async fn subscribe(&mut self, path: &str) -> Result<()> {
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.subscribe(path))
    }

    /// APPEND 一封邮件到文件夹。`flags` 是不带括号的标志列表（如 `\\Seen`、`\\Draft \\Seen`），或 None。
    /// RFC 3501 要求标志列表用括号包起来；async-imap 原样拼进命令，所以这里统一补上括号。
    pub async fn append(&mut self, path: &str, flags: Option<&str>, data: &[u8]) -> Result<()> {
        let s = self.sess()?;
        let flag_list = flags.map(|f| {
            let t = f.trim();
            if t.starts_with('(') && t.ends_with(')') {
                t.to_string()
            } else {
                format!("({t})")
            }
        });
        tmo!(DATA_TIMEOUT, s.append(path, flag_list.as_deref(), None, data))
    }

    /// IDLE 等待服务器推送（EXISTS/EXPUNGE 等），最多等 `timeout`。返回 false 表示 IDLE 不可用。
    /// IDLE 等待最多 `timeout`。返回服务器是否在这期间推送了变化（EXISTS 等）。
    pub async fn idle_wait(&mut self, timeout: Duration) -> Result<IdleOutcome> {
        if !self.has_cap("IDLE") {
            return Ok(IdleOutcome::Unsupported);
        }
        let session = self.session.take().ok_or_else(|| Error::msg("IMAP 连接已关闭"))?;
        let mut handle = session.idle();
        tmo!(OP_TIMEOUT, handle.init())?;
        let outcome = {
            let (fut, _stop) = handle.wait_with_timeout(timeout);
            match fut.await {
                Ok(async_imap::extensions::idle::IdleResponse::NewData(d)) => {
                    IdleOutcome::NewData(format!("{:?}", d.parsed()))
                }
                _ => IdleOutcome::Timeout,
            }
        };
        let session = tmo!(OP_TIMEOUT, handle.done())?;
        self.session = Some(session);
        Ok(outcome)
    }

    pub async fn noop(&mut self) -> Result<()> {
        let s = self.sess()?;
        tmo!(OP_TIMEOUT, s.noop())
    }

    pub async fn logout(mut self) {
        if let Some(mut s) = self.session.take() {
            let _ = tokio::time::timeout(OP_TIMEOUT, s.logout()).await;
        }
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }
}

/// IDLE 等待的结果。
#[derive(Debug, PartialEq, Eq)]
pub enum IdleOutcome {
    /// 服务器不支持 IDLE
    Unsupported,
    /// 等满时间，服务器没推送
    Timeout,
    /// 服务器推送了变化（原始响应行，只用于日志）
    NewData(String),
}

/// AUTHENTICATE XOAUTH2 的应答：服务器的挑战不需要内容，直接回 SASL 初始响应。
struct XOAuth2Auth {
    sasl: String,
}

impl async_imap::Authenticator for XOAuth2Auth {
    type Response = Vec<u8>;
    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        self.sasl.as_bytes().to_vec()
    }
}

fn flags_of(f: &async_imap::types::Fetch) -> RemoteFlags {
    let mut r = RemoteFlags::default();
    for fl in f.flags() {
        match fl {
            Flag::Seen => r.seen = true,
            Flag::Flagged => r.flagged = true,
            Flag::Answered => r.answered = true,
            Flag::Deleted => r.deleted = true,
            _ => {}
        }
    }
    r
}

/// BODYSTRUCTURE 转成的自有结构（不借用 IMAP 响应）。段号按 RFC 3501：顶层 multipart 的子部分为 1、2…，嵌套为 1.2。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartNode {
    Multipart { subtype: String, children: Vec<PartNode> },
    Leaf(LeafPart),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafPart {
    /// 段号，如 "1"、"2.1"
    pub section: String,
    /// 小写 type/subtype，如 "text/html"
    pub mime: String,
    /// 编码后的字节数（BODYSTRUCTURE 的 octets）
    pub octets: u64,
    /// Content-Disposition: attachment
    pub attachment: bool,
    pub content_id: Option<String>,
}

impl PartNode {
    fn from_imap(b: &async_imap::imap_proto::BodyStructure<'_>, prefix: &str) -> PartNode {
        use async_imap::imap_proto::BodyStructure as B;
        let leaf = |common: &async_imap::imap_proto::BodyContentCommon<'_>, other: &async_imap::imap_proto::BodyContentSinglePart<'_>| {
            PartNode::Leaf(LeafPart {
                section: if prefix.is_empty() { "1".into() } else { prefix.to_string() },
                mime: format!("{}/{}", common.ty.ty, common.ty.subtype).to_ascii_lowercase(),
                octets: other.octets as u64,
                attachment: common.disposition.as_ref().is_some_and(|d| d.ty.eq_ignore_ascii_case("attachment")),
                content_id: other.id.as_ref().map(|c| c.trim_matches(|ch| ch == '<' || ch == '>').to_string()),
            })
        };
        match b {
            B::Multipart { common, bodies, .. } => PartNode::Multipart {
                subtype: common.ty.subtype.to_ascii_lowercase(),
                children: bodies
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let sec = if prefix.is_empty() { (i + 1).to_string() } else { format!("{prefix}.{}", i + 1) };
                        PartNode::from_imap(c, &sec)
                    })
                    .collect(),
            },
            B::Basic { common, other, .. } | B::Text { common, other, .. } | B::Message { common, other, .. } => leaf(common, other),
        }
    }

    /// 所有叶子（文档顺序）
    pub fn leaves(&self) -> Vec<&LeafPart> {
        match self {
            PartNode::Leaf(l) => vec![l],
            PartNode::Multipart { children, .. } => children.iter().flat_map(|c| c.leaves()).collect(),
        }
    }
}

/// 打开大邮件时只下载哪些部分：正文（不是附件的 text/*）和小的内嵌图片（有 Content-ID、不超过 `inline_max` 字节）。
pub fn wanted_leaf(l: &LeafPart, inline_max: u64) -> bool {
    if l.attachment {
        return false;
    }
    if l.mime.starts_with("text/") {
        return true;
    }
    l.content_id.is_some() && l.mime.starts_with("image/") && l.octets <= inline_max
}

/// 用下载到的部分拼一封「骨架邮件」交给 mail-parser：结构和原邮件一样，没下载的部分只有 MIME 头、正文为空。
/// `data` 是 fetch_sections 的结果（键为 "1.2.MIME" / "1.2"）。根节点必须是 multipart。
pub fn build_skeleton(root: &PartNode, data: &std::collections::HashMap<String, Vec<u8>>) -> Vec<u8> {
    fn walk(n: &PartNode, data: &std::collections::HashMap<String, Vec<u8>>, out: &mut Vec<u8>, depth: &mut u32) {
        match n {
            PartNode::Multipart { subtype, children } => {
                *depth += 1;
                let boundary = format!("=_100mail_skel_{depth}");
                out.extend_from_slice(format!("Content-Type: multipart/{subtype}; boundary=\"{boundary}\"\r\n\r\n").as_bytes());
                for c in children {
                    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
                    walk(c, data, out, depth);
                    out.extend_from_slice(b"\r\n");
                }
                out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
            }
            PartNode::Leaf(l) => {
                match data.get(&format!("{}.MIME", l.section)) {
                    Some(h) => {
                        out.extend_from_slice(h);
                        if !h.ends_with(b"\r\n\r\n") && !h.ends_with(b"\n\n") {
                            out.extend_from_slice(b"\r\n");
                        }
                    }
                    None => out.extend_from_slice(format!("Content-Type: {}\r\n\r\n", l.mime).as_bytes()),
                }
                if let Some(b) = data.get(&l.section) {
                    out.extend_from_slice(b);
                }
            }
        }
    }
    let mut out = b"MIME-Version: 1.0\r\n".to_vec();
    let mut depth = 0;
    walk(root, data, &mut out, &mut depth);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_special_use_and_names() {
        assert_eq!(classify_folder("INBOX", None, &[]), FolderRole::Inbox);
        assert_eq!(classify_folder("Whatever", None, &["sent".into()]), FolderRole::Sent);
        assert_eq!(classify_folder("已发送", None, &[]), FolderRole::Sent);
        assert_eq!(classify_folder("Sent Messages", None, &[]), FolderRole::Sent);
        assert_eq!(classify_folder("INBOX.Drafts", Some("."), &[]), FolderRole::Drafts);
        assert_eq!(classify_folder("已删除", None, &[]), FolderRole::Trash);
        assert_eq!(classify_folder("垃圾邮件", None, &[]), FolderRole::Junk);
        assert_eq!(classify_folder("Archive", None, &[]), FolderRole::Archive);
        // QQ 的归档文件夹叫「已归档」，在「其他文件夹」下；100mail 自己建过的叫「100mail归档」
        assert_eq!(classify_folder("&UXZO1mWHTvZZOQ-/&XfJfUmhj-", Some("/"), &[]), FolderRole::Archive);
        assert_eq!(classify_folder("&UXZO1mWHTvZZOQ-/100mail&X1JoYw-", Some("/"), &[]), FolderRole::Archive);
        assert_eq!(classify_folder("工作", None, &[]), FolderRole::Other);
    }

    #[test]
    fn utf7_encodes_folder_names_round_trip() {
        // 与 engine 里归档文件夹的常量一致
        assert_eq!(encode_mailbox_name("归档"), "&X1JoYw-");
        assert_eq!(encode_mailbox_name("INBOX"), "INBOX");
        assert_eq!(encode_mailbox_name("a&b"), "a&-b");
        for name in ["台北", "日本語", "打包失败/Build 2", "工作&生活", "Run failed"] {
            assert_eq!(decode_mailbox_name(&encode_mailbox_name(name)), name);
        }
    }

    #[test]
    fn utf7_decodes_chinese_folder_names() {
        // RFC 3501 示例：~peter/mail/台北/日本語
        assert_eq!(decode_mailbox_name("&U,BTFw-"), "台北");
        assert_eq!(decode_mailbox_name("&ZeVnLIqe-"), "日本語");
        assert_eq!(decode_mailbox_name("INBOX"), "INBOX");
        assert_eq!(decode_mailbox_name("a&-b"), "a&b");
        // 无法解码的字符串原样返回
        assert_eq!(decode_mailbox_name("&!!-"), "&!!-");
    }

    #[test]
    fn segment_uses_server_delimiter_not_dots() {
        // 名字里含点的文件夹不应被截断
        assert_eq!(last_segment("工作/Q1.2024", Some("/")), "Q1.2024");
        assert_eq!(last_segment("报告 v1.2", Some("/")), "报告 v1.2");
        assert_eq!(last_segment("INBOX.Drafts", Some(".")), "Drafts");
        assert_eq!(last_segment("a.b", None), "a.b");
    }

    #[test]
    fn normalizes_attribute_names() {
        assert_eq!(norm_attr("Sent"), "sent");
        assert_eq!(norm_attr("Custom(\"\\\\Trash\")"), "trash");
    }
}

#[cfg(test)]
mod batch_tests {
    use super::header_batch;

    #[test]
    fn header_batches_cover_range_and_end_with_star() {
        assert_eq!(header_batch(100, 200), ("100:124".to_string(), false));
        assert_eq!(header_batch(176, 200), ("176:*".to_string(), true));
        assert_eq!(header_batch(0, 0), ("1:*".to_string(), true));
        assert_eq!(header_batch(5, 1), ("5:*".to_string(), true));
    }

    #[test]
    fn skeleton_keeps_body_and_attachment_order_without_attachment_data() {
        use crate::imap::{build_skeleton, wanted_leaf, LeafPart, PartNode};
        use std::collections::HashMap;
        let leaf = |sec: &str, mime: &str, octets: u64, attachment: bool| {
            PartNode::Leaf(LeafPart { section: sec.into(), mime: mime.into(), octets, attachment, content_id: None })
        };
        let tree = PartNode::Multipart {
            subtype: "mixed".into(),
            children: vec![
                PartNode::Multipart {
                    subtype: "alternative".into(),
                    children: vec![leaf("1.1", "text/plain", 10, false), leaf("1.2", "text/html", 20, false)],
                },
                leaf("2", "application/pdf", 9_000_000, true),
                leaf("3", "application/pdf", 5_000_000, true),
            ],
        };
        assert_eq!(tree.leaves().iter().filter(|l| wanted_leaf(l, 512 * 1024)).count(), 2);
        let mut data: HashMap<String, Vec<u8>> = HashMap::new();
        data.insert("1.1.MIME".into(), b"Content-Type: text/plain; charset=utf-8\r\n\r\n".to_vec());
        data.insert("1.1".into(), "你好".as_bytes().to_vec());
        data.insert("1.2.MIME".into(), b"Content-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n".to_vec());
        data.insert("1.2".into(), b"PGI+5L2g5aW9PC9iPg==".to_vec()); // <b>你好</b>
        data.insert("2.MIME".into(), b"Content-Type: application/pdf; name=\"a.pdf\"\r\nContent-Disposition: attachment; filename=\"a.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\n".to_vec());
        data.insert("3.MIME".into(), b"Content-Type: application/pdf; name=\"b.pdf\"\r\nContent-Disposition: attachment; filename=\"b.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\n".to_vec());
        let skel = build_skeleton(&tree, &data);
        let p = crate::mime::parse_body(&skel);
        assert!(p.html.as_deref().unwrap_or("").contains("<b>你好</b>"), "{:?}", p.html);
        assert_eq!(p.text.as_deref().map(str::trim), Some("你好"));
        let names: Vec<_> = p.attachments.iter().map(|a| (a.filename.as_str(), a.data.len())).collect();
        assert_eq!(names, vec![("a.pdf", 0), ("b.pdf", 0)]);
    }
}
