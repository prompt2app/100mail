//! 百邮 100mail 邮件内核：不依赖 Tauri，可单独 `cargo test -p mail-core`。
//! 接口约定见仓库根目录 DESIGN.md。

pub mod blocklist;
pub mod carddav;
pub mod cli_support;
pub mod engine;
pub mod export;
pub mod imap;
pub mod mime;
pub mod model;
pub mod oauth;
pub mod providers;
pub mod rules;
pub mod search;
pub mod sanitize;
pub mod sender_icon;
pub mod smtp;
pub mod store;
pub mod update;
pub mod vault_merge;
#[cfg(feature = "vault-store")]
pub mod vault_store;

/// 内核统一错误。Display 文本是给用户看的中文。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Msg(String),
}

impl Error {
    pub fn msg(s: impl Into<String>) -> Self {
        Error::Msg(s.into())
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Msg(format!("本地数据库错误：{e}"))
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Msg(format!("文件读写失败：{e}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// 当前 Unix 毫秒时间戳。
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
