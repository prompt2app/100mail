//! 授权码向导的内嵌登录窗口（QQ / 163 / 126）。
//!
//! - 窗口标签固定为 `auth-window`，只加载 `providers()` 里配置的登录页。
//! - 导航限制：`on_navigation` 只放行服务商的精确主机（https）和登录流程主机；其他地址一律拦截，
//!   注入脚本不会在第三方页面里运行。
//! - 远程页面拿不到任何百邮命令：capabilities/auth-remote.json 只对该标签、只对精确主机放开
//!   `submit_auth_code` 这一个命令。
//! - `submit_auth_code` 再校验：窗口标签、顶层 URL 的精确主机与 https、16 位授权码（字母或数字），并且只在
//!   「窗口正在等待授权码」（由 open_auth_window 置位）时接受一次；提交后立即清除等待状态。
//! - 窗口销毁事件带上打开时的代数，旧窗口的延迟 Destroyed 不会误报新窗口已关闭。
//! - 授权码不写日志。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::Serialize;
use serde_json::json;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

pub const AUTH_LABEL: &str = "auth-window";
const MAIN_LABEL: &str = "main";
/// 注入脚本模板（占位符 __AUTH_CONFIG__ 替换为 JSON）。
const INJECT_TEMPLATE: &str = include_str!("auth_inject.js");

/// 当前内嵌窗口的代数。每次 open 自增；旧窗口的 Destroyed 只在代数仍相等时才通知主窗口。
static AUTH_GEN: AtomicU64 = AtomicU64::new(0);
/// 等待中的授权码请求：(窗口代数, 服务商 id)。提交一次后清空。
static PENDING: Mutex<Option<(u64, &'static str)>> = Mutex::new(None);

/// 授权码向导的服务商配置。新增服务商只需在这里加一项，并在 capabilities/auth-remote.json 放开主机。
pub struct AuthProvider {
    pub id: &'static str,
    pub name: &'static str,
    pub login_url: &'static str,
    /// 允许回传授权码的精确主机（不含子域名通配）。
    pub hosts: &'static [&'static str],
    /// 登录流程需要跳转到的其他官方主机（只允许导航，不允许回传授权码）。
    pub login_hosts: &'static [&'static str],
    pub name_en: &'static str,
    /// 引导条「进入设置」找不到时的人话路径（中 / 英）。
    pub manual_zh: &'static str,
    pub manual_en: &'static str,
}

pub const PROVIDERS: &[AuthProvider] = &[
    AuthProvider {
        id: "qq",
        name: "QQ 邮箱",
        name_en: "QQ Mail",
        login_url: "https://mail.qq.com/",
        hosts: &["mail.qq.com", "wx.mail.qq.com"],
        // 登录页（扫码 / 账号登录）跳转的 QQ 官方主机，待在真实登录流程中核对
        // 设置里「账号与安全」等带 ↗ 的入口会新开页面去 QQ 账号 / 安全中心（TB LHZP-3471），只放行导航
        login_hosts: &[
            "xui.ptlogin2.qq.com",
            "ssl.ptlogin2.qq.com",
            "graph.qq.com",
            "accounts.qq.com",
            "aq.qq.com",
            "id.qq.com",
        ],
        manual_zh: "请点左下角 设置 → 账号与安全 → 安全设置，开启 IMAP/SMTP 服务",
        manual_en: "Click Settings at the bottom left → Account & security → Security, then enable IMAP/SMTP",
    },
    AuthProvider {
        id: "163",
        name: "网易 163 邮箱",
        name_en: "NetEase 163 Mail",
        login_url: "https://mail.163.com/",
        hosts: &["mail.163.com"],
        login_hosts: &[],
        manual_zh: "请点 设置 → POP3/SMTP/IMAP，开启 IMAP/SMTP 服务并生成客户端授权码",
        manual_en: "Go to Settings → POP3/SMTP/IMAP, enable IMAP/SMTP and generate a client authorization code",
    },
    AuthProvider {
        id: "126",
        name: "网易 126 邮箱",
        name_en: "NetEase 126 Mail",
        login_url: "https://mail.126.com/",
        hosts: &["mail.126.com"],
        login_hosts: &[],
        manual_zh: "请点 设置 → POP3/SMTP/IMAP，开启 IMAP/SMTP 服务并生成客户端授权码",
        manual_en: "Go to Settings → POP3/SMTP/IMAP, enable IMAP/SMTP and generate a client authorization code",
    },
];

pub fn provider(id: &str) -> Option<&'static AuthProvider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

fn is_https_host(url: &Url, hosts: &[&str]) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else { return false };
    let host = host.to_ascii_lowercase();
    hosts.iter().any(|h| host == *h)
}

/// 精确主机白名单：是否允许回传授权码（https + 服务商精确主机）。
pub fn url_allowed(provider: &AuthProvider, url: &Url) -> bool {
    is_https_host(url, provider.hosts)
}

/// 导航白名单：服务商主机或其登录流程主机（均需 https）。
fn navigation_allowed(provider: &AuthProvider, url: &Url) -> bool {
    url_allowed(provider, url) || is_https_host(url, provider.login_hosts)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct AuthCodePayload {
    code: String,
    provider: String,
}

#[derive(Serialize, Clone)]
struct AuthWindowPayload {
    state: &'static str,
}

/// 注入脚本里的界面文案（文案在 locales/menu.*.json 的 auth.*，跟界面语言走）。
fn texts(lang: &str, p: &AuthProvider) -> serde_json::Value {
    let tx = |k: &str| crate::menu::text(lang, k);
    // 服务商名和网页版里的菜单路径：中文界面用中文，其他语言用英文说明
    let (name, manual) = if lang == "zh" { (p.name, p.manual_zh) } else { (p.name_en, p.manual_en) };
    json!({
        "brand": tx("auth.brand"),
        "steps": [tx("auth.step1"), tx("auth.step2"), tx("auth.step3")],
        "loginHint": crate::menu::text_with(lang, "auth.login-hint", &[("name", name)]),
        "serviceHint": tx("auth.service-hint"),
        "codeHint": tx("auth.code-hint"),
        "manualPath": manual,
        "noSettings": tx("auth.no-settings"),
        "goSettings": tx("auth.go-settings"),
        "found": tx("auth.found"),
        "noBridge": tx("auth.no-bridge"),
        "sendFail": tx("auth.send-fail"),
    })
}

/// 打开内嵌登录窗口（已存在则先关掉）。`provider` 为 qq / 163 / 126，`lang` 为 zh / en / ja / ko。
pub fn open(app: &AppHandle, provider_id: &str, lang: &str) -> Result<(), String> {
    let p = provider(provider_id).ok_or_else(|| format!("不支持的邮箱服务商：{provider_id}"))?;
    // 先换代数再关旧窗口：旧窗口的 Destroyed 到达时代数已不匹配，不会发出 closed。
    let gen = AUTH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(old) = app.get_webview_window(AUTH_LABEL) {
        let _ = old.close();
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some((gen, p.id));

    let url: Url = p.login_url.parse().map_err(|e| format!("登录地址无效：{e}"))?;
    let config = json!({ "t": texts(lang, p) });
    let script = INJECT_TEMPLATE.replace("__AUTH_CONFIG__", &config.to_string());
    let title = crate::menu::text_with(lang, "auth.title", &[("name", if lang == "zh" { p.name } else { p.name_en })]);
    let window = WebviewWindowBuilder::new(app, AUTH_LABEL, WebviewUrl::External(url))
        .title(title)
        .inner_size(1000.0, 720.0)
        .min_inner_size(760.0, 560.0)
        .center()
        .initialization_script(&script)
        .on_navigation(move |u| navigation_allowed(p, u))
        // 页面要新开窗口（target=_blank / window.open，比如 QQ 邮箱设置里的「账号与安全」）时，
        // 不另开窗口，改为在授权窗口里接着打开；仍受上面的导航白名单约束（TB LHZP-3471）。
        .on_new_window({
            let app = app.clone();
            move |u, _features| {
                if navigation_allowed(p, &u) {
                    let app = app.clone();
                    // 回调在 WebView 线程上，换到异步线程再导航，避免 Windows 上 WebView2 重入
                    tauri::async_runtime::spawn(async move {
                        if let Some(w) = app.get_webview_window(AUTH_LABEL) {
                            let _ = w.navigate(u);
                        }
                    });
                } else {
                    tracing::info!("授权窗口拦截了新窗口：{}", u.host_str().unwrap_or(""));
                }
                NewWindowResponse::Deny
            }
        })
        .build()
        .map_err(|e| format!("无法打开登录窗口：{e}"))?;
    let app2 = app.clone();
    window.on_window_event(move |ev| {
        if let WindowEvent::Destroyed = ev {
            // 只有仍是当前窗口时才通知；被新窗口替换的旧窗口不通知
            if AUTH_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*pending, Some((g, _)) if g == gen) {
                *pending = None;
            }
            drop(pending);
            let _ = app2.emit_to(MAIN_LABEL, "mail://auth-window", AuthWindowPayload { state: "closed" });
        }
    });
    let _ = app.emit_to(MAIN_LABEL, "mail://auth-window", AuthWindowPayload { state: "opened" });
    Ok(())
}

pub fn close(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(AUTH_LABEL) {
        let _ = w.close();
    }
}

/// 远程页面回传授权码。校验：调用方窗口标签、顶层 URL 的精确主机与 https、16 位授权码（字母或数字）、
/// 窗口处于等待中且服务商一致；通过后清除等待状态，只接受一次。
pub fn submit(app: &AppHandle, webview: &tauri::Webview, code: &str) -> Result<(), String> {
    if webview.label() != AUTH_LABEL {
        return Err("来源不被允许".into());
    }
    let url = webview.url().map_err(|_| "来源不被允许".to_string())?;
    let provider = PROVIDERS
        .iter()
        .find(|p| url_allowed(p, &url))
        .ok_or_else(|| "来源不被允许".to_string())?;
    let code = mail_core::oauth::match_auth_code(code).ok_or_else(|| "授权码格式不对".to_string())?;
    {
        let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        match *pending {
            Some((_, pid)) if pid == provider.id => *pending = None,
            _ => return Err("当前没有等待中的授权码请求".into()),
        }
    }
    app.emit_to(
        MAIN_LABEL,
        "mail://auth-code",
        AuthCodePayload { code, provider: provider.id.to_string() },
    )
    .map_err(|e| e.to_string())?;
    close(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_official_hosts_are_allowed() {
        let qq = provider("qq").unwrap();
        let ok = |s: &str| url_allowed(qq, &Url::parse(s).unwrap());
        assert!(ok("https://mail.qq.com/cgi-bin/frame_html"));
        assert!(ok("https://wx.mail.qq.com/"));
        assert!(!ok("http://mail.qq.com/"), "必须 https");
        assert!(!ok("https://evil.mail.qq.com/"), "不允许任意子域");
        assert!(!ok("https://evil-mail.qq.com.attacker.net/"));
        assert!(!ok("https://qq.com/"));
        assert!(!ok("https://xmail.qq.com/"));
        assert!(!ok("https://mail.163.com/"));
    }

    #[test]
    fn navigation_allows_login_hosts_but_not_strangers() {
        let qq = provider("qq").unwrap();
        let nav = |s: &str| navigation_allowed(qq, &Url::parse(s).unwrap());
        assert!(nav("https://xui.ptlogin2.qq.com/cgi-bin/login"));
        assert!(nav("https://mail.qq.com/"));
        assert!(!nav("https://phish.example.com/"));
        assert!(!nav("http://mail.qq.com/"));
        assert!(nav("https://aq.qq.com/v2/uv_aq/html/reset_pwd/pc_reset_pwd_input_account.html"));
        assert!(nav("https://accounts.qq.com/"));
        assert!(!nav("https://evil.aq.qq.com/"));
        // 安全中心只能导航，不能回传授权码
        assert!(!url_allowed(qq, &Url::parse("https://aq.qq.com/").unwrap()));
    }

    #[test]
    fn each_provider_has_its_own_hosts() {
        let n163 = provider("163").unwrap();
        assert!(url_allowed(n163, &Url::parse("https://mail.163.com/js6/main.jsp").unwrap()));
        assert!(!url_allowed(n163, &Url::parse("https://mail.126.com/").unwrap()));
        assert!(provider("gmail").is_none());
    }
}

// ---------------------------------------------------------------------------
// Tauri 命令（在 lib.rs 的 invoke_handler 里注册）
// ---------------------------------------------------------------------------

type CmdResult<T> = Result<T, String>;

// 必须是 async 命令：Windows 上在同步命令里建窗口会让 WebView2 死锁，
// 窗口白屏、标题栏按钮无响应、关不掉（TB LHZP-3467）。async 命令跑在异步线程上，不占主线程。
#[tauri::command]
pub async fn open_auth_window(app: AppHandle, provider: String, lang: Option<String>) -> CmdResult<()> {
    open(&app, &provider, lang.as_deref().unwrap_or("zh"))
}

#[tauri::command]
pub async fn close_auth_window(app: AppHandle) -> CmdResult<()> {
    close(&app);
    Ok(())
}

/// 仅 capabilities/auth-remote.json 里的远程精确主机页面可调用（其余窗口没有此权限）。
#[tauri::command]
pub fn submit_auth_code(app: AppHandle, webview: tauri::Webview, code: String) -> CmdResult<()> {
    submit(&app, &webview, &code)
}
