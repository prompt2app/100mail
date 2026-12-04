//! 命令行读取 macOS 钥匙串里的授权码 / refresh token。
//!
//! 格式与桌面应用（apps/desktop/src-tauri/src/commands.rs 的 KeyringSecrets）完全一致：
//! 所有密钥合存一条记录（service = com.prompt2app.100mail，account = __vault__，内容是 JSON，键 `pw:<账号id>`、`rt:<账号id>`）。
//! 读取时找不到再回退到旧版逐账号记录。写入只会发生在刷新 OAuth token 时，写之前重新读一次，尽量不覆盖桌面应用的新数据。

use std::sync::Mutex;

use mail_core::cli_support::{password_key, refresh_token_key};
use mail_core::engine::Secrets;
use mail_core::vault_merge::{merge_vault, parse_vault, Vault};
use mail_core::{Error, Result};

const SERVICE: &str = "com.prompt2app.100mail";
const OAUTH_SERVICE: &str = "com.prompt2app.100mail.oauth";
const VAULT_USER: &str = "__vault__";

pub struct KeychainSecrets {
    cache: Mutex<Option<Vault>>,
}

impl KeychainSecrets {
    pub fn new() -> KeychainSecrets {
        KeychainSecrets { cache: Mutex::new(None) }
    }

    /// 读取保险库。内容损坏（不是 JSON 对象）时报错，而不是当作空表：空表写回去会覆盖其它账号的密码和 token。
    fn read_vault() -> Result<Vault> {
        let entry = keyring::Entry::new(SERVICE, VAULT_USER).map_err(kc_err)?;
        match entry.get_password() {
            Ok(json) => parse_vault(&json),
            Err(keyring::Error::NoEntry) => Ok(Vault::new()),
            Err(e) => Err(Error::msg(format!("读取钥匙串失败：{e}。请确认允许 100mail 访问钥匙串"))),
        }
    }

    fn get_with_legacy(&self, key: &str, legacy_service: &str, account_id: &str) -> Result<Option<String>> {
        let mut guard = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_none() {
            *guard = Some(Self::read_vault()?);
        }
        if let Some(v) = guard.as_ref().and_then(|m| m.get(key)) {
            return Ok(Some(v.clone()));
        }
        // 旧版逐账号记录（桌面应用启动时会迁移进保险库；命令行只读不迁移）
        Ok(keyring::Entry::new(legacy_service, account_id).ok().and_then(|e| e.get_password().ok()))
    }

    /// 写入（value = None 为删除）。每次都重新读保险库（不用缓存），只改自己那一项再整体写回；
    /// 读失败或内容损坏时直接返回错误，不写。
    fn write(&self, key: String, value: Option<String>) -> Result<()> {
        // 快照 → 修改 → 写前重读 → 合并（只改本次的键，见 mail_core::vault_merge::merge_vault）
        let before = Self::read_vault()?;
        let mut working = before.clone();
        match value {
            Some(v) => {
                working.insert(key, v);
            }
            None => {
                working.remove(&key);
            }
        }
        let fresh = Self::read_vault()?;
        let merged = merge_vault(fresh, &before, &working);
        let json = serde_json::to_string(&merged).map_err(kc_err)?;
        keyring::Entry::new(SERVICE, VAULT_USER)
            .map_err(kc_err)?
            .set_password(&json)
            .map_err(|e| Error::msg(format!("保存到钥匙串失败：{e}")))?;
        *self.cache.lock().unwrap_or_else(|p| p.into_inner()) = Some(merged);
        Ok(())
    }
}

fn kc_err(e: impl std::fmt::Display) -> Error {
    Error::msg(format!("钥匙串不可用：{e}"))
}

impl Secrets for KeychainSecrets {
    fn get(&self, account_id: &str) -> Result<Option<String>> {
        self.get_with_legacy(&password_key(account_id), SERVICE, account_id)
    }
    fn set(&self, account_id: &str, password: &str) -> Result<()> {
        self.write(password_key(account_id), Some(password.to_string()))
    }
    fn delete(&self, account_id: &str) -> Result<()> {
        self.write(password_key(account_id), None)
    }
    fn get_refresh_token(&self, account_id: &str) -> Result<Option<String>> {
        self.get_with_legacy(&refresh_token_key(account_id), OAUTH_SERVICE, account_id)
    }
    fn set_refresh_token(&self, account_id: &str, token: &str) -> Result<()> {
        self.write(refresh_token_key(account_id), Some(token.to_string()))
    }
    fn delete_refresh_token(&self, account_id: &str) -> Result<()> {
        self.write(refresh_token_key(account_id), None)
    }
}
