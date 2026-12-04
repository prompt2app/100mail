//! 保险库（所有账号授权码 / refresh token 的 JSON）在系统密钥库里的读写，桌面应用和命令行共用。
//!
//! - macOS：钥匙串里一条记录（service、account = `__vault__`），与旧版完全一样。
//! - Windows：凭据管理器单条凭据最多 2560 字节，账号多了（尤其 Gmail 的 token）会超长，
//!   所以内容超过 [`CHUNK_CHARS`] 时拆成几条：主记录只存 `\u{1}chunks:G:N`，内容在 `__vault__#G.0` … `__vault__#G.(N-1)`。
//!   G 在 0/1 之间轮换：先把新内容写进另一组分片，再改主记录，最后删旧组；中途失败时主记录仍指向完整的旧内容。

/// 每片最多多少个字符（Windows 按 UTF-16 存，1000 字符最多 2000 字节，留余量）。
pub const CHUNK_CHARS: usize = 1000;
const CHUNK_MARK: &str = "\u{1}chunks:";

#[derive(Debug)]
pub enum StoreError {
    /// 读写失败（未授权、密钥库不可用等），附系统给的原因。
    Failed(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Failed(s) => f.write_str(s),
        }
    }
}

fn entry(service: &str, user: &str) -> Result<keyring::Entry, StoreError> {
    keyring::Entry::new(service, user).map_err(|e| StoreError::Failed(e.to_string()))
}

fn get(service: &str, user: &str) -> Result<Option<String>, StoreError> {
    match entry(service, user)?.get_password() {
        Ok(s) => Ok(Some(s)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(StoreError::Failed(e.to_string())),
    }
}

fn chunk_user(user: &str, gen: u8, i: usize) -> String {
    format!("{user}#{gen}.{i}")
}

/// 把内容按字符切片（不会切断多字节字符）。
pub fn split_chunks(s: &str, max_chars: usize) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    chars.chunks(max_chars).map(|c| c.iter().collect()).collect()
}

/// 主记录是分片头时返回 (组号, 分片数)。
fn chunk_head(head: &str) -> Option<(u8, usize)> {
    let rest = head.strip_prefix(CHUNK_MARK)?;
    let (g, n) = rest.split_once(':')?;
    Some((g.trim().parse().ok()?, n.trim().parse().ok()?))
}

/// 读出保险库 JSON；还没有保存过时返回 None。
pub fn read(service: &str, user: &str) -> Result<Option<String>, StoreError> {
    let Some(head) = get(service, user)? else { return Ok(None) };
    let Some((g, n)) = chunk_head(&head) else { return Ok(Some(head)) };
    let mut out = String::new();
    for i in 0..n {
        match get(service, &chunk_user(user, g, i))? {
            Some(part) => out.push_str(&part),
            None => return Err(StoreError::Failed(format!("保险库分片 {i}/{n} 丢失"))),
        }
    }
    Ok(Some(out))
}

/// 写入保险库 JSON（Windows 上超长时分片）。
pub fn write(service: &str, user: &str, json: &str) -> Result<(), StoreError> {
    let old = get(service, user)?.as_deref().and_then(chunk_head);
    let set = |u: &str, v: &str| entry(service, u)?.set_password(v).map_err(|e| StoreError::Failed(e.to_string()));
    if cfg!(windows) && json.chars().count() > CHUNK_CHARS {
        let gen = match old {
            Some((0, _)) => 1,
            _ => 0,
        };
        let parts = split_chunks(json, CHUNK_CHARS);
        for (i, p) in parts.iter().enumerate() {
            set(&chunk_user(user, gen, i), p)?;
        }
        set(user, &format!("{CHUNK_MARK}{gen}:{}", parts.len()))?;
    } else {
        set(user, json)?;
    }
    // 删掉旧的一组分片
    if let Some((g, n)) = old {
        for i in 0..n {
            if let Ok(e) = entry(service, &chunk_user(user, g, i)) {
                let _ = e.delete_credential();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_keeps_multibyte_chars_and_roundtrips() {
        let s = "百邮".repeat(700) + "abc";
        let parts = split_chunks(&s, CHUNK_CHARS);
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| p.chars().count() <= CHUNK_CHARS));
        assert_eq!(parts.concat(), s);
    }

    #[test]
    fn chunk_header_parses() {
        assert_eq!(chunk_head("\u{1}chunks:1:3"), Some((1, 3)));
        assert_eq!(chunk_head("{\"pw:a\":\"x\"}"), None);
    }
}
