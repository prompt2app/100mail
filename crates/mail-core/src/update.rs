//! 检查新版本：先查 Gitee 发行版（国内快），失败再查 GitHub。
//!
//! 只读取「最新发行版」的版本号和说明，不上报任何信息；下载链接指向官网（国内有 CDN）。

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const GITEE_LATEST: &str = "https://gitee.com/api/v5/repos/prompt2app/100mail/releases/latest";
const GITHUB_LATEST: &str = "https://api.github.com/repos/prompt2app/100mail/releases/latest";
const SITE: &str = "https://prompt2app.dev";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    /// latest 比 current 新
    pub newer: bool,
    /// 发行说明里的要点（去掉 Markdown 标记），最多 8 条
    pub notes: Vec<String>,
    /// 发布时间（ISO 8601，可能为空）
    pub published_at: String,
    /// 这个平台的安装包直链（官网）
    pub download_url: String,
    /// 介绍页（含完整更新日志）
    pub page_url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
}

/// 检查最新版本。platform：`macos` / `windows`（其它平台只给介绍页）。
pub async fn check(current: &str, platform: &str) -> Result<UpdateInfo> {
    let http = client()?;
    let rel = match fetch(&http, GITEE_LATEST).await {
        Ok(r) => r,
        Err(e) => {
            tracing::info!("Gitee 查询新版本失败，改查 GitHub：{e}");
            fetch(&http, GITHUB_LATEST).await?
        }
    };
    Ok(info_from(current, platform, rel))
}

fn info_from(current: &str, platform: &str, rel: Release) -> UpdateInfo {
    let latest = rel.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    let newer = !rel.prerelease && !rel.draft && is_newer(&latest, current);
    let download_url = match platform {
        "macos" => format!("{SITE}/downloads/100mail_{latest}_aarch64.dmg"),
        "windows" => format!("{SITE}/downloads/100mail_{latest}_x64-setup.exe"),
        _ => format!("{SITE}/apps/100mail/"),
    };
    UpdateInfo {
        current: current.to_string(),
        newer,
        notes: notes_from(rel.body.as_deref().unwrap_or("")),
        published_at: rel.published_at.or(rel.created_at).unwrap_or_default(),
        download_url,
        page_url: format!("{SITE}/apps/100mail/"),
        latest,
    }
}

async fn fetch(http: &reqwest::Client, url: &str) -> Result<Release> {
    let resp = http
        .get(url)
        .header("User-Agent", "100mail-update-check")
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| Error::msg(format!("连不上更新服务器：{e}")))?;
    if !resp.status().is_success() {
        return Err(Error::msg(format!("更新服务器返回 {}", resp.status())));
    }
    let text = resp.text().await.map_err(|e| Error::msg(format!("读取更新信息失败：{e}")))?;
    serde_json::from_str(&text).map_err(|e| Error::msg(format!("更新信息格式不对：{e}")))
}

fn client() -> Result<reqwest::Client> {
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = tokio_rustls::rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| Error::msg(format!("网络组件初始化失败：{e}")))
}

/// a 是否比 b 新：按点分数字逐段比较（0.1.10 > 0.1.9），非数字部分忽略。
pub fn is_newer(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split(|c: char| c == '.' || c == '-' || c == '+')
            .map_while(|p| p.parse::<u64>().ok())
            .collect()
    };
    let (x, y) = (parse(a), parse(b));
    for i in 0..x.len().max(y.len()) {
        let (p, q) = (x.get(i).copied().unwrap_or(0), y.get(i).copied().unwrap_or(0));
        if p != q {
            return p > q;
        }
    }
    false
}

/// 从发行说明（Markdown）里取列表项：`- xxx`，去掉 **、`、链接语法；嵌套的子项跳过。
fn notes_from(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(|l| l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")))
        .map(|l| {
            let mut s = l.replace("**", "").replace('`', "");
            // [文字](链接) → 文字
            while let (Some(a), Some(m)) = (s.find('['), s.find("](")) {
                let Some(e) = s[m..].find(')').map(|e| m + e) else { break };
                if a > m {
                    break;
                }
                s = format!("{}{}{}", &s[..a], &s[a + 1..m], &s[e + 1..]);
            }
            s.trim().to_string()
        })
        .filter(|s| !s.is_empty())
        .take(8)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("v0.2.0", "0.1.16"));
        assert!(is_newer("0.1.16.1", "0.1.16"));
        assert!(!is_newer("0.1.16", "0.1.16"));
        assert!(!is_newer("0.1.15", "0.1.16"));
        assert!(!is_newer("garbage", "0.1.16"));
    }

    #[test]
    fn extracts_notes_and_links() {
        let rel = Release {
            tag_name: "v0.1.17".into(),
            body: Some("## 百邮 0.1.17\n\n### 新功能\n\n- **通讯录**：侧栏「更多」\n  - 子项不要\n- 修复 `with:` 搜索，见 [介绍页](https://x.y/)\n\n下载：xxx".into()),
            created_at: Some("2026-12-09T10:00:00+08:00".into()),
            published_at: None,
            prerelease: false,
            draft: false,
        };
        let i = info_from("0.1.16", "macos", rel);
        assert!(i.newer);
        assert_eq!(i.latest, "0.1.17");
        assert_eq!(i.notes, vec!["通讯录：侧栏「更多」", "修复 with: 搜索，见 介绍页"]);
        assert_eq!(i.download_url, "https://prompt2app.dev/downloads/100mail_0.1.17_aarch64.dmg");
        assert_eq!(i.published_at, "2026-12-09T10:00:00+08:00");
    }

    #[test]
    fn prerelease_is_not_offered() {
        let rel = Release { tag_name: "v9.0.0".into(), body: None, created_at: None, published_at: None, prerelease: true, draft: false };
        assert!(!info_from("0.1.16", "windows", rel).newer);
    }
}
