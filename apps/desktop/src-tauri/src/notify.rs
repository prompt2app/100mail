//! 新邮件系统通知：每封新邮件一条，标题=发件人，副标题=主题（加粗），正文=摘要两行；
//! 一次同步超过 3 封时，前 3 封各一条，其余合并成「另外 N 封新邮件」。
//!
//! 结构分两层：
//! - 纯函数（拼装文案、决定条数）只依赖 mail-core 的数据类型，不碰 AppHandle，便于单元测试；
//! - 发送层：macOS 打包后用 UNUserNotificationCenter（支持副标题、前台也展示）；
//!   其它情况（开发模式的裸可执行文件、Windows/Linux）退回 tauri-plugin-notification，主题放正文第一行。

use mail_core::model::{Address, MessageSummary, NewMailEvent, NEW_MAIL_ITEMS};
use serde::Serialize;
#[cfg(not(target_os = "macos"))]
use tauri::Emitter;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

/// 合并通知的标题（与应用内 toast 的说法保持一致）。
/// 摘要每行最多的字符数（大约两行、每行一百来个字符的宽度，这里取保守值）。
const SNIPPET_LINE_CHARS: usize = 60;
/// 摘要最多几行，超出的末尾加省略号。
const SNIPPET_LINES: usize = 2;
/// 点击系统通知后发给前端的事件名（前端据此切到邮件所在视图并打开正文）。
const OPEN_MESSAGE_EVENT: &str = "mail://open-message";
/// 插件通知里存放邮件定位信息的 extra 键。
const EXTRA_ACCOUNT: &str = "accountId";
const EXTRA_MESSAGE: &str = "messageId";

/// 一条通知点击后要打开的邮件。合并通知（「另外 N 封」）没有对应的单封邮件，为 None。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTarget {
    pub account_id: String,
    pub message_id: String,
}

/// 发给前端的「打开邮件」事件载荷。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OpenMessagePayload {
    pub account_id: String,
    pub message_id: String,
}

/// 一条待发送的系统通知（纯数据，与平台无关）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    pub title: String,
    /// 副标题（主题）；合并通知没有副标题时为空串。
    pub subtitle: String,
    pub body: String,
    /// 点击后打开的邮件；合并通知为 None（点击只把主窗口叫到前面）。
    pub target: Option<OpenTarget>,
}

impl Banner {
    /// 不支持副标题的平台（插件）用：主题放正文第一行，摘要接在后面。
    pub fn plain_body(&self) -> String {
        match (self.subtitle.is_empty(), self.body.is_empty()) {
            (true, _) => self.body.clone(),
            (false, true) => self.subtitle.clone(),
            (false, false) => format!("{}\n{}", self.subtitle, self.body),
        }
    }
}

/// 发件人显示名：有名字用名字，否则用地址；都没有时给一个占位。
pub fn sender_label(from: &Address, lang: &str) -> String {
    if let Some(name) = from.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return name.to_string();
    }
    let email = from.email.trim();
    if email.is_empty() {
        crate::menu::text(lang, "notify.unknown-sender")
    } else {
        email.to_string()
    }
}

/// 主题：空主题显示为「（无主题）」，与列表里的写法一致。
pub fn subject_label(subject: &str, lang: &str) -> String {
    let s = subject.trim();
    if s.is_empty() {
        crate::menu::text(lang, "notify.no-subject")
    } else {
        s.to_string()
    }
}

/// 摘要折成最多 `SNIPPET_LINES` 行：先把空白压成单个空格，再按字符数切行（不会切断中文字符）。
/// 超出部分在最后一行末尾加「…」。
pub fn preview_lines(snippet: &str) -> String {
    let text = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = text.chars().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut pos = 0;
    for i in 0..SNIPPET_LINES {
        if pos >= chars.len() {
            break;
        }
        let end = (pos + SNIPPET_LINE_CHARS).min(chars.len());
        let mut line: String = chars[pos..end].iter().collect();
        pos = end;
        if i + 1 == SNIPPET_LINES && pos < chars.len() {
            line.push('…');
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// 一封邮件对应的一条通知：标题=发件人，副标题=主题，正文=摘要两行。
pub fn banner_of(m: &MessageSummary, lang: &str) -> Banner {
    Banner {
        title: sender_label(&m.from, lang),
        subtitle: subject_label(&m.subject, lang),
        body: preview_lines(&m.snippet),
        target: Some(OpenTarget { account_id: m.account_id.clone(), message_id: m.id.clone() }),
    }
}

/// 决定一次 `NewMail` 事件要发的通知：
/// - 前 `NEW_MAIL_ITEMS` 封各一条；
/// - 总数超出的部分合并成一条「另外 N 封新邮件」。
///
/// 旧版本发来的事件没有 `items`，这时退回到只用 `latest` 一封。
pub fn plan_banners(ev: &NewMailEvent, lang: &str) -> Vec<Banner> {
    let fallback = std::slice::from_ref(&ev.latest);
    let items: &[MessageSummary] = if ev.items.is_empty() { fallback } else { &ev.items };
    let shown = &items[..items.len().min(NEW_MAIL_ITEMS)];
    let mut out: Vec<Banner> = shown.iter().map(|m| banner_of(m, lang)).collect();
    let rest = ev.count - shown.len() as i64;
    if rest > 0 {
        out.push(Banner {
            title: crate::menu::text(lang, "notify.title"),
            subtitle: String::new(),
            body: crate::menu::text_with(lang, "notify.more", &[("n", &rest.to_string())]),
            target: None,
        });
    }
    out
}

/// 发出一次新邮件事件的全部通知，并写日志：发了几条、走的哪条路径、有没有错误。
pub fn notify_new_mail(app: &AppHandle, ev: &NewMailEvent) {
    let banners = plan_banners(ev, &crate::menu::current_lang(app));
    let backend = backend_name();
    tracing::info!(
        "新邮件通知：账号 {} 本轮新增 {} 封，发出 {} 条通知（通道：{}）",
        ev.account_id,
        ev.count,
        banners.len(),
        backend
    );
    for b in &banners {
        deliver(app, b);
    }
}

/// 自测用：发一条测试横幅。
pub fn test_banner(app: &AppHandle) {
    let b = Banner {
        title: "100mail 百邮 测试".into(),
        subtitle: "这是一条测试通知".into(),
        body: "如果你看到它，说明系统通知正常。".into(),
        target: None,
    };
    tracing::info!("测试通知（通道：{}）", backend_name());
    deliver(app, &b);
}

/// 当前使用的通知通道，只用于日志。
/// UNUserNotificationCenter 是否已获授权。ad-hoc 签名（没有开发者证书）的应用会被系统直接拒绝
/// （「Notifications are not allowed for this application」），这时退回插件路径（NSUserNotificationCenter）。
#[cfg(target_os = "macos")]
static UN_AUTHORIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "macos")]
fn use_un() -> bool {
    mac::is_bundled() && UN_AUTHORIZED.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(target_os = "macos")]
fn backend_name() -> &'static str {
    if use_un() {
        "UNUserNotificationCenter"
    } else {
        "tauri-plugin-notification"
    }
}

#[cfg(not(target_os = "macos"))]
fn backend_name() -> &'static str {
    "tauri-plugin-notification"
}

#[cfg(target_os = "macos")]
fn deliver(app: &AppHandle, b: &Banner) {
    if use_un() {
        mac::deliver(b);
    } else {
        plugin_deliver(app, b);
    }
}

#[cfg(not(target_os = "macos"))]
fn deliver(app: &AppHandle, b: &Banner) {
    plugin_deliver(app, b);
}

/// 插件路径。注意：插件在 macOS 上是异步发送、错误在插件内部被吞掉，这里只能确认「已交出」。
/// 单封邮件的通知带上账号 id 和邮件 id（extra），Windows / Linux 点击后由 `install_click_handler` 取回并打开。
fn plugin_deliver(app: &AppHandle, b: &Banner) {
    let mut builder = app.notification().builder().title(&b.title).body(b.plain_body());
    if let Some(t) = &b.target {
        builder = builder.extra(EXTRA_ACCOUNT, &t.account_id).extra(EXTRA_MESSAGE, &t.message_id);
    }
    match builder.show() {
        Ok(()) => tracing::info!("通知已交给插件：{}", b.title),
        Err(e) => tracing::warn!("通知交给插件失败：{e}"),
    }
}

/// 启动时调用一次。macOS 打包后：注册前台也展示横幅、处理点击的代理；通知开着则请求一次授权（系统弹窗只出现一次）。
#[cfg(target_os = "macos")]
pub fn init(app: &AppHandle, notifications_on: bool) {
    if !mac::is_bundled() {
        return;
    }
    mac::install_delegate(app.clone());
    if notifications_on {
        let rx = mac::start_authorization();
        tauri::async_runtime::spawn(async move {
            let granted = rx.await.unwrap_or(false);
            UN_AUTHORIZED.store(granted, std::sync::atomic::Ordering::Relaxed);
            tracing::info!(
                "通知授权（启动时）：{}",
                if granted { "已允许，使用 UNUserNotificationCenter" } else { "未允许，退回插件通知（NSUserNotificationCenter）" }
            );
        });
    }
}

/// Windows / Linux：注册插件的点击回调。点通知正文（tap）时显示主窗口；单封邮件的通知再让前端打开那封邮件
/// （TB LHZP-3468：之前 Windows 上点通知只会弹出窗口，跳不到邮件）。
#[cfg(not(target_os = "macos"))]
pub fn init(app: &AppHandle, _notifications_on: bool) {
    let handle = app.clone();
    let res = app.notification().on_action(move |performed| {
        if performed.action_id() != "tap" {
            return;
        }
        crate::show_main(&handle);
        match performed.notification().and_then(|n| target_from_extra(n.extra())) {
            Some(t) => {
                tracing::info!("系统通知被点击：已显示主窗口，请前端打开账号 {} 的邮件 {}", t.account_id, t.message_id);
                let payload = OpenMessagePayload { account_id: t.account_id, message_id: t.message_id };
                if let Err(e) = handle.emit(OPEN_MESSAGE_EVENT, payload) {
                    tracing::warn!("打开邮件事件发送失败：{e}");
                }
            }
            None => tracing::info!("系统通知被点击（合并通知，没有单封邮件），已显示主窗口"),
        }
    });
    if let Err(e) = res {
        tracing::warn!("注册通知点击回调失败：{e}");
    }
}

/// 从通知的 extra 里取回要打开的邮件。
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn target_from_extra(extra: &std::collections::HashMap<String, serde_json::Value>) -> Option<OpenTarget> {
    let get = |k: &str| extra.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
    Some(OpenTarget { account_id: get(EXTRA_ACCOUNT)?, message_id: get(EXTRA_MESSAGE)? })
}

/// 设置里打开「新邮件通知」时调用：返回是否可以发送通知。
/// macOS 打包后向系统请求授权；其它情况桌面端不需要授权，直接返回 true。
#[cfg(target_os = "macos")]
pub async fn request_permission() -> bool {
    if mac::is_bundled() {
        let rx = mac::start_authorization();
        let granted = rx.await.unwrap_or(false);
        UN_AUTHORIZED.store(granted, std::sync::atomic::Ordering::Relaxed);
        // 未授权时仍可走插件通知，所以总是返回 true，不让设置开关被打回去
        true
    } else {
        true
    }
}

#[cfg(not(target_os = "macos"))]
pub async fn request_permission() -> bool {
    true
}

/// 通知请求的 identifier 里带着点击要打开的邮件：`<uuid>|<账号 id>|<邮件 id>`；合并通知只有 uuid。
/// 解析失败（或没有邮件部分）返回 None。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn parse_request_id(id: &str) -> Option<OpenTarget> {
    let mut parts = id.splitn(3, '|');
    let _uuid = parts.next()?;
    let account_id = parts.next().filter(|s| !s.is_empty())?;
    let message_id = parts.next().filter(|s| !s.is_empty())?;
    Some(OpenTarget { account_id: account_id.to_string(), message_id: message_id.to_string() })
}

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::{Mutex, OnceLock};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, ProtocolObject};
    use objc2::{define_class, msg_send, AllocAnyThread};
    use objc2_foundation::{NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
        UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
        UNNotificationRequest, UNNotificationResponse, UNNotificationSound,
        UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };
    use tauri::{AppHandle, Emitter};

    use super::{parse_request_id, Banner, OpenMessagePayload, OPEN_MESSAGE_EVENT};

    /// 代理回调里需要的应用句柄（点击通知时显示主窗口、发事件给前端）。启动时由 install_delegate 设置一次。
    static APP: OnceLock<AppHandle> = OnceLock::new();

    /// 只有以 .app 形式运行（打包后）才能用 UNUserNotificationCenter；
    /// 裸可执行文件（pnpm tauri dev）调用它会抛异常，所以先判断。
    pub fn is_bundled() -> bool {
        let bundle = NSBundle::mainBundle();
        bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "Mail100NotificationDelegate"]
        struct NotificationDelegate;

        unsafe impl NSObjectProtocol for NotificationDelegate {}

        unsafe impl UNUserNotificationCenterDelegate for NotificationDelegate {
            // 应用在前台时也展示横幅、播放声音；不实现则 macOS 只在应用不在前台时展示。
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            #[allow(non_snake_case)] // 与 ObjC 选择子同名，必须保留
            fn userNotificationCenter_willPresentNotification_withCompletionHandler(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                completion_handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                completion_handler.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List
                    | UNNotificationPresentationOptions::Sound,));
            }

            // 用户点了通知：显示主窗口并让前端打开那封邮件。必须实现，否则系统收到点击后什么也不做。
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            #[allow(non_snake_case)] // 与 ObjC 选择子同名，必须保留
            fn userNotificationCenter_didReceiveNotificationResponse_withCompletionHandler(
                &self,
                _center: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                completion_handler: &block2::DynBlock<dyn Fn()>,
            ) {
                handle_click(response);
                completion_handler.call(());
            }
        }
    );

    /// 处理一次点击：只响应默认动作（点正文），「清除」等其它动作不动窗口。
    fn handle_click(response: &UNNotificationResponse) {
        let action = response.actionIdentifier().to_string();
        let default_action = unsafe { UNNotificationDefaultActionIdentifier }.to_string();
        if action != default_action {
            tracing::info!("系统通知动作「{action}」不是点击正文，忽略");
            return;
        }
        let Some(app) = APP.get() else {
            tracing::warn!("系统通知被点击，但应用句柄还没就绪，无法打开邮件");
            return;
        };
        let request_id = response.notification().request().identifier().to_string();
        crate::show_main(app);
        match parse_request_id(&request_id) {
            Some(t) => {
                tracing::info!("系统通知被点击：已显示主窗口，请前端打开账号 {} 的邮件 {}", t.account_id, t.message_id);
                let payload = OpenMessagePayload { account_id: t.account_id, message_id: t.message_id };
                if let Err(e) = app.emit(OPEN_MESSAGE_EVENT, payload) {
                    tracing::warn!("打开邮件事件发送失败：{e}");
                }
            }
            None => tracing::info!("系统通知被点击（合并通知，没有单封邮件），已显示主窗口"),
        }
    }

    /// 注册代理。UNUserNotificationCenter 只弱引用代理，这里故意泄漏一份，让它活到进程结束。
    pub fn install_delegate(app: AppHandle) {
        let _ = APP.set(app);
        let delegate: Retained<NotificationDelegate> = unsafe { msg_send![NotificationDelegate::alloc(), init] };
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        std::mem::forget(delegate);
        tracing::info!("通知中心代理已安装（前台也展示横幅，点击通知可打开邮件）");
    }

    /// 通知请求的 identifier：uuid（保证每条唯一），单封邮件的通知后面再带上账号 id 和邮件 id。
    fn request_identifier(b: &Banner) -> String {
        let uuid = uuid::Uuid::new_v4().to_string();
        match &b.target {
            Some(t) => format!("{uuid}|{}|{}", t.account_id, t.message_id),
            None => uuid,
        }
    }

    /// 发起授权请求，立即返回接收结果的 channel（不在 await 期间持有 ObjC block，保证 future 是 Send 的）。
    /// 系统弹窗只在第一次出现，之后直接返回当前结果。
    pub fn start_authorization() -> tokio::sync::oneshot::Receiver<bool> {
        let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
        let tx = Mutex::new(Some(tx));
        let block = RcBlock::new(move |granted: Bool, err: *mut NSError| {
            if !err.is_null() {
                let desc = unsafe { &*err }.localizedDescription().to_string();
                tracing::warn!("通知授权回调带错误：{desc}");
            }
            if let Some(tx) = tx.lock().ok().and_then(|mut g| g.take()) {
                let _ = tx.send(granted.as_bool());
            }
        });
        let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge;
        UNUserNotificationCenter::currentNotificationCenter()
            .requestAuthorizationWithOptions_completionHandler(options, &block);
        rx
    }

    /// 投递一条横幅：标题=发件人，副标题=主题，正文=摘要。结果（含未授权错误）在回调里写日志。
    pub fn deliver(b: &Banner) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&b.title));
        if !b.subtitle.is_empty() {
            content.setSubtitle(&NSString::from_str(&b.subtitle));
        }
        content.setBody(&NSString::from_str(&b.body));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let id = NSString::from_str(&request_identifier(b));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
        let block = RcBlock::new(|err: *mut NSError| {
            if err.is_null() {
                tracing::info!("系统通知已交给通知中心");
            } else {
                let desc = unsafe { &*err }.localizedDescription().to_string();
                tracing::warn!("系统通知投递失败（若是未授权，请到 系统设置 > 通知 打开 100mail）：{desc}");
            }
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, Some(&block));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_core::model::{Address, MessageSummary, NewMailEvent};

    fn addr(name: Option<&str>, email: &str) -> Address {
        Address { name: name.map(str::to_string), email: email.to_string() }
    }

    fn msg(name: Option<&str>, email: &str, subject: &str, snippet: &str, date: i64) -> MessageSummary {
        MessageSummary {
            id: format!("id-{date}"),
            account_id: "acc".into(),
            folder_id: "f".into(),
            thread_id: "t".into(),
            subject: subject.into(),
            from: addr(name, email),
            to: vec![],
            cc: vec![],
            date,
            snippet: snippet.into(),
            seen: false,
            flagged: false,
            pinned: false,
            answered: false,
            has_attachments: false,
            snooze_until: None,
            thread_count: 1,
        }
    }

    fn event(count: i64, items: Vec<MessageSummary>) -> NewMailEvent {
        let latest = items.first().cloned().unwrap_or_else(|| msg(None, "a@b.c", "s", "", 0));
        NewMailEvent { account_id: "acc".into(), count, latest, items }
    }

    #[test]
    fn sender_prefers_name_then_email() {
        assert_eq!(sender_label(&addr(Some("张三"), "z@x.com"), "zh"), "张三");
        assert_eq!(sender_label(&addr(Some("  "), "z@x.com"), "zh"), "z@x.com");
        assert_eq!(sender_label(&addr(None, "z@x.com"), "zh"), "z@x.com");
        assert_eq!(sender_label(&addr(None, ""), "zh"), "未知发件人");
    }

    #[test]
    fn empty_subject_gets_placeholder() {
        assert_eq!(subject_label("  周报 ", "zh"), "周报");
        assert_eq!(subject_label("   ", "zh"), "（无主题）");
    }

    #[test]
    fn preview_is_at_most_two_lines_and_marks_truncation() {
        assert_eq!(preview_lines(""), "");
        assert_eq!(preview_lines("你好   世界\n\n  再见"), "你好 世界 再见");
        let long: String = "字".repeat(200);
        let p = preview_lines(&long);
        let lines: Vec<&str> = p.split('\n').collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].chars().count(), SNIPPET_LINE_CHARS);
        assert!(lines[1].ends_with('…'));
        assert_eq!(lines[1].chars().count(), SNIPPET_LINE_CHARS + 1);
    }

    #[test]
    fn preview_without_overflow_has_no_ellipsis() {
        let p = preview_lines(&"a".repeat(SNIPPET_LINE_CHARS + 5));
        assert_eq!(p.split('\n').count(), 2);
        assert!(!p.ends_with('…'));
    }

    #[test]
    fn banner_uses_sender_subject_and_preview() {
        let b = banner_of(&msg(Some("李四"), "l@x.com", "合同已签", "请查收附件", 1), "zh");
        assert_eq!(b.title, "李四");
        assert_eq!(b.subtitle, "合同已签");
        assert_eq!(b.body, "请查收附件");
    }

    #[test]
    fn plain_body_puts_subject_first() {
        let b = banner_of(&msg(None, "l@x.com", "主题A", "摘要B", 1), "zh");
        assert_eq!(b.plain_body(), "主题A\n摘要B");
        let merged = Banner {
            title: crate::menu::text("zh", "notify.title").into(),
            subtitle: String::new(),
            body: "另外 2 封新邮件".into(),
            target: None,
        };
        assert_eq!(merged.plain_body(), "另外 2 封新邮件");
    }

    #[test]
    fn click_target_round_trips_through_extra() {
        let mut extra = std::collections::HashMap::new();
        extra.insert(EXTRA_ACCOUNT.to_string(), serde_json::json!("acc-1"));
        extra.insert(EXTRA_MESSAGE.to_string(), serde_json::json!("msg-9"));
        assert_eq!(
            target_from_extra(&extra),
            Some(OpenTarget { account_id: "acc-1".into(), message_id: "msg-9".into() })
        );
        extra.remove(EXTRA_MESSAGE);
        assert_eq!(target_from_extra(&extra), None, "合并通知没有单封邮件");
    }

    #[test]
    fn single_mail_banner_targets_its_account_and_message() {
        let b = banner_of(&msg(None, "l@x.com", "主题", "摘要", 1), "zh");
        assert_eq!(b.target, Some(OpenTarget { account_id: "acc".into(), message_id: "id-1".into() }));
    }

    #[test]
    fn request_id_round_trips_the_target() {
        let id = "0f8e-uuid|acc-1|id|with|bars";
        assert_eq!(
            parse_request_id(id),
            Some(OpenTarget { account_id: "acc-1".into(), message_id: "id|with|bars".into() })
        );
        // 合并通知只有 uuid，没有可打开的邮件
        assert_eq!(parse_request_id("0f8e-uuid"), None);
        assert_eq!(parse_request_id("0f8e-uuid|acc-1|"), None);
        assert_eq!(parse_request_id("0f8e-uuid||id-1"), None);
    }

    #[test]
    fn up_to_three_mails_each_get_their_own_banner() {
        let items = vec![msg(None, "a@x", "一", "", 3), msg(None, "b@x", "二", "", 2), msg(None, "c@x", "三", "", 1)];
        let plan = plan_banners(&event(3, items), "zh");
        assert_eq!(plan.len(), 3);
        assert_eq!(plan.iter().map(|b| b.subtitle.as_str()).collect::<Vec<_>>(), vec!["一", "二", "三"]);
    }

    #[test]
    fn more_than_three_mails_merge_the_rest_into_one_banner() {
        let items = vec![msg(None, "a@x", "一", "", 4), msg(None, "b@x", "二", "", 3), msg(None, "c@x", "三", "", 2)];
        let plan = plan_banners(&event(7, items), "zh");
        assert_eq!(plan.len(), 4);
        assert_eq!(plan[3].title, crate::menu::text("zh", "notify.title"));
        assert_eq!(plan[3].subtitle, "");
        assert_eq!(plan[3].body, "另外 4 封新邮件");
    }

    #[test]
    fn legacy_event_without_items_falls_back_to_latest() {
        let latest = msg(Some("王五"), "w@x", "旧事件", "摘要", 1);
        let ev = NewMailEvent { account_id: "acc".into(), count: 1, latest, items: vec![] };
        let plan = plan_banners(&ev, "zh");
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].title, "王五");
        assert_eq!(plan[0].subtitle, "旧事件");
    }

    #[test]
    fn legacy_event_with_many_mails_still_reports_the_rest() {
        let latest = msg(None, "w@x", "最新", "", 1);
        let ev = NewMailEvent { account_id: "acc".into(), count: 5, latest, items: vec![] };
        let plan = plan_banners(&ev, "zh");
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[1].body, "另外 4 封新邮件");
    }
}
