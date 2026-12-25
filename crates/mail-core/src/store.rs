//! SQLite 本地存储（rusqlite bundled + FTS5 trigram，适配中文子串搜索）。
//! 每条邮件的索引字段 + 完整 JSON 一起存；带 schema 迁移版本号（PRAGMA user_version）。

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::search;
use crate::model::*;
use crate::Result;

/// 迁移脚本：下标 + 1 即为版本号。只追加，不修改已发布的脚本。
const MIGRATIONS: &[&str] = &[
    r#"
    CREATE TABLE accounts (id TEXT PRIMARY KEY, data TEXT NOT NULL);
    CREATE TABLE folders (
        id TEXT PRIMARY KEY, account_id TEXT NOT NULL, path TEXT NOT NULL, data TEXT NOT NULL,
        uidvalidity INTEGER, last_uid INTEGER NOT NULL DEFAULT 0,
        UNIQUE(account_id, path)
    );
    CREATE TABLE messages (
        id TEXT PRIMARY KEY, account_id TEXT NOT NULL, folder_id TEXT NOT NULL, uid INTEGER NOT NULL,
        thread_id TEXT NOT NULL, date INTEGER NOT NULL, subject TEXT NOT NULL,
        seen INTEGER NOT NULL, flagged INTEGER NOT NULL, answered INTEGER NOT NULL,
        pinned INTEGER NOT NULL, has_attachments INTEGER NOT NULL,
        snooze_until INTEGER, deleted INTEGER NOT NULL DEFAULT 0,
        sum_json TEXT NOT NULL, extra_json TEXT NOT NULL, body_raw TEXT,
        UNIQUE(folder_id, uid)
    );
    CREATE INDEX messages_folder ON messages(folder_id, date);
    CREATE INDEX messages_thread ON messages(account_id, thread_id);
    CREATE VIRTUAL TABLE fts USING fts5(message_id UNINDEXED, subject, body, tokenize = 'trigram');
    CREATE TABLE drafts (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, data TEXT NOT NULL,
        server_folder TEXT, server_uid INTEGER, updated_at INTEGER NOT NULL);
    CREATE TABLE outbox (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, send_at INTEGER NOT NULL,
        status TEXT NOT NULL, data TEXT NOT NULL);
    CREATE TABLE contacts (email TEXT PRIMARY KEY, name TEXT, count INTEGER NOT NULL);
    CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    "#,
    // 第二轮：账号登录方式、黑名单、拦截记录、归档撤销记录、黑名单豁免（恢复时保留）
    r#"
    ALTER TABLE accounts ADD COLUMN auth_type TEXT NOT NULL DEFAULT 'password';
    CREATE TABLE blocklist (id TEXT PRIMARY KEY, pattern TEXT NOT NULL, account_id TEXT NULL,
        created_at INTEGER NOT NULL, hits INTEGER NOT NULL DEFAULT 0, last_hit_at INTEGER NULL,
        UNIQUE(pattern, account_id));
    CREATE TABLE block_log (id TEXT PRIMARY KEY, rule_id TEXT NOT NULL, account_id TEXT NOT NULL,
        from_addr TEXT NOT NULL, subject TEXT NOT NULL, date INTEGER NOT NULL, action TEXT NOT NULL,
        restored INTEGER NOT NULL DEFAULT 0, message_id_header TEXT NULL, dest_folder_id TEXT NULL,
        created_at INTEGER NOT NULL);
    CREATE TABLE undo_moves (token TEXT NOT NULL, message_id TEXT NOT NULL, account_id TEXT NOT NULL,
        from_folder_id TEXT NOT NULL, dest_folder_id TEXT NOT NULL, message_id_header TEXT NULL,
        created_at INTEGER NOT NULL);
    CREATE INDEX undo_moves_token ON undo_moves(token);
    CREATE TABLE block_allow (message_id_header TEXT PRIMARY KEY, created_at INTEGER NOT NULL);
    "#,
    // 第三轮：远程移动/删除的待执行记录。本地行删除前写入，远程完成后删除；启动时据此重放，防止退出时丢邮件。
    r#"
    CREATE TABLE pending_remote (job_id TEXT NOT NULL, seq INTEGER NOT NULL, account_id TEXT NOT NULL,
        op TEXT NOT NULL, uid INTEGER NOT NULL, sum_json TEXT NOT NULL, extra_json TEXT NOT NULL,
        created_at INTEGER NOT NULL, PRIMARY KEY (job_id, seq));
    "#,
    // 第 38 节：收件规则。conditions / action 为 JSON；account_id 为空 = 所有账号。
    r#"
    CREATE TABLE rules (id TEXT PRIMARY KEY, account_id TEXT NULL, enabled INTEGER NOT NULL DEFAULT 1,
        created_at INTEGER NOT NULL, hits INTEGER NOT NULL DEFAULT 0, last_hit_at INTEGER NULL,
        conditions TEXT NOT NULL, action TEXT NOT NULL);
    "#,
    // LHZP-3542：邮箱服务器上的通讯录（CardDAV），按账号整表替换；和本机自动记的 contacts 分开存。
    r#"
    CREATE TABLE server_contacts (account_id TEXT NOT NULL, email TEXT NOT NULL, name TEXT,
        PRIMARY KEY (account_id, email));
    "#,
    // 收件规则可调顺序：position 小的先执行。老规则按原来的创建先后编号，执行结果不变。
    r#"
    ALTER TABLE rules ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
    UPDATE rules SET position = (SELECT COUNT(*) FROM rules r2
        WHERE r2.created_at < rules.created_at OR (r2.created_at = rules.created_at AND r2.id < rules.id));
    "#,
];

/// 停用账号（第 37 节）的子查询：列表、搜索、归档、角标都排除它们的邮件。
/// 账号 JSON 里没有 enabled 字段时 json_extract 为 NULL，按启用处理（serde 默认 true）。
const DISABLED_ACCOUNTS_SQL: &str = "SELECT id FROM accounts WHERE json_extract(data, '$.enabled') = 0";

/// 归档撤销记录的有效期（毫秒）：超过则不再接受撤销。
pub const UNDO_TTL_MS: i64 = 60_000;

/// 一封被归档的邮件，撤销时用来移回原文件夹。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoRow {
    pub message_id: String,
    pub account_id: String,
    pub from_folder_id: String,
    pub dest_folder_id: String,
    pub message_id_header: Option<String>,
}

/// 启动时清理的撤销记录保留时长：10 分钟。
const UNDO_KEEP_MS: i64 = 600_000;

/// 消息中不适合放在列里、但详情需要的字段。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailExtra {
    pub reply_to: Vec<Address>,
    /// From 头里的完整邮箱列表（第一个即 summary.from）。黑名单匹配用，第二轮修复：原先只看第一个。
    #[serde(default)]
    pub from_all: Vec<Address>,
    /// Sender 头（黑名单匹配用，第二轮）。
    #[serde(default)]
    pub sender: Vec<Address>,
    pub bcc: Vec<Address>,
    pub message_id_header: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub text: Option<String>,
    pub has_remote_images: bool,
    pub attachments: Vec<Attachment>,
    /// 大邮件打开时只下载了正文，附件还没下（后台下载完成后改回 false）
    #[serde(default)]
    pub partial: bool,
}

/// 一批未完成的远程移动/删除（重启后重放用）。`op` 是引擎编码的操作描述。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingJob {
    pub job_id: String,
    pub account_id: String,
    pub op: String,
    pub rows: Vec<StoredMessage>,
}

/// 库里一封邮件的完整记录。`body_raw` 为未清洗的 HTML，读取时再清洗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    pub summary: MessageSummary,
    pub uid: u32,
    pub extra: DetailExtra,
    pub body_raw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRow {
    pub folder: Folder,
    pub uidvalidity: Option<u32>,
    pub last_uid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftRow {
    pub draft: Draft,
    pub server_folder: Option<String>,
    pub server_uid: Option<u32>,
}

pub fn role_str(r: FolderRole) -> &'static str {
    match r {
        FolderRole::Inbox => "inbox",
        FolderRole::Sent => "sent",
        FolderRole::Drafts => "drafts",
        FolderRole::Trash => "trash",
        FolderRole::Junk => "junk",
        FolderRole::Archive => "archive",
        FolderRole::All => "all",
        FolderRole::Other => "other",
    }
}

pub fn parse_role(s: &str) -> FolderRole {
    match s {
        "inbox" => FolderRole::Inbox,
        "sent" => FolderRole::Sent,
        "drafts" => FolderRole::Drafts,
        "trash" => FolderRole::Trash,
        "junk" => FolderRole::Junk,
        "archive" => FolderRole::Archive,
        "all" => FolderRole::All,
        _ => FolderRole::Other,
    }
}

pub struct Store {
    conn: Mutex<Connection>,
}

fn json<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|e| crate::Error::msg(format!("序列化失败：{e}")))
}

fn unjson<T: for<'a> Deserialize<'a>>(s: &str) -> rusqlite::Result<T> {
    serde_json::from_str(s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

impl Store {
    /// 打开（不存在则创建）数据库文件并执行迁移。`:memory:` 用于测试。
    pub fn open(path: impl AsRef<Path>) -> Result<Store> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store> {
        // temp_store：列表排序、窗口函数的临时表放内存，不然每次刷新列表都会写临时文件
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA temp_store = MEMORY;")?;
        // 桌面应用与命令行（100mail CLI）可能同时读写同一个库：遇到写锁最多等 5 秒，而不是立刻报错
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let store = Store { conn: Mutex::new(conn) };
        store.migrate()?;
        Ok(store)
    }

    #[cfg(test)]
    fn block_log_count_for_test(&self) -> i64 {
        let c = self.conn.lock().unwrap();
        c.query_row("SELECT COUNT(*) FROM block_log", [], |r| r.get(0)).unwrap()
    }

    /// 当前 schema 版本（测试与诊断用）。
    pub fn schema_version(&self) -> Result<u32> {
        let c = self.conn.lock().unwrap();
        Ok(c.pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    fn migrate(&self) -> Result<()> {
        let c = self.conn.lock().unwrap();
        let current: u32 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate() {
            let version = i as u32 + 1;
            if version <= current {
                continue;
            }
            c.execute_batch(&format!("BEGIN;{sql}\nPRAGMA user_version = {version};COMMIT;"))?;
        }
        Ok(())
    }

    // ---------- 账号 ----------

    pub fn put_account(&self, a: &Account) -> Result<()> {
        let c = self.conn.lock().unwrap();
        let auth = if a.auth_type == AuthType::OAuth2 { "oauth2" } else { "password" };
        c.execute(
            "INSERT INTO accounts(id, data, auth_type) VALUES(?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data, auth_type = excluded.auth_type",
            params![a.id, json(a)?, auth],
        )?;
        Ok(())
    }

    pub fn get_account(&self, id: &str) -> Result<Option<Account>> {
        let c = self.conn.lock().unwrap();
        let s: Option<String> = c
            .query_row("SELECT data FROM accounts WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        Ok(match s {
            Some(s) => Some(unjson(&s)?),
            None => None,
        })
    }

    pub fn list_accounts(&self) -> Result<Vec<Account>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT data FROM accounts ORDER BY rowid")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(unjson(&r?)?);
        }
        Ok(out)
    }

    /// 删除账号及其全部本地数据（不含钥匙串，由调用方处理）。
    pub fn delete_account(&self, id: &str) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM fts WHERE message_id IN (SELECT id FROM messages WHERE account_id = ?1)", params![id])?;
        tx.execute("DELETE FROM messages WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM folders WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM drafts WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM outbox WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM undo_moves WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM pending_remote WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM block_log WHERE account_id = ?1", params![id])?;
        // 只属于该账号的黑名单规则一并删除；所有账号共用的规则保留
        tx.execute("DELETE FROM blocklist WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM rules WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM server_contacts WHERE account_id = ?1", params![id])?;
        tx.execute("DELETE FROM accounts WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    // ---------- 文件夹 ----------

    pub fn put_folder(&self, row: &FolderRow) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO folders(id, account_id, path, data, uidvalidity, last_uid) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data, uidvalidity = excluded.uidvalidity, last_uid = excluded.last_uid
             WHERE data IS NOT excluded.data OR uidvalidity IS NOT excluded.uidvalidity OR last_uid IS NOT excluded.last_uid",
            params![
                row.folder.id,
                row.folder.account_id,
                row.folder.path,
                json(&row.folder)?,
                row.uidvalidity.map(|v| v as i64),
                row.last_uid as i64
            ],
        )?;
        Ok(())
    }

    /// 列出文件夹，未读/总数实时统计（未删除、未稍后的邮件不计入未读? 不，全部计入）。
    pub fn list_folders(&self, account_id: Option<&str>) -> Result<Vec<Folder>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT f.data,
                (SELECT COUNT(*) FROM messages m WHERE m.folder_id = f.id AND m.deleted = 0),
                (SELECT COUNT(*) FROM messages m WHERE m.folder_id = f.id AND m.deleted = 0 AND m.seen = 0)
             FROM folders f WHERE (?1 IS NULL OR f.account_id = ?1) ORDER BY f.account_id, f.rowid",
        )?;
        let rows = st.query_map(params![account_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (data, total, unread) = r?;
            let mut f: Folder = unjson(&data)?;
            f.total = total;
            f.unread = unread;
            out.push(f);
        }
        Ok(out)
    }

    pub fn get_folder(&self, id: &str) -> Result<Option<FolderRow>> {
        let c = self.conn.lock().unwrap();
        let row: Option<(String, Option<i64>, i64)> = c
            .query_row(
                "SELECT data, uidvalidity, last_uid FROM folders WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(match row {
            Some((d, uv, last)) => Some(FolderRow {
                folder: unjson(&d)?,
                uidvalidity: uv.map(|v| v as u32),
                last_uid: last as u32,
            }),
            None => None,
        })
    }

    pub fn folder_by_path(&self, account_id: &str, path: &str) -> Result<Option<Folder>> {
        let c = self.conn.lock().unwrap();
        let s: Option<String> = c
            .query_row(
                "SELECT data FROM folders WHERE account_id = ?1 AND path = ?2",
                params![account_id, path],
                |r| r.get(0),
            )
            .optional()?;
        Ok(match s {
            Some(s) => Some(unjson(&s)?),
            None => None,
        })
    }

    /// 删除一个文件夹（及其邮件）的本地记录。
    pub fn delete_folder(&self, folder_id: &str) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM fts WHERE message_id IN (SELECT id FROM messages WHERE folder_id = ?1)", params![folder_id])?;
        tx.execute("DELETE FROM messages WHERE folder_id = ?1", params![folder_id])?;
        tx.execute("DELETE FROM folders WHERE id = ?1", params![folder_id])?;
        tx.commit()?;
        Ok(())
    }

    /// 删除服务器上已不存在的文件夹（及其邮件）。
    pub fn retain_folders(&self, account_id: &str, keep_paths: &[String]) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        let existing: Vec<(String, String)> = {
            let mut st = tx.prepare("SELECT id, path FROM folders WHERE account_id = ?1")?;
            let rows = st.query_map(params![account_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (id, path) in existing {
            if !keep_paths.contains(&path) {
                tx.execute("DELETE FROM fts WHERE message_id IN (SELECT id FROM messages WHERE folder_id = ?1)", params![id])?;
                tx.execute("DELETE FROM messages WHERE folder_id = ?1", params![id])?;
                tx.execute("DELETE FROM folders WHERE id = ?1", params![id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // ---------- 邮件 ----------

    /// 插入或覆盖一封邮件（按 folder_id + uid 唯一）。调用方负责保留本地字段（pinned、snooze）。
    /// 同步每分钟都会对大量没变化的邮件调用这里：内容一样就不写库；
    /// 主题和正文没变（只改了已读、星标等）就不重建全文索引，否则每天会白写几百 GB。
    pub fn upsert_message(&self, m: &StoredMessage) -> Result<()> {
        let s = &m.summary;
        let sum_json = json(s)?;
        let extra_json = json(&m.extra)?;
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        // (thread_id, subject, sum_json, extra_json, body_raw 是否相同, deleted)
        let old: Option<(String, String, String, String, bool, bool)> = tx
            .query_row(
                "SELECT thread_id, subject, sum_json, extra_json, body_raw IS ?2, deleted FROM messages WHERE id = ?1",
                params![s.id, m.body_raw],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?;
        let mut fts_same = false;
        if let Some((thread_id, subject, old_sum, old_extra, body_same, deleted)) = &old {
            let extra_same = *old_extra == extra_json;
            if extra_same && *body_same && !*deleted && *thread_id == s.thread_id && *old_sum == sum_json {
                return Ok(());
            }
            fts_same = *subject == s.subject
                && (extra_same || unjson::<DetailExtra>(old_extra).is_ok_and(|e| e.text.unwrap_or_default() == m.extra.text.as_deref().unwrap_or_default()));
        }
        tx.execute(
            "INSERT INTO messages(id, account_id, folder_id, uid, thread_id, date, subject, seen, flagged, answered,
                pinned, has_attachments, snooze_until, deleted, sum_json, extra_json, body_raw)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,0,?14,?15,?16)
             ON CONFLICT(id) DO UPDATE SET thread_id=excluded.thread_id, date=excluded.date, subject=excluded.subject,
                seen=excluded.seen, flagged=excluded.flagged, answered=excluded.answered, pinned=excluded.pinned,
                has_attachments=excluded.has_attachments, snooze_until=excluded.snooze_until, deleted=0,
                sum_json=excluded.sum_json, extra_json=excluded.extra_json, body_raw=excluded.body_raw",
            params![
                s.id, s.account_id, s.folder_id, m.uid as i64, s.thread_id, s.date, s.subject,
                s.seen as i64, s.flagged as i64, s.answered as i64, s.pinned as i64,
                s.has_attachments as i64, s.snooze_until, sum_json, extra_json, m.body_raw
            ],
        )?;
        if !fts_same {
            tx.execute("DELETE FROM fts WHERE message_id = ?1", params![s.id])?;
            tx.execute(
                "INSERT INTO fts(message_id, subject, body) VALUES(?1, ?2, ?3)",
                params![s.id, s.subject, m.extra.text.as_deref().unwrap_or_default()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_message(&self, id: &str) -> Result<Option<StoredMessage>> {
        let c = self.conn.lock().unwrap();
        let row = c
            .query_row(
                "SELECT sum_json, uid, extra_json, body_raw FROM messages WHERE id = ?1 AND deleted = 0",
                params![id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?)),
            )
            .optional()?;
        Ok(match row {
            Some((s, uid, e, b)) => Some(StoredMessage {
                summary: unjson(&s)?,
                uid: uid as u32,
                extra: unjson(&e)?,
                body_raw: b,
            }),
            None => None,
        })
    }

    pub fn get_message_by_uid(&self, folder_id: &str, uid: u32) -> Result<Option<StoredMessage>> {
        let id: Option<String> = {
            let c = self.conn.lock().unwrap();
            c.query_row(
                "SELECT id FROM messages WHERE folder_id = ?1 AND uid = ?2",
                params![folder_id, uid as i64],
                |r| r.get(0),
            )
            .optional()?
        };
        match id {
            Some(id) => self.get_message(&id),
            None => Ok(None),
        }
    }

    /// 某文件夹内所有本地 (uid, message_id)。
    /// 还没同步到服务器的本地操作涉及的 UID（移动、删除等）。补拉旧邮件时跳过它们，免得刚移走的又被拉回来。
    pub fn pending_remote_uids(&self, account_id: &str) -> Result<HashSet<u32>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT uid FROM pending_remote WHERE account_id = ?1")?;
        let rows = st.query_map(params![account_id], |r| Ok(r.get::<_, i64>(0)? as u32))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn folder_uids(&self, folder_id: &str) -> Result<Vec<(u32, String)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT uid, id FROM messages WHERE folder_id = ?1 AND deleted = 0 ORDER BY uid")?;
        let rows = st.query_map(params![folder_id], |r| Ok((r.get::<_, i64>(0)? as u32, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 正文还没下载的最新邮件（UID，ID），预取正文用；不含带附件的（可能很大）。
    /// 还没下载正文的邮件（不含废纸篓），新的在前：后台补下正文用，下完后正文也能搜到。
    pub fn without_body(&self, account_id: &str, limit: i64) -> Result<Vec<(String, u32, String)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT folder_id, uid, id FROM messages
              WHERE account_id = ?1 AND deleted = 0 AND body_raw IS NULL
                AND folder_id NOT IN (SELECT id FROM folders WHERE json_extract(data, '$.role') = 'trash')
              ORDER BY date DESC LIMIT ?2",
        )?;
        let rows = st.query_map(params![account_id, limit], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u32, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn recent_without_body(&self, folder_id: &str, since_ms: i64, limit: i64) -> Result<Vec<(u32, String)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT uid, id FROM messages WHERE folder_id = ?1 AND deleted = 0 AND body_raw IS NULL
               AND date >= ?2 ORDER BY date DESC LIMIT ?3",
        )?;
        let rows = st.query_map(params![folder_id, since_ms, limit], |r| Ok((r.get::<_, i64>(0)? as u32, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_messages(&self, ids: &[String]) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        for id in ids {
            tx.execute("DELETE FROM fts WHERE message_id = ?1", params![id])?;
            tx.execute("DELETE FROM messages WHERE id = ?1", params![id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 删除某账号下指定 Message-ID 的本地邮件，返回涉及的文件夹 id。
    /// 删除草稿时用：服务器草稿在本地是 Drafts 文件夹里的普通邮件，删掉后列表/会话立即消失，不用等下一轮同步。
    pub fn delete_messages_by_message_id(&self, account_id: &str, message_id_header: &str) -> Result<Vec<String>> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        let rows: Vec<(String, String)> = {
            let mut st = tx.prepare(
                "SELECT id, folder_id FROM messages WHERE account_id = ?1 AND json_extract(extra_json, '$.messageIdHeader') = ?2",
            )?;
            let iter = st.query_map(params![account_id, message_id_header], |r| Ok((r.get(0)?, r.get(1)?)))?;
            iter.collect::<rusqlite::Result<_>>()?
        };
        let mut folders = Vec::new();
        for (id, folder_id) in rows {
            tx.execute("DELETE FROM fts WHERE message_id = ?1", params![id])?;
            tx.execute("DELETE FROM messages WHERE id = ?1", params![id])?;
            if !folders.contains(&folder_id) {
                folders.push(folder_id);
            }
        }
        tx.commit()?;
        Ok(folders)
    }

    /// 按 Message-ID 删除邮件（不限账号），返回受影响账号的文件夹。
    /// 本地草稿记录丢了（比如旧版本留下的数据）时，删除草稿仍要能把同步回来的服务器副本清掉。
    pub fn delete_messages_by_message_id_all(&self, message_id_header: &str) -> Result<Vec<(String, String)>> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        let rows: Vec<(String, String, String)> = {
            let mut st = tx.prepare(
                "SELECT id, account_id, folder_id FROM messages WHERE json_extract(extra_json, '$.messageIdHeader') = ?1",
            )?;
            let iter = st.query_map(params![message_id_header], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            iter.collect::<rusqlite::Result<_>>()?
        };
        let mut hits = Vec::new();
        for (id, account_id, folder_id) in rows {
            tx.execute("DELETE FROM fts WHERE message_id = ?1", params![id])?;
            tx.execute("DELETE FROM messages WHERE id = ?1", params![id])?;
            let pair = (account_id, folder_id);
            if !hits.contains(&pair) {
                hits.push(pair);
            }
        }
        tx.commit()?;
        Ok(hits)
    }

    /// 某文件夹里是否有 uid 小于 uid_base 的真实邮件，主题相同、日期在 date±tolerance 内。
    /// 发信后核对「已发送」占位用：服务器自动保存副本时可能改写 Message-ID（QQ 会），
    /// 所以按主题 + Date 头匹配，不按 Message-ID。
    pub fn folder_has_real_message_near(
        &self,
        folder_id: &str,
        uid_base: u32,
        subject: &str,
        date: i64,
        tolerance: i64,
    ) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        let found: i64 = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE folder_id = ?1 AND uid < ?2 AND deleted = 0
                AND subject = ?3 AND date BETWEEN ?4 AND ?5)",
            params![folder_id, uid_base as i64, subject, date - tolerance, date + tolerance],
            |r| r.get(0),
        )?;
        Ok(found != 0)
    }

    /// 某文件夹里的本地「已发送占位」（uid >= uid_base 的行）：(id, 主题, 日期)。
    pub fn local_sent_placeholders(&self, folder_id: &str, uid_base: u32) -> Result<Vec<(String, String, i64)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT id, subject, date FROM messages WHERE folder_id = ?1 AND uid >= ?2 AND deleted = 0 ORDER BY date",
        )?;
        let rows = st.query_map(params![folder_id, uid_base as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 清空文件夹（UIDVALIDITY 变化时使用）。
    pub fn clear_folder(&self, folder_id: &str) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM fts WHERE message_id IN (SELECT id FROM messages WHERE folder_id = ?1)", params![folder_id])?;
        tx.execute("DELETE FROM messages WHERE folder_id = ?1", params![folder_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn update_folder_sync(&self, folder_id: &str, uidvalidity: u32, last_uid: u32) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "UPDATE folders SET uidvalidity = ?2, last_uid = ?3 WHERE id = ?1 AND (uidvalidity IS NOT ?2 OR last_uid IS NOT ?3)",
            params![folder_id, uidvalidity as i64, last_uid as i64],
        )?;
        Ok(())
    }

    /// 某个视图（当前文件夹 / 统一视图，可带搜索）里所有未读邮件的 id，不受分页限制。
    /// 「全部设为已读」用：只返回未读的，避免把已经读过的一起改写、也减少服务器 STORE 的量。
    pub fn unseen_message_ids_matching(&self, q: &ListQuery, now: i64) -> Result<Vec<String>> {
        let (filter, params_v) = build_filter(q, now);
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!("SELECT id FROM messages WHERE ({filter}) AND seen = 0"))?;
        let rows = st.query_map(params_from_iter(params_v.iter()), |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 列表查询：统一收件箱、文件夹、置顶、稍后、星标、定时（定时发送见 outbox，这里返回空）。
    pub fn list_messages(&self, q: &ListQuery, now: i64) -> Result<ListResult> {
        let (filter, mut params_v) = build_filter(q, now);
        let threaded = q.threaded;
        // 窗口函数：会话模式下每个线程只保留最新一封。
        let partition = if threaded { "account_id, thread_id" } else { "id" };
        // 只取用得到的列：SELECT * 会把每封邮件的正文也搬进临时表，大文件夹刷新一次要多写近 90 MB
        let cte = format!(
            "WITH f AS (SELECT id, account_id, thread_id, date, pinned, seen, sum_json FROM messages WHERE {filter}),
             r AS (SELECT f.*, ROW_NUMBER() OVER (PARTITION BY {partition} ORDER BY date DESC) AS rn FROM f)"
        );
        let c = self.conn.lock().unwrap();
        let total: i64 = c.query_row(
            &format!("{cte} SELECT COUNT(*) FROM r WHERE rn = 1"),
            params_from_iter(params_v.iter()),
            |r| r.get(0),
        )?;
        params_v.push(Value::Integer(q.limit));
        params_v.push(Value::Integer(q.offset));
        // 会话封数只算当前视图里的（f）：之前按账号统计全部文件夹，会把废纸篓里的 11 封、草稿箱里的 4 封
        // 也算进来，收件箱里明明只有 2 封却显示「19」，对不上列表。
        let sql = format!(
            "{cte} SELECT r.sum_json, (SELECT COUNT(*) FROM f t WHERE t.account_id = r.account_id AND t.thread_id = r.thread_id),
             (SELECT COUNT(*) FROM f t WHERE t.account_id = r.account_id AND t.thread_id = r.thread_id AND t.seen = 0)
             FROM r WHERE rn = 1 ORDER BY pinned DESC, date DESC LIMIT ? OFFSET ?"
        );
        let mut st = c.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(params_v.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        let mut items = Vec::new();
        for row in rows {
            let (s, tc, unread_in_thread) = row?;
            let mut sum: MessageSummary = unjson(&s)?;
            sum.thread_count = tc;
            // 会话模式下只显示最新一封，但会话里只要还有未读（同一视图内），整行就按未读显示，
            // 否则侧栏未读数和列表对不上（例：163 同一封邮件有多份副本，最新那份已读、旧副本未读）
            if threaded && unread_in_thread > 0 {
                sum.seen = false;
            }
            items.push(sum);
        }
        Ok(ListResult { items, total })
    }

    /// 按日期批量归档的统计（第三轮）：视图 + 日期范围，不分页；稍后提醒一律不计。
    /// `exclude_folders` 里的文件夹（归档目标）不计入：与 archive_by_date 的范围保持一致。
    pub fn count_by_date(&self, mailbox: &MailboxRef, range: &DateRange, exclude_folders: &[String]) -> Result<DateCount> {
        let (filter, ps) = date_filter(mailbox, range, exclude_folders);
        let c = self.conn.lock().unwrap();
        let (total, pinned): (i64, i64) = c.query_row(
            &format!("SELECT COUNT(*), COALESCE(SUM(pinned), 0) FROM messages WHERE {filter}"),
            params_from_iter(ps.iter()),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(if range.skip_pinned {
            DateCount { count: total - pinned, skipped_pinned: pinned }
        } else {
            DateCount { count: total, skipped_pinned: 0 }
        })
    }

    /// 远程移动/删除的待执行记录（第三轮）：本地行删除前写入，远程完成后 `delete_pending_job`，启动时重放。
    pub fn put_pending_job(&self, job_id: &str, account_id: &str, op: &str, rows: &[StoredMessage], now: i64) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        for (seq, m) in rows.iter().enumerate() {
            tx.execute(
                "INSERT INTO pending_remote(job_id, seq, account_id, op, uid, sum_json, extra_json, created_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![job_id, seq as i64, account_id, op, m.uid as i64, json(&m.summary)?, json(&m.extra)?, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_pending_job(&self, job_id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM pending_remote WHERE job_id = ?1", params![job_id])?;
        Ok(())
    }

    /// 所有未完成的待执行记录，按写入顺序（同一账号内保持原来的执行顺序）。
    pub fn list_pending_jobs(&self) -> Result<Vec<PendingJob>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT job_id, account_id, op, uid, sum_json, extra_json FROM pending_remote ORDER BY rowid",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out: Vec<PendingJob> = Vec::new();
        for row in rows {
            let (job_id, account_id, op, uid, s, e) = row?;
            let msg = StoredMessage { summary: unjson(&s)?, uid: uid as u32, extra: unjson(&e)?, body_raw: None };
            match out.last_mut() {
                Some(j) if j.job_id == job_id => j.rows.push(msg),
                _ => out.push(PendingJob { job_id, account_id, op, rows: vec![msg] }),
            }
        }
        Ok(out)
    }

    /// 按日期批量归档要移动的邮件（第三轮，不分页）。skip_pinned 时排除置顶。
    /// 按账号、文件夹、UID 排序，调用方可以直接按顺序切成 UID 批次。
    pub fn messages_by_date(&self, mailbox: &MailboxRef, range: &DateRange, exclude_folders: &[String]) -> Result<Vec<StoredMessage>> {
        let (mut filter, ps) = date_filter(mailbox, range, exclude_folders);
        if range.skip_pinned {
            filter.push_str(" AND pinned = 0");
        }
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!(
            "SELECT sum_json, uid, extra_json FROM messages WHERE {filter} ORDER BY account_id, folder_id, uid"
        ))?;
        let rows = st.query_map(params_from_iter(ps.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (s, uid, e) = row?;
            out.push(StoredMessage { summary: unjson(&s)?, uid: uid as u32, extra: unjson(&e)?, body_raw: None });
        }
        Ok(out)
    }

    /// 搜索/列表里的最近邮件，用于联系人与线程合并。
    pub fn thread_ids_for_subject(&self, account_id: &str, normalized_subject: &str) -> Result<Vec<String>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT DISTINCT thread_id FROM messages WHERE account_id = ?1 AND subject LIKE ?2 AND deleted = 0")?;
        let pat = format!("%{}%", normalized_subject);
        let rows = st.query_map(params![account_id, pat], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_thread_id(&self, account_id: &str, from: &str, to: &str) -> Result<usize> {
        let c = self.conn.lock().unwrap();
        Ok(c.execute(
            "UPDATE messages SET thread_id = ?3 WHERE account_id = ?1 AND thread_id = ?2",
            params![account_id, from, to],
        )?)
    }

    /// 稍后提醒到期的邮件：清除 snooze，返回 (id, folder_id, uid, account_id)。
    pub fn take_due_snoozes(&self, now: i64) -> Result<Vec<(String, String, u32, String)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT id, folder_id, uid, account_id FROM messages WHERE snooze_until IS NOT NULL AND snooze_until <= ?1 AND deleted = 0",
        )?;
        let rows = st.query_map(params![now], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u32, r.get(3)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 同一会话（thread_id 已含账号前缀，全局唯一）的全部邮件，按时间正序。
    pub fn messages_in_thread(&self, thread_id: &str) -> Result<Vec<StoredMessage>> {
        let ids: Vec<String> = {
            let c = self.conn.lock().unwrap();
            let mut st = c.prepare("SELECT id FROM messages WHERE thread_id = ?1 AND deleted = 0 ORDER BY date")?;
            let rows = st.query_map(params![thread_id], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut out = Vec::new();
        for id in ids {
            if let Some(m) = self.get_message(&id)? {
                out.push(m);
            }
        }
        Ok(out)
    }

    // ---------- 联系人 ----------

    pub fn bump_contact(&self, email: &str, name: Option<&str>) -> Result<()> {
        let email = email.to_lowercase();
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO contacts(email, name, count) VALUES(?1, ?2, 1)
             ON CONFLICT(email) DO UPDATE SET count = count + 1, name = COALESCE(NULLIF(excluded.name, ''), name)",
            params![email, name],
        )?;
        Ok(())
    }

    /// 通讯录：按往来次数排序；query 非空时按邮箱或名字的子串过滤。
    pub fn list_contacts(&self, query: &str, limit: i64) -> Result<Vec<Contact>> {
        let c = self.conn.lock().unwrap();
        let pat = format!("%{}%", like_escape(&query.trim().to_lowercase()));
        let mut st = c.prepare(
            "SELECT email, name, count FROM contacts WHERE email LIKE ?1 ESCAPE '\\' OR lower(COALESCE(name, '')) LIKE ?1 ESCAPE '\\'
             ORDER BY count DESC, email LIMIT ?2",
        )?;
        let rows = st.query_map(params![pat, limit], |r| {
            Ok(Contact { email: r.get(0)?, name: r.get::<_, Option<String>>(1)?.filter(|s| !s.is_empty()), count: r.get(2)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 从通讯录删除（之后再有往来会重新记下）。
    pub fn delete_contact(&self, email: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM contacts WHERE email = ?1", params![email.to_lowercase()])?;
        Ok(())
    }

    /// 写信联想：本机往来过的人在前（按往来次数），再补服务器通讯录里的人；同一邮箱只出现一次。
    pub fn search_contacts(&self, prefix: &str, limit: i64) -> Result<Vec<Address>> {
        let c = self.conn.lock().unwrap();
        let pat = format!("{}%", like_escape(&prefix.to_lowercase()));
        let mut st = c.prepare(
            "SELECT email, name FROM contacts
             WHERE email LIKE ?1 ESCAPE '\\' OR lower(COALESCE(name, '')) LIKE ?1 ESCAPE '\\'
             ORDER BY count DESC, email LIMIT ?2",
        )?;
        let mut out: Vec<Address> = st
            .query_map(params![pat, limit], |r| {
                Ok(Address { email: r.get(0)?, name: r.get::<_, Option<String>>(1)?.filter(|s| !s.is_empty()) })
            })?
            .collect::<rusqlite::Result<_>>()?;
        if (out.len() as i64) < limit {
            let mut st = c.prepare(
                "SELECT email, name FROM server_contacts
                 WHERE (email LIKE ?1 ESCAPE '\\' OR lower(COALESCE(name, '')) LIKE ?1 ESCAPE '\\')
                   AND account_id NOT IN (SELECT id FROM accounts WHERE json_extract(data, '$.enabled') = 0)
                 ORDER BY COALESCE(NULLIF(name, ''), email) LIMIT ?2",
            )?;
            let more = st.query_map(params![pat, limit * 2], |r| {
                Ok(Address { email: r.get(0)?, name: r.get::<_, Option<String>>(1)?.filter(|s| !s.is_empty()) })
            })?;
            for a in more {
                let a = a?;
                if out.len() as i64 >= limit {
                    break;
                }
                if !out.iter().any(|x| x.email == a.email) {
                    out.push(a);
                }
            }
        }
        Ok(out)
    }

    /// 用服务器上读到的通讯录整表替换这个账号原来的记录。
    pub fn replace_server_contacts(&self, account_id: &str, list: &[Address]) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM server_contacts WHERE account_id = ?1", params![account_id])?;
        {
            let mut st = tx.prepare("INSERT OR IGNORE INTO server_contacts(account_id, email, name) VALUES(?1, ?2, ?3)")?;
            for a in list {
                st.execute(params![account_id, a.email.to_lowercase(), a.name])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// 某个账号的服务器通讯录（按名字排序，没名字的按邮箱排在后面）。
    pub fn list_server_contacts(&self, account_id: &str) -> Result<Vec<Address>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT email, name FROM server_contacts WHERE account_id = ?1
             ORDER BY (name IS NULL OR name = ''), COALESCE(NULLIF(name, ''), email)",
        )?;
        let rows = st.query_map(params![account_id], |r| {
            Ok(Address { email: r.get(0)?, name: r.get::<_, Option<String>>(1)?.filter(|s| !s.is_empty()) })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------- 草稿 ----------

    pub fn put_draft(&self, id: &str, row: &DraftRow, now: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO drafts(id, account_id, data, server_folder, server_uid, updated_at) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data, server_folder = excluded.server_folder,
               server_uid = excluded.server_uid, updated_at = excluded.updated_at",
            params![id, row.draft.account_id, json(&row.draft)?, row.server_folder, row.server_uid.map(|u| u as i64), now],
        )?;
        Ok(())
    }

    pub fn get_draft(&self, id: &str) -> Result<Option<DraftRow>> {
        let c = self.conn.lock().unwrap();
        let row: Option<(String, Option<String>, Option<i64>)> = c
            .query_row(
                "SELECT data, server_folder, server_uid FROM drafts WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(match row {
            Some((d, f, u)) => Some(DraftRow { draft: unjson(&d)?, server_folder: f, server_uid: u.map(|v| v as u32) }),
            None => None,
        })
    }

    /// 本地草稿列表（草稿箱的唯一数据源），按更新时间倒序。
    pub fn list_drafts(&self, account_id: Option<&str>) -> Result<Vec<(String, DraftRow, i64)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT id, data, server_folder, server_uid, updated_at FROM drafts
             WHERE (?1 IS NULL OR account_id = ?1) ORDER BY updated_at DESC",
        )?;
        let rows = st.query_map(params![account_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, data, folder, uid, updated) = row?;
            out.push((
                id,
                DraftRow { draft: unjson(&data)?, server_folder: folder, server_uid: uid.map(|v| v as u32) },
                updated,
            ));
        }
        Ok(out)
    }

    pub fn delete_draft(&self, id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM drafts WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// 按 Message-ID 查邮件所在的账号与文件夹（不删除）。清理已删除/已发送草稿的本地记录时用。
    pub fn message_folders_by_message_id(&self, message_id_header: &str) -> Result<Vec<(String, String)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT account_id, folder_id FROM messages WHERE json_extract(extra_json, '$.messageIdHeader') = ?1",
        )?;
        let rows = st.query_map(params![message_id_header], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------- 发件箱 ----------

    pub fn put_outbox(&self, item: &OutboxItem, account_id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO outbox(id, account_id, send_at, status, data) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(id) DO UPDATE SET send_at = excluded.send_at, status = excluded.status, data = excluded.data",
            params![item.id, account_id, item.send_at, serde_json::to_value(item.status).unwrap().as_str().unwrap_or("pending"), json(item)?],
        )?;
        Ok(())
    }

    pub fn get_outbox(&self, id: &str) -> Result<Option<OutboxItem>> {
        let c = self.conn.lock().unwrap();
        let s: Option<String> = c.query_row("SELECT data FROM outbox WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
        Ok(match s {
            Some(s) => Some(unjson(&s)?),
            None => None,
        })
    }

    /// 未发出（pending/sending/failed）的发件箱项，按发送时间排序。
    pub fn list_outbox(&self) -> Result<Vec<OutboxItem>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT data FROM outbox WHERE status != 'sent' ORDER BY send_at")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(unjson(&r?)?);
        }
        Ok(out)
    }

    pub fn delete_outbox(&self, id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM outbox WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// 条件更新抢占：只有仍为 pending 的项才会变成 sending。返回 false 表示已被撤回或已被处理。
    /// 发送循环与撤回都只走这些条件语句，避免「撤回后又被写回发送」。
    pub fn claim_outbox(&self, item: &OutboxItem) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        let n = c.execute(
            "UPDATE outbox SET status = 'sending', data = ?2 WHERE id = ?1 AND status = 'pending'",
            params![item.id, json(item)?],
        )?;
        Ok(n == 1)
    }

    /// 撤回：只删除 pending 或 failed 的项（sending/sent 不可撤回）。返回 false 表示已经开始发送或已不存在。
    pub fn cancel_outbox(&self, id: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        let n = c.execute("DELETE FROM outbox WHERE id = ?1 AND status IN ('pending', 'failed')", params![id])?;
        Ok(n == 1)
    }

    /// 失败项重新排队（只允许 failed → pending）。
    pub fn requeue_outbox(&self, item: &OutboxItem) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        let n = c.execute(
            "UPDATE outbox SET status = 'pending', send_at = ?2, data = ?3 WHERE id = ?1 AND status = 'failed'",
            params![item.id, item.send_at, json(item)?],
        )?;
        Ok(n == 1)
    }

    /// 启动时把上次未发完、停在 sending 的项改为 failed：发送状态未知，可能已经发出，由用户决定是否重试。
    pub fn recover_sending_outbox(&self) -> Result<Vec<OutboxItem>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT data FROM outbox WHERE status = 'sending'")?;
        let rows: Vec<String> = st.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::new();
        for r in rows {
            let mut item: OutboxItem = unjson(&r)?;
            item.status = OutboxStatus::Failed;
            item.error = Some("应用在发送过程中退出，发送状态未知，可能已经发出。请到「已发送」确认后再重试".into());
            c.execute(
                "UPDATE outbox SET status = 'failed', data = ?2 WHERE id = ?1",
                params![item.id, json(&item)?],
            )?;
            out.push(item);
        }
        Ok(out)
    }

    /// 删除没有对应账号的孤儿数据（账号在同步进行中被删除时可能残留）。
    pub fn purge_orphans(&self) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM fts WHERE message_id IN (SELECT id FROM messages WHERE account_id NOT IN (SELECT id FROM accounts))", [])?;
        tx.execute("DELETE FROM messages WHERE account_id NOT IN (SELECT id FROM accounts)", [])?;
        tx.execute("DELETE FROM folders WHERE account_id NOT IN (SELECT id FROM accounts)", [])?;
        tx.execute("DELETE FROM drafts WHERE account_id NOT IN (SELECT id FROM accounts)", [])?;
        tx.execute("DELETE FROM outbox WHERE account_id NOT IN (SELECT id FROM accounts)", [])?;
        tx.commit()?;
        Ok(())
    }

    /// 某账号下全部邮件 id（删除账号时用于清理附件缓存）。
    pub fn message_ids_for_account(&self, account_id: &str) -> Result<Vec<String>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT id FROM messages WHERE account_id = ?1")?;
        let rows = st.query_map(params![account_id], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }


    // ---------- 收件规则（第 38 节） ----------

    pub fn list_mail_rules(&self) -> Result<Vec<MailRule>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!("{MAIL_RULE_SELECT} ORDER BY position, created_at, id"))?;
        let rows = st.query_map([], mail_rule_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 对某账号生效的启用规则：所有账号共用的 + 只属于该账号的。按列表顺序（上面的先执行）。
    pub fn enabled_mail_rules_for_account(&self, account_id: &str) -> Result<Vec<MailRule>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!(
            "{MAIL_RULE_SELECT} WHERE enabled = 1 AND (account_id IS NULL OR account_id = ?1) ORDER BY position, created_at, id"
        ))?;
        let rows = st.query_map(params![account_id], mail_rule_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_mail_rule(&self, id: &str) -> Result<Option<MailRule>> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row(&format!("{MAIL_RULE_SELECT} WHERE id = ?1"), params![id], mail_rule_row).optional()?)
    }

    pub fn insert_mail_rule(&self, r: &MailRule) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            // 新规则排在最后（优先级最低）
            "INSERT INTO rules(id, account_id, enabled, created_at, hits, last_hit_at, conditions, action, position)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,(SELECT COALESCE(MAX(position), -1) + 1 FROM rules))",
            params![
                r.id,
                r.account_id,
                r.enabled as i64,
                r.created_at,
                r.hits,
                r.last_hit_at,
                json(&r.conditions)?,
                json(&r.action)?
            ],
        )?;
        Ok(())
    }

    /// 按给定 id 顺序重排收件规则（第一个最先执行）。没列出的规则保持相对顺序排在后面。
    pub fn reorder_mail_rules(&self, ids: &[String]) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        let all: Vec<String> = {
            let mut st = tx.prepare("SELECT id FROM rules ORDER BY position, created_at, id")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut order: Vec<&String> = ids.iter().filter(|id| all.contains(id)).collect();
        order.dedup();
        for id in &all {
            if !order.contains(&id) {
                order.push(id);
            }
        }
        for (i, id) in order.iter().enumerate() {
            tx.execute("UPDATE rules SET position = ?2 WHERE id = ?1", params![id, i as i64])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 更新条件、动作、账号范围、启用状态（命中次数不变）。
    pub fn update_mail_rule(&self, r: &MailRule) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.execute(
            "UPDATE rules SET account_id = ?2, enabled = ?3, conditions = ?4, action = ?5 WHERE id = ?1",
            params![r.id, r.account_id, r.enabled as i64, json(&r.conditions)?, json(&r.action)?],
        )? == 1)
    }

    pub fn delete_mail_rule(&self, id: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.execute("DELETE FROM rules WHERE id = ?1", params![id])? == 1)
    }

    pub fn bump_mail_rule(&self, id: &str, by: i64, now: i64) -> Result<()> {
        if by <= 0 {
            return Ok(());
        }
        let c = self.conn.lock().unwrap();
        c.execute("UPDATE rules SET hits = hits + ?2, last_hit_at = ?3 WHERE id = ?1", params![id, by, now])?;
        Ok(())
    }

    // ---------- 黑名单（第二轮） ----------

    pub fn list_block_rules(&self) -> Result<Vec<BlockRule>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT id, pattern, account_id, created_at, hits, last_hit_at FROM blocklist ORDER BY created_at DESC, id",
        )?;
        let rows = st.query_map([], block_rule_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 对某账号生效的规则：全部账号共用的 + 只属于该账号的。
    pub fn block_rules_for_account(&self, account_id: &str) -> Result<Vec<BlockRule>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT id, pattern, account_id, created_at, hits, last_hit_at FROM blocklist
             WHERE account_id IS NULL OR account_id = ?1 ORDER BY created_at, id",
        )?;
        let rows = st.query_map(params![account_id], block_rule_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_block_rule(&self, id: &str) -> Result<Option<BlockRule>> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row(
            "SELECT id, pattern, account_id, created_at, hits, last_hit_at FROM blocklist WHERE id = ?1",
            params![id],
            block_rule_row,
        )
        .optional()?)
    }

    /// 同一 pattern + 同一 account_id 的规则（用于幂等添加）。NULL 账号用 IS 比较。
    pub fn find_block_rule(&self, pattern: &str, account_id: Option<&str>) -> Result<Option<BlockRule>> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row(
            "SELECT id, pattern, account_id, created_at, hits, last_hit_at FROM blocklist
             WHERE pattern = ?1 AND account_id IS ?2 ORDER BY created_at LIMIT 1",
            params![pattern, account_id],
            block_rule_row,
        )
        .optional()?)
    }

    pub fn insert_block_rule(&self, r: &BlockRule) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO blocklist(id, pattern, account_id, created_at, hits, last_hit_at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![r.id, r.pattern, r.account_id, r.created_at, r.hits, r.last_hit_at],
        )?;
        Ok(())
    }

    /// 返回是否真的删除了一条规则。
    pub fn delete_block_rule(&self, id: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.execute("DELETE FROM blocklist WHERE id = ?1", params![id])? == 1)
    }

    pub fn bump_block_rule(&self, id: &str, now: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("UPDATE blocklist SET hits = hits + 1, last_hit_at = ?2 WHERE id = ?1", params![id, now])?;
        Ok(())
    }

    /// 写入拦截记录，并只保留最近 1000 条。
    pub fn insert_block_log(&self, e: &BlockLogEntry, now: i64) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO block_log(id, rule_id, account_id, from_addr, subject, date, action, restored, message_id_header, dest_folder_id, created_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                e.id, e.rule_id, e.account_id, e.from, e.subject, e.date, block_action_str(e.action),
                e.restored as i64, e.message_id_header, e.dest_folder_id, now
            ],
        )?;
        tx.execute(
            "DELETE FROM block_log WHERE id NOT IN (SELECT id FROM block_log ORDER BY created_at DESC, rowid DESC LIMIT 1000)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 按时间倒序取最近的拦截记录。
    pub fn list_block_log(&self, limit: i64) -> Result<Vec<BlockLogEntry>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT id, rule_id, account_id, from_addr, subject, date, action, restored, message_id_header, dest_folder_id
             FROM block_log ORDER BY created_at DESC, rowid DESC LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit], block_log_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_block_log(&self, id: &str) -> Result<Option<BlockLogEntry>> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row(
            "SELECT id, rule_id, account_id, from_addr, subject, date, action, restored, message_id_header, dest_folder_id
             FROM block_log WHERE id = ?1",
            params![id],
            block_log_row,
        )
        .optional()?)
    }

    pub fn set_block_log_restored(&self, id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("UPDATE block_log SET restored = 1 WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// 恢复时选择保留规则：记下 Message-ID，之后同步不再拦截这封邮件。
    pub fn allow_message_header(&self, mid: &str, now: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT OR REPLACE INTO block_allow(message_id_header, created_at) VALUES(?1, ?2)",
            params![mid, now],
        )?;
        Ok(())
    }

    pub fn is_message_allowed(&self, mid: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM block_allow WHERE message_id_header = ?1", params![mid], |r| r.get(0))?;
        Ok(n > 0)
    }

    /// 所有未删除邮件（可按账号过滤）及其文件夹角色，用于「拉黑已有邮件」。
    pub fn live_messages_with_role(&self, account_id: Option<&str>) -> Result<Vec<(StoredMessage, FolderRole)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT m.sum_json, m.uid, m.extra_json, m.body_raw, json_extract(f.data, '$.role')
             FROM messages m JOIN folders f ON f.id = m.folder_id
             WHERE m.deleted = 0 AND (?1 IS NULL OR m.account_id = ?1)
               AND m.account_id NOT IN (SELECT id FROM accounts WHERE json_extract(data, '$.enabled') = 0)",
        )?;
        let rows = st.query_map(params![account_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (s, uid, e, body, role) = row?;
            out.push((
                StoredMessage { summary: unjson(&s)?, uid: uid as u32, extra: unjson(&e)?, body_raw: body },
                parse_role(role.as_deref().unwrap_or("other")),
            ));
        }
        Ok(out)
    }

    // ---------- 归档撤销（第二轮） ----------

    pub fn put_undo_moves(&self, token: &str, rows: &[UndoRow], now: i64) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        for r in rows {
            tx.execute(
                "INSERT INTO undo_moves(token, message_id, account_id, from_folder_id, dest_folder_id, message_id_header, created_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![token, r.message_id, r.account_id, r.from_folder_id, r.dest_folder_id, r.message_id_header, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 取出仍在有效期内的撤销记录（不删除，撤销成功后由调用方删除）。
    pub fn get_undo_moves(&self, token: &str, now: i64) -> Result<Vec<UndoRow>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT message_id, account_id, from_folder_id, dest_folder_id, message_id_header FROM undo_moves
             WHERE token = ?1 AND created_at >= ?2 ORDER BY rowid",
        )?;
        let rows = st.query_map(params![token, now - UNDO_TTL_MS], |r| {
            Ok(UndoRow {
                message_id: r.get(0)?,
                account_id: r.get(1)?,
                from_folder_id: r.get(2)?,
                dest_folder_id: r.get(3)?,
                message_id_header: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_undo_moves(&self, token: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM undo_moves WHERE token = ?1", params![token])?;
        Ok(())
    }

    /// 删掉一个 token 里指定邮件的撤销记录（移动失败的那些，撤销时不该再去找）。
    pub fn delete_undo_rows(&self, token: &str, message_ids: &[String]) -> Result<()> {
        let c = self.conn.lock().unwrap();
        for id in message_ids {
            c.execute("DELETE FROM undo_moves WHERE token = ?1 AND message_id = ?2", params![token, id])?;
        }
        Ok(())
    }

    /// 启动时清理过期的撤销记录。
    pub fn purge_undo_moves(&self, now: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM undo_moves WHERE created_at < ?1", params![now - UNDO_KEEP_MS])?;
        Ok(())
    }

    // ---------- 设置 ----------

    pub fn get_settings(&self) -> Result<Settings> {
        let c = self.conn.lock().unwrap();
        let s: Option<String> = c.query_row("SELECT value FROM kv WHERE key = 'settings'", [], |r| r.get(0)).optional()?;
        let mut settings: Settings = match s {
            Some(s) => unjson(&s)?,
            None => Settings::default(),
        };
        // 一次性迁移（2026-12-04）：撤回发送默认值 10 秒 → 0（直接发送）。老用户存的是旧默认 10，改成 0 并记标记，之后尊重用户自己的选择。
        let migrated: Option<String> = c.query_row("SELECT value FROM kv WHERE key = 'mig_undo_send_0'", [], |r| r.get(0)).optional()?;
        if migrated.is_none() {
            if settings.undo_send_seconds == 10 {
                settings.undo_send_seconds = 0;
                c.execute(
                    "INSERT INTO kv(key, value) VALUES('settings', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![json(&settings)?],
                )?;
            }
            c.execute("INSERT OR REPLACE INTO kv(key, value) VALUES('mig_undo_send_0', '1')", [])?;
        }
        Ok(settings)
    }

    pub fn set_settings(&self, s: &Settings) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO kv(key, value) VALUES('settings', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json(s)?],
        )?;
        Ok(())
    }

    /// 通用键值读取（kv 表）。命令行授权等小配置用，见 cli_support。
    pub fn get_kv(&self, key: &str) -> Result<Option<String>> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row("SELECT value FROM kv WHERE key = ?1", params![key], |r| r.get(0)).optional()?)
    }

    /// 通用键值写入（kv 表）。
    pub fn set_kv(&self, key: &str, value: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO kv(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// 用户是否保存过设置（首次启动判断语言用：没保存过就按系统语言）。
    pub fn settings_saved(&self) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM kv WHERE key = 'settings'", [], |r| r.get(0))?;
        Ok(n > 0)
    }
}

pub fn block_action_str(a: BlockAction) -> &'static str {
    match a {
        BlockAction::Trash => "trash",
        BlockAction::Junk => "junk",
        BlockAction::Delete => "delete",
    }
}

fn parse_block_action(s: &str) -> BlockAction {
    match s {
        "junk" => BlockAction::Junk,
        "delete" => BlockAction::Delete,
        _ => BlockAction::Trash,
    }
}

const MAIL_RULE_SELECT: &str =
    "SELECT id, account_id, enabled, created_at, hits, last_hit_at, conditions, action FROM rules";

fn mail_rule_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MailRule> {
    Ok(MailRule {
        id: r.get(0)?,
        account_id: r.get(1)?,
        enabled: r.get::<_, i64>(2)? != 0,
        created_at: r.get(3)?,
        hits: r.get(4)?,
        last_hit_at: r.get(5)?,
        conditions: unjson(&r.get::<_, String>(6)?)?,
        action: unjson(&r.get::<_, String>(7)?)?,
    })
}

fn block_rule_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<BlockRule> {
    Ok(BlockRule {
        id: r.get(0)?,
        pattern: r.get(1)?,
        account_id: r.get(2)?,
        created_at: r.get(3)?,
        hits: r.get(4)?,
        last_hit_at: r.get(5)?,
    })
}

fn block_log_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<BlockLogEntry> {
    Ok(BlockLogEntry {
        id: r.get(0)?,
        rule_id: r.get(1)?,
        account_id: r.get(2)?,
        from: r.get(3)?,
        subject: r.get(4)?,
        date: r.get(5)?,
        action: parse_block_action(&r.get::<_, String>(6)?),
        restored: r.get::<_, i64>(7)? != 0,
        message_id_header: r.get(8)?,
        dest_folder_id: r.get(9)?,
    })
}

/// 生成列表过滤条件（不含会话折叠）。返回 SQL 片段与参数。
fn build_filter(q: &ListQuery, now: i64) -> (String, Vec<Value>) {
    let mut conds: Vec<String> = vec!["deleted = 0".into()];
    conds.push(format!("account_id NOT IN ({DISABLED_ACCOUNTS_SQL})"));
    let mut ps: Vec<Value> = Vec::new();
    match &q.mailbox {
        MailboxRef::Role { role, account_id } => {
            match account_id {
                Some(acc) => {
                    conds.push("folder_id IN (SELECT id FROM folders WHERE json_extract(data, '$.role') = ? AND account_id = ?)".into());
                    ps.push(Value::Text(role_str(*role).into()));
                    ps.push(Value::Text(acc.clone()));
                }
                None => {
                    conds.push("folder_id IN (SELECT id FROM folders WHERE json_extract(data, '$.role') = ?)".into());
                    ps.push(Value::Text(role_str(*role).into()));
                }
            }
            conds.push("snooze_until IS NULL".into());
        }
        MailboxRef::Folder { folder_id } => {
            conds.push("folder_id = ?".into());
            ps.push(Value::Text(folder_id.clone()));
            conds.push("snooze_until IS NULL".into());
        }
        MailboxRef::Pinned { account_id } => {
            conds.push("pinned = 1".into());
            conds.push("snooze_until IS NULL".into());
            if let Some(acc) = account_id {
                conds.push("account_id = ?".into());
                ps.push(Value::Text(acc.clone()));
            }
        }
        MailboxRef::Everything { account_id } => {
            if let Some(acc) = account_id {
                conds.push("account_id = ?".into());
                ps.push(Value::Text(acc.clone()));
            }
        }
        MailboxRef::Snoozed => conds.push("snooze_until IS NOT NULL".into()),
        MailboxRef::Flagged => conds.push("flagged = 1".into()),
        MailboxRef::Scheduled => conds.push("0 = 1".into()),
    }
    if q.unread_only {
        conds.push("seen = 0".into());
    }
    if let Some(s) = q.search.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let parsed = search::parse(s, now);
        for term in &parsed.text {
            push_text_term(term, &mut conds, &mut ps);
        }
        for f in &parsed.filters {
            push_search_filter(f, &mut conds, &mut ps);
        }
    }
    (conds.join(" AND "), ps)
}

/// 一个全文搜索词：≥3 字符走 FTS5 trigram 子串匹配，更短的退化为 LIKE。
fn push_text_term(term: &str, conds: &mut Vec<String>, ps: &mut Vec<Value>) {
    if term.chars().count() >= 3 {
        // 标题、正文（全文索引），或者发件人 / 收件人的名字、邮箱
        conds.push(
            "(id IN (SELECT message_id FROM fts WHERE fts MATCH ?) \
              OR json_extract(sum_json, '$.from.email') LIKE ? ESCAPE '\\' \
              OR json_extract(sum_json, '$.from.name') LIKE ? ESCAPE '\\' \
              OR EXISTS (SELECT 1 FROM json_each(sum_json, '$.to') j \
                         WHERE json_extract(j.value, '$.email') LIKE ? ESCAPE '\\' OR json_extract(j.value, '$.name') LIKE ? ESCAPE '\\'))"
                .into(),
        );
        ps.push(Value::Text(format!("\"{}\"", term.replace('"', "\"\""))));
        let pat = format!("%{}%", like_escape(term));
        for _ in 0..4 {
            ps.push(Value::Text(pat.clone()));
        }
    } else {
        // 1~2 个字符（中文词大多两个字）FTS5 trigram 索引不到，只能 LIKE。
        // 除了标题和摘要，还要搜正文：只出现在正文里的词（如「分栏」）以前完全搜不到。
        conds.push(
            "(subject LIKE ? ESCAPE '\\' OR sum_json LIKE ? ESCAPE '\\' \
              OR id IN (SELECT message_id FROM fts WHERE body LIKE ? ESCAPE '\\'))"
                .into(),
        );
        let pat = format!("%{}%", like_escape(term));
        for _ in 0..3 {
            ps.push(Value::Text(pat.clone()));
        }
    }
}

/// 把 LIKE 的通配符转义，配合 `ESCAPE '\'` 使用
fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

fn push_search_filter(f: &search::Filter, conds: &mut Vec<String>, ps: &mut Vec<Value>) {
    use search::Filter;
    let like = |v: &str| Value::Text(format!("%{}%", like_escape(v)));
    match f {
        Filter::From(v) => {
            conds.push("(json_extract(sum_json, '$.from.email') LIKE ? ESCAPE '\\' OR json_extract(sum_json, '$.from.name') LIKE ? ESCAPE '\\')".into());
            ps.push(like(v));
            ps.push(like(v));
        }
        Filter::To(v) | Filter::Cc(v) => {
            let key = if matches!(f, Filter::To(_)) { "to" } else { "cc" };
            conds.push(format!(
                "EXISTS (SELECT 1 FROM json_each(sum_json, '$.{key}') j WHERE json_extract(j.value, '$.email') LIKE ? ESCAPE '\\' OR json_extract(j.value, '$.name') LIKE ? ESCAPE '\\')"
            ));
            ps.push(like(v));
            ps.push(like(v));
        }
        Filter::With(v) => {
            conds.push(
                "(json_extract(sum_json, '$.from.email') LIKE ? ESCAPE '\\' \
                 OR EXISTS (SELECT 1 FROM json_each(sum_json, '$.to') j WHERE json_extract(j.value, '$.email') LIKE ? ESCAPE '\\') \
                 OR EXISTS (SELECT 1 FROM json_each(sum_json, '$.cc') j WHERE json_extract(j.value, '$.email') LIKE ? ESCAPE '\\'))"
                    .into(),
            );
            ps.push(like(v));
            ps.push(like(v));
            ps.push(like(v));
        }
        Filter::Subject(v) => {
            conds.push("subject LIKE ? ESCAPE '\\'".into());
            ps.push(like(v));
        }
        Filter::HasAttachments => conds.push("has_attachments = 1".into()),
        Filter::In(role) => {
            conds.push("folder_id IN (SELECT id FROM folders WHERE json_extract(data, '$.role') = ?)".into());
            ps.push(Value::Text(role.clone()));
        }
        Filter::Unread => conds.push("seen = 0".into()),
        Filter::Read => conds.push("seen = 1".into()),
        Filter::Flagged => conds.push("flagged = 1".into()),
        Filter::Since(ms) => {
            conds.push("date >= ?".into());
            ps.push(Value::Integer(*ms));
        }
        Filter::Before(ms) => {
            conds.push("date < ?".into());
            ps.push(Value::Integer(*ms));
        }
    }
}

/// 按日期归档的筛选条件：列表视图（同 build_filter）+ 稍后提醒排除 + 日期范围。
fn date_filter(mailbox: &MailboxRef, range: &DateRange, exclude_folders: &[String]) -> (String, Vec<Value>) {
    let q = ListQuery { mailbox: mailbox.clone(), search: None, unread_only: false, offset: 0, limit: 0, threaded: false };
    let (mut filter, mut ps) = build_filter(&q, 0);
    filter.push_str(" AND snooze_until IS NULL");
    // 本地「已发送占位」服务器上没有这封，不参与按日期统计与归档（真实副本同步回来后再说）
    filter.push_str(" AND uid < ?");
    ps.push(Value::Integer(crate::engine::LOCAL_SENT_UID_BASE as i64));
    if !exclude_folders.is_empty() {
        let marks = vec!["?"; exclude_folders.len()].join(",");
        filter.push_str(&format!(" AND folder_id NOT IN ({marks})"));
        ps.extend(exclude_folders.iter().map(|f| Value::Text(f.clone())));
    }
    if let Some(a) = range.after {
        filter.push_str(" AND date >= ?");
        ps.push(Value::Integer(a));
    }
    if let Some(b) = range.before {
        filter.push_str(" AND date < ?");
        ps.push(Value::Integer(b));
    }
    (filter, ps)
}

#[cfg(test)]
mod outbox_tests {
    use super::*;

    fn item(id: &str, status: OutboxStatus) -> OutboxItem {
        OutboxItem {
            id: id.into(),
            draft: Draft { account_id: "a1".into(), ..Default::default() },
            send_at: 0,
            status,
            error: None,
        }
    }

    #[test]
    fn claim_only_succeeds_for_pending_and_cancel_loses_to_claim() {
        let st = Store::open_in_memory().unwrap();
        st.put_outbox(&item("o1", OutboxStatus::Pending), "a1").unwrap();
        // 发送循环先抢占：撤回必须失败，且行不会被删除
        let mut sending = item("o1", OutboxStatus::Sending);
        assert!(st.claim_outbox(&sending).unwrap());
        assert!(!st.cancel_outbox("o1").unwrap());
        assert!(st.get_outbox("o1").unwrap().is_some());
        // 已在发送中的项不能被再次抢占
        sending.status = OutboxStatus::Sending;
        assert!(!st.claim_outbox(&sending).unwrap());
    }

    #[test]
    fn cancel_wins_when_pending_and_claim_then_fails() {
        let st = Store::open_in_memory().unwrap();
        st.put_outbox(&item("o2", OutboxStatus::Pending), "a1").unwrap();
        assert!(st.cancel_outbox("o2").unwrap());
        // 撤回后发送循环的抢占失败，不会把行写回
        assert!(!st.claim_outbox(&item("o2", OutboxStatus::Sending)).unwrap());
        assert!(st.get_outbox("o2").unwrap().is_none());
    }

    #[test]
    fn retry_only_from_failed_and_sending_is_recovered_as_failed() {
        let st = Store::open_in_memory().unwrap();
        st.put_outbox(&item("o3", OutboxStatus::Pending), "a1").unwrap();
        assert!(st.claim_outbox(&item("o3", OutboxStatus::Sending)).unwrap());
        // 模拟崩溃：重启后 sending 应恢复为 failed，而不是永远卡住
        let recovered = st.recover_sending_outbox().unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(st.get_outbox("o3").unwrap().unwrap().status, OutboxStatus::Failed);
        assert!(st.requeue_outbox(&item("o3", OutboxStatus::Pending)).unwrap());
        // 已经 pending 的项不能再次「重试」
        assert!(!st.requeue_outbox(&item("o3", OutboxStatus::Pending)).unwrap());
    }
}

#[cfg(test)]
mod round2_tests {
    use super::*;

    #[test]
    fn migrates_round1_database_keeping_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        {
            // 模拟第一轮发布的数据库：只执行了迁移 1
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!("BEGIN;{}\nPRAGMA user_version = 1;COMMIT;", MIGRATIONS[0])).unwrap();
            c.execute(
                "INSERT INTO accounts(id, data) VALUES('a1', ?1)",
                params![r##"{"id":"a1","email":"x@y.com","displayName":"x","color":"#000000","imap":{"host":"imap.y.com","port":993,"security":"tls"},"smtp":{"host":"smtp.y.com","port":465,"security":"tls"},"username":"x@y.com","signature":"","status":"ok"}"##],
            )
            .unwrap();
        }
        let st = Store::open(&path).unwrap();
        assert_eq!(st.schema_version().unwrap(), MIGRATIONS.len() as u32);
        let acc = st.get_account("a1").unwrap().expect("旧账号保留");
        assert_eq!(acc.auth_type, AuthType::Password, "旧数据默认 password");
        assert!(st.list_block_rules().unwrap().is_empty());
        // 迁移后 Settings 缺少新字段时取默认值
        let s = st.get_settings().unwrap();
        assert_eq!(s.ui_scale, UiScale::Standard);
        assert_eq!(s.block_action, BlockAction::Trash);
    }

    #[test]
    fn undo_token_expires_after_sixty_seconds() {
        let st = Store::open_in_memory().unwrap();
        let row = UndoRow {
            message_id: "f|1".into(),
            account_id: "a1".into(),
            from_folder_id: "a1:INBOX".into(),
            dest_folder_id: "a1:Archive".into(),
            message_id_header: Some("m@x".into()),
        };
        st.put_undo_moves("t1", &[row.clone()], 1_000_000).unwrap();
        assert_eq!(st.get_undo_moves("t1", 1_000_000 + 59_000).unwrap(), vec![row]);
        assert!(st.get_undo_moves("t1", 1_000_000 + 61_000).unwrap().is_empty(), "超过 60 秒不再接受撤销");
        st.purge_undo_moves(1_000_000 + 700_000).unwrap();
        assert!(st.get_undo_moves("t1", 1_000_000 + 1000).unwrap().is_empty());
    }

    #[test]
    fn block_log_keeps_latest_thousand() {
        let st = Store::open_in_memory().unwrap();
        for i in 0..1005 {
            let e = BlockLogEntry {
                id: format!("l{i}"),
                rule_id: "r".into(),
                account_id: "a".into(),
                from: "f@x.com".into(),
                subject: format!("s{i}"),
                date: i,
                action: BlockAction::Trash,
                restored: false,
                message_id_header: None,
                dest_folder_id: None,
            };
            st.insert_block_log(&e, i).unwrap();
        }
        let all = st.list_block_log(100).unwrap();
        assert_eq!(all.len(), 100);
        assert_eq!(all[0].id, "l1004");
        let c = st.block_log_count_for_test();
        assert_eq!(c, 1000);
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    fn folder(id: &str, acc: &str, role: FolderRole) -> FolderRow {
        FolderRow {
            folder: Folder { id: id.into(), account_id: acc.into(), name: id.into(), path: id.into(), role, unread: 0, total: 0 },
            uidvalidity: None,
            last_uid: 0,
        }
    }

    fn msg(id: &str, folder_id: &str, acc: &str, subject: &str, from: (&str, &str), to: &str, date: i64, seen: bool, att: bool) -> StoredMessage {
        StoredMessage {
            summary: MessageSummary {
                id: id.into(),
                account_id: acc.into(),
                folder_id: folder_id.into(),
                thread_id: id.into(),
                subject: subject.into(),
                from: Address { name: Some(from.0.into()), email: from.1.into() },
                to: vec![Address { name: None, email: to.into() }],
                cc: vec![],
                date,
                snippet: String::new(),
                seen,
                flagged: false,
                pinned: false,
                answered: false,
                has_attachments: att,
                snooze_until: None,
                thread_count: 1,
            },
            uid: id.as_bytes()[1] as u32,
            extra: DetailExtra::default(),
            body_raw: None,
        }
    }

    fn ids(st: &Store, search: &str, mailbox: MailboxRef) -> Vec<String> {
        let q = ListQuery { mailbox, search: Some(search.into()), unread_only: false, offset: 0, limit: 100, threaded: false };
        let mut v: Vec<String> = st.list_messages(&q, 1_000_000_000_000).unwrap().items.into_iter().map(|m| m.id).collect();
        v.sort();
        v
    }

    #[test]
    fn unchanged_rows_are_not_rewritten_and_index_follows_content() {
        let st = Store::open_in_memory().unwrap();
        let writes = || st.conn.lock().unwrap().total_changes();
        let mut f = folder("f1", "a1", FolderRole::Inbox);
        st.put_folder(&f).unwrap();
        let mut m = msg("m1", "f1", "a1", "季度报表", ("Li", "li@x.com"), "me@x.com", 100, false, false);
        m.extra.text = Some("请查收附件内容".into());
        m.body_raw = Some("raw".into());
        st.upsert_message(&m).unwrap();

        // 内容完全一样：一行都不写
        let n = writes();
        st.upsert_message(&m).unwrap();
        st.put_folder(&f).unwrap();
        assert_eq!(writes(), n);

        // 只改已读：只写邮件这一行，不动全文索引，仍能搜到正文
        m.summary.seen = true;
        st.upsert_message(&m).unwrap();
        assert_eq!(writes(), n + 1);
        assert_eq!(st.get_message("m1").unwrap().unwrap(), m);
        assert_eq!(ids(&st, "附件内容", MailboxRef::Folder { folder_id: "f1".into() }), ["m1"]);

        // 正文变了：索引跟着更新
        m.extra.text = Some("会议改到周五下午".into());
        st.upsert_message(&m).unwrap();
        assert_eq!(ids(&st, "改到周五", MailboxRef::Folder { folder_id: "f1".into() }), ["m1"]);
        assert!(ids(&st, "附件内容", MailboxRef::Folder { folder_id: "f1".into() }).is_empty());

        // 只有 body_raw 变了也要存下来
        m.body_raw = Some("raw2".into());
        st.upsert_message(&m).unwrap();
        assert_eq!(st.get_message("m1").unwrap().unwrap().body_raw.as_deref(), Some("raw2"));

        // 游标：变了才写
        st.update_folder_sync("f1", 7, 9).unwrap();
        let n = writes();
        st.update_folder_sync("f1", 7, 9).unwrap();
        assert_eq!(writes(), n);
        f.uidvalidity = Some(7);
        f.last_uid = 10;
        st.put_folder(&f).unwrap();
        assert_eq!(st.get_folder("f1").unwrap().unwrap().last_uid, 10);
    }

    #[test]
    fn search_syntax_filters_across_everything() {
        let st = Store::open_in_memory().unwrap();
        st.put_folder(&folder("a1-inbox", "a1", FolderRole::Inbox)).unwrap();
        st.put_folder(&folder("a1-sent", "a1", FolderRole::Sent)).unwrap();
        st.put_folder(&folder("a2-inbox", "a2", FolderRole::Inbox)).unwrap();
        let day = 86_400_000i64;
        let now = 1_000_000_000_000i64;
        st.upsert_message(&msg("m1", "a1-inbox", "a1", "季度预算报告", ("张三", "zhang@x.com"), "me@a1.com", now - 2 * day, false, true)).unwrap();
        st.upsert_message(&msg("m2", "a1-inbox", "a1", "会议纪要", ("李四", "li@x.com"), "me@a1.com", now - 30 * day, true, false)).unwrap();
        st.upsert_message(&msg("m3", "a1-sent", "a1", "会议安排", ("me", "me@a1.com"), "zhang@x.com", now - 3 * day, true, false)).unwrap();
        st.upsert_message(&msg("m4", "a2-inbox", "a2", "会议邀请", ("张三", "zhang@x.com"), "me@a2.com", now - 1 * day, false, false)).unwrap();
        let all = MailboxRef::Everything { account_id: None };

        assert_eq!(ids(&st, "会议", all.clone()), vec!["m2", "m3", "m4"]);
        assert_eq!(ids(&st, "from:zhang", all.clone()), vec!["m1", "m4"]);
        assert_eq!(ids(&st, "from:张三 has:attachments", all.clone()), vec!["m1"]);
        assert_eq!(ids(&st, "to:zhang", all.clone()), vec!["m3"]);
        assert_eq!(ids(&st, "subject:会议", all.clone()), vec!["m2", "m3", "m4"]);
        assert_eq!(ids(&st, "in:sent", all.clone()), vec!["m3"]);
        assert_eq!(ids(&st, "is:unread", all.clone()), vec!["m1", "m4"]);
        assert_eq!(ids(&st, "会议 is:read", all.clone()), vec!["m2", "m3"]);
        assert_eq!(ids(&st, "last week 会议", all.clone()), vec!["m3", "m4"]);
        assert_eq!(ids(&st, "\"议纪要\"", all.clone()), vec!["m2"]);
        assert_eq!(ids(&st, "会议", MailboxRef::Everything { account_id: Some("a2".into()) }), vec!["m4"]);
        // 三个字符以下退化为 LIKE，且通配符被转义
        assert_eq!(ids(&st, "张%", all.clone()), Vec::<String>::new());
        assert_eq!(ids(&st, "会议", MailboxRef::Role { role: FolderRole::Inbox, account_id: None }), vec!["m2", "m4"]);
    }

    #[test]
    fn short_terms_match_body_text() {
        let st = Store::open_in_memory().unwrap();
        st.put_folder(&folder("a1-inbox", "a1", FolderRole::Inbox)).unwrap();
        let now = 1_000_000_000_000i64;
        // 标题、发件人、摘要里都没有搜索词，只有正文里有（模拟「分栏」只出现在升级日志正文里）
        let mut m = msg("m1", "a1-inbox", "a1", "升级日志", ("通知", "notice@x.com"), "me@a1.com", now, false, false);
        m.extra.text = Some("本次更新新增分栏功能：支持行分栏、列分栏和组内分栏。".into());
        st.upsert_message(&m).unwrap();
        assert_eq!(ids(&st, "分栏", MailboxRef::Everything { account_id: None }), vec!["m1"]);
    }
}

#[cfg(test)]
mod server_contacts_tests {
    use super::*;

    fn a(email: &str, name: Option<&str>) -> Address {
        Address { email: email.into(), name: name.map(str::to_string) }
    }

    #[test]
    fn replace_list_and_search() {
        let st = Store::open_in_memory().unwrap();
        st.bump_contact("wang@x.com", Some("王五")).unwrap();
        st.replace_server_contacts("acc1", &[a("Wang@X.com", Some("王五服务器")), a("wei@y.com", Some("魏")), a("zz@z.com", None)]).unwrap();
        // 列表：有名字的在前、按名字排；邮箱统一小写
        let l = st.list_server_contacts("acc1").unwrap();
        assert_eq!(l.iter().map(|x| x.email.as_str()).collect::<Vec<_>>(), vec!["wang@x.com", "wei@y.com", "zz@z.com"]);
        // 联想：本机往来过的在前，同一邮箱只出现一次（用本机记的名字）
        let s = st.search_contacts("w", 8).unwrap();
        assert_eq!(s, vec![a("wang@x.com", Some("王五")), a("wei@y.com", Some("魏"))]);
        // 按名字也能搜到服务器联系人
        assert_eq!(st.search_contacts("魏", 8).unwrap(), vec![a("wei@y.com", Some("魏"))]);
        // 整表替换
        st.replace_server_contacts("acc1", &[a("new@n.com", None)]).unwrap();
        assert_eq!(st.list_server_contacts("acc1").unwrap().len(), 1);
        // 删除账号时一并删除
        st.delete_account("acc1").unwrap();
        assert!(st.list_server_contacts("acc1").unwrap().is_empty());
    }
}

#[cfg(test)]
mod rule_order_tests {
    use super::*;
    use crate::model::{RuleAction, RuleConditions};

    fn rule(id: &str, created_at: i64) -> MailRule {
        MailRule {
            id: id.into(),
            conditions: RuleConditions { subject_contains: Some(id.into()), ..Default::default() },
            action: RuleAction::MarkRead,
            account_id: None,
            enabled: true,
            created_at,
            hits: 0,
            last_hit_at: None,
        }
    }

    fn ids(v: Vec<MailRule>) -> Vec<String> {
        v.into_iter().map(|r| r.id).collect()
    }

    #[test]
    fn new_rules_go_last_and_reorder_changes_execution_order() {
        let st = Store::open_in_memory().unwrap();
        st.insert_mail_rule(&rule("a", 30)).unwrap();
        st.insert_mail_rule(&rule("b", 10)).unwrap();
        st.insert_mail_rule(&rule("c", 20)).unwrap();
        // 按加入先后排，不看 created_at
        assert_eq!(ids(st.list_mail_rules().unwrap()), ["a", "b", "c"]);
        assert_eq!(ids(st.enabled_mail_rules_for_account("x").unwrap()), ["a", "b", "c"]);

        st.reorder_mail_rules(&["c".into(), "a".into()]).unwrap();
        // 没列出的 b 排到后面
        assert_eq!(ids(st.list_mail_rules().unwrap()), ["c", "a", "b"]);
        assert_eq!(ids(st.enabled_mail_rules_for_account("x").unwrap()), ["c", "a", "b"]);

        st.insert_mail_rule(&rule("d", 1)).unwrap();
        assert_eq!(ids(st.list_mail_rules().unwrap()), ["c", "a", "b", "d"]);
    }

    #[test]
    fn migration_numbers_old_rules_by_creation_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        {
            let c = Connection::open(&path).unwrap();
            let n = MIGRATIONS.len() - 1;
            for (i, sql) in MIGRATIONS[..n].iter().enumerate() {
                c.execute_batch(&format!("BEGIN;{sql}\nPRAGMA user_version = {};COMMIT;", i + 1)).unwrap();
            }
            for (id, t) in [("late", 300), ("early", 100), ("mid", 200)] {
                c.execute(
                    "INSERT INTO rules(id, created_at, conditions, action) VALUES(?1, ?2, '{\"subjectContains\":\"x\"}', '{\"kind\":\"markRead\"}')",
                    params![id, t],
                )
                .unwrap();
            }
        }
        let st = Store::open(&path).unwrap();
        assert_eq!(ids(st.list_mail_rules().unwrap()), ["early", "mid", "late"]);
    }
}
