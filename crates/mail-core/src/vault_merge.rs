//! 钥匙串保险库（所有账号的授权码 / refresh token 合存一条 JSON）的解析与写回合并。
//!
//! 桌面应用（apps/desktop/src-tauri/src/commands.rs 的 with_vault）和命令行（crates/mail-cli 的 keychain.rs）
//! 都会写同一条钥匙串记录。写入前必须重新读一次，只把「本次改动的键」合并进去，别的键保持钥匙串里的最新值，
//! 否则会用旧的内存快照覆盖掉另一个进程刚刷新的 token。这里把这段逻辑做成纯函数，方便不碰真实钥匙串做单元测试。

use std::collections::HashMap;

use crate::{Error, Result};

/// 保险库内容：键 `pw:<账号id>`、`rt:<账号id>`，值是明文密码或 token。
pub type Vault = HashMap<String, String>;

/// 解析保险库 JSON。内容损坏（不是 JSON 对象）时报错而不是当作空表：空表写回去会覆盖其它账号的密码和 token。
pub fn parse_vault(json: &str) -> Result<Vault> {
    serde_json::from_str(json).map_err(|e| {
        Error::msg(format!("钥匙串保险库数据损坏（{e}），已拒绝写入以免覆盖已保存的密码。请打开百邮重新保存账号密码后再试"))
    })
}

/// 合并出要写回钥匙串的内容。
///
/// - `fresh`：写入前重新从钥匙串读到的内容（可能已被另一个进程改过）。
/// - `before`：本进程最初读到、据以修改的快照。
/// - `working`：修改后的内容（`before` 加上本次改动）。
///
/// 规则：相对 `before` 有变化的键（新增、修改、删除）以 `working` 为准；其它键保留 `fresh` 里的值。
pub fn merge_vault(fresh: Vault, before: &Vault, working: &Vault) -> Vault {
    let mut merged = fresh;
    for (k, v) in working {
        if before.get(k) != Some(v) {
            merged.insert(k.clone(), v.clone());
        }
    }
    for k in before.keys() {
        if !working.contains_key(k) {
            merged.remove(k);
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(pairs: &[(&str, &str)]) -> Vault {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn parse_accepts_object_and_empty_object() {
        assert_eq!(parse_vault("{}").unwrap(), Vault::new());
        assert_eq!(parse_vault(r#"{"pw:a":"1"}"#).unwrap(), vault(&[("pw:a", "1")]));
    }

    #[test]
    fn parse_rejects_corrupted_content_instead_of_treating_it_as_empty() {
        for bad in ["", "not json", "[]", "null", r#"{"pw:a":1}"#, r#"{"pw:a""#] {
            let err = parse_vault(bad).unwrap_err().to_string();
            assert!(err.contains("钥匙串保险库数据损坏") && err.contains("已拒绝写入"), "{bad}: {err}");
        }
    }

    #[test]
    fn local_change_is_written_and_other_keys_are_kept() {
        let before = vault(&[("pw:a", "pa"), ("pw:b", "pb")]);
        let mut working = before.clone();
        working.insert("pw:a".into(), "pa-new".into());
        let merged = merge_vault(before.clone(), &before, &working);
        assert_eq!(merged, vault(&[("pw:a", "pa-new"), ("pw:b", "pb")]));
    }

    #[test]
    fn keys_changed_by_another_process_survive_our_write() {
        // 我们只改了 pw:a；另一个进程（命令行）在此期间刷新了 rt:b
        let before = vault(&[("pw:a", "pa"), ("rt:b", "old-token")]);
        let mut working = before.clone();
        working.insert("pw:a".into(), "pa-new".into());
        let fresh = vault(&[("pw:a", "pa"), ("rt:b", "refreshed-token")]);
        let merged = merge_vault(fresh, &before, &working);
        assert_eq!(merged.get("pw:a").map(String::as_str), Some("pa-new"));
        assert_eq!(merged.get("rt:b").map(String::as_str), Some("refreshed-token"), "不应用旧快照覆盖别处刚写入的 token");
    }

    #[test]
    fn unchanged_keys_do_not_overwrite_fresh_values() {
        // 本进程的快照里 rt:b 是旧值，但我们没有改它：写回时必须保留钥匙串里的新值
        let before = vault(&[("rt:b", "old")]);
        let working = before.clone();
        let fresh = vault(&[("rt:b", "new")]);
        assert_eq!(merge_vault(fresh, &before, &working), vault(&[("rt:b", "new")]));
    }

    #[test]
    fn local_deletion_removes_key_even_if_fresh_has_it() {
        let before = vault(&[("pw:a", "pa"), ("pw:b", "pb")]);
        let mut working = before.clone();
        working.remove("pw:a");
        let fresh = vault(&[("pw:a", "pa"), ("pw:b", "pb"), ("rt:c", "tc")]);
        assert_eq!(merge_vault(fresh, &before, &working), vault(&[("pw:b", "pb"), ("rt:c", "tc")]));
    }

    #[test]
    fn new_key_is_added_and_fresh_only_keys_remain() {
        let before = vault(&[]);
        let mut working = before.clone();
        working.insert("pw:new".into(), "x".into());
        let fresh = vault(&[("pw:other", "y")]);
        assert_eq!(merge_vault(fresh, &before, &working), vault(&[("pw:new", "x"), ("pw:other", "y")]));
    }

    #[test]
    fn deleting_a_key_already_gone_elsewhere_is_harmless() {
        let before = vault(&[("pw:a", "pa")]);
        let mut working = before.clone();
        working.remove("pw:a");
        let fresh = vault(&[]);
        assert_eq!(merge_vault(fresh, &before, &working), Vault::new());
    }
}
