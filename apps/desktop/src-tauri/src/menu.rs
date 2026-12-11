//! macOS 菜单栏（Tauri Menu API）。第二轮第 14、16 节。
//!
//! - 文案全部在 `locales/menu.zh.json` / `menu.en.json`（编进二进制，`include_str!`）。缺 key 回退英文。
//! - 语言：设置里保存过 `language` 就用它；没保存过（首次启动）按系统语言（zh* → zh，其他 → en）。
//!   设置保存后由 `commands::set_settings` 调 `refresh` 立即重建菜单。
//! - 菜单结构：百邮 / 文件 / 编辑 / 查看 / 邮箱 / 信息 / 窗口 / 帮助。
//! - 「信息」菜单里的项依赖「当前是否选中邮件」，前端用 `set_menu_state { hasMessage }` 同步，后端只改 enabled。
//! - 自定义项点击：`ACTION_IDS` 的发 `menu://<id>` 事件给前端；`NATIVE_IDS`（检查更新、诊断信息、
//!   百邮帮助、反馈问题）由后端直接处理（开外链 / 复制到剪贴板）。
//! - 回复 R / 全部回复 A / 转发 F / 归档 E / 删除 ⌫ 只在菜单文字里做提示，不注册系统加速键，
//!   避免在输入框里误触；同步用 ⌘R，回复不占用 ⌘R。

use std::collections::HashMap;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use chrono::TimeZone;
use mail_core::engine::Engine;
use mail_core::model::{AccountStatus, Settings};
use serde_json::Value;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;

use crate::commands::AppState;

const LOCALE_ZH: &str = include_str!("../locales/menu.zh.json");
const LOCALE_EN: &str = include_str!("../locales/menu.en.json");
const LOCALE_JA: &str = include_str!("../locales/menu.ja.json");
const LOCALE_KO: &str = include_str!("../locales/menu.ko.json");

/// 支持的界面语言（与前端 src/i18n.ts 的 Lang 一致）。
pub const LANGS: &[&str] = &["zh", "en", "ja", "ko"];

// 仓库外链：检查更新 / 百邮帮助 / 反馈问题都从 REPO_URL 派生。改仓库地址只改这一处。
// 【待确认】当前仍是占位地址 prompt2app/100mail，正式仓库地址确定后替换 REPO_URL。
pub const REPO_URL: &str = "https://github.com/prompt2app/100mail";
pub fn readme_url() -> String {
    format!("{REPO_URL}#readme")
}
pub fn issues_url() -> String {
    format!("{REPO_URL}/issues")
}

/// 点击后发 `menu://<id>` 事件给前端的自定义菜单项 id（与 src/menu.ts 的 MENU_IDS 一致，测试里断言）。
pub const ACTION_IDS: &[&str] = &[
    "settings",
    "accounts",
    "add-account",
    "command-palette",
    "compose",
    "sync",
    "print",
    "export-eml",
    "export-pdf",
    "export-html",
    "find",
    "view-unread",
    "view-threaded",
    "toggle-theme",
    "zoom-in",
    "zoom-out",
    "zoom-reset",
    "toggle-sidebar",
    "go-inbox",
    "go-pinned",
    "go-drafts",
    "go-sent",
    "go-archive",
    "go-snoozed",
    "go-spam",
    "go-trash",
    "archive-by-date",
    "reply",
    "reply-all",
    "forward",
    "archive",
    "delete",
    "mark-unread",
    "pin",
    "star",
    "snooze",
    "block-sender",
    "block-domain",
    "mark-spam",
    "move-to",
    "shortcuts",
    "feedback-sdk",
];

// ---------- 文案 ----------

type Table = HashMap<String, String>;

fn parse_locale(src: &str) -> Table {
    let v: Value = serde_json::from_str(src).expect("菜单语言文件 JSON 格式错误");
    v.as_object()
        .expect("菜单语言文件应为 JSON 对象")
        .iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
        .collect()
}

fn tables() -> &'static HashMap<&'static str, Table> {
    static TABLES: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        HashMap::from([
            ("zh", parse_locale(LOCALE_ZH)),
            ("en", parse_locale(LOCALE_EN)),
            ("ja", parse_locale(LOCALE_JA)),
            ("ko", parse_locale(LOCALE_KO)),
        ])
    })
}

/// 取文案：按语言查（未知语言按中文）；缺 key 回退英文；英文也没有则原样返回 key。
pub fn text(lang: &str, key: &str) -> String {
    let t = tables();
    let en = &t["en"];
    let primary = t.get(lang).unwrap_or(&t["zh"]);
    primary.get(key).or_else(|| en.get(key)).cloned().unwrap_or_else(|| key.to_string())
}

/// 取文案并替换 `{name}` 这类占位符。
pub fn text_with(lang: &str, key: &str, vars: &[(&str, &str)]) -> String {
    let mut s = text(lang, key);
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// 语言标签归一为 `zh` / `ja` / `ko` / `en`：zh* → zh，ja* → ja，ko* → ko，其他 → en（第 14 节）。
pub fn lang_of_tag(tag: &str) -> &'static str {
    let t = tag.trim().to_ascii_lowercase();
    if t.starts_with("zh") {
        "zh"
    } else if t.starts_with("ja") {
        "ja"
    } else if t.starts_with("ko") {
        "ko"
    } else {
        "en"
    }
}

/// 当前界面语言（菜单状态里记的，跟设置走）。还没初始化时按系统语言。
pub fn current_lang(app: &AppHandle<Wry>) -> String {
    let l = app.state::<MenuState>().lang.lock().map(|g| g.clone()).unwrap_or_default();
    if l.is_empty() {
        system_language()
    } else {
        l
    }
}

/// `defaults read -g AppleLanguages` 输出一个 plist 数组，取第一项（用户首选语言）。
#[cfg_attr(windows, allow(dead_code))]
pub fn first_apple_language(plist_text: &str) -> Option<String> {
    plist_text
        .lines()
        .map(|l| l.trim().trim_end_matches(',').trim().trim_matches('"').to_string())
        .find(|l| !l.is_empty() && l.as_str() != "(" && l.as_str() != ")")
}

/// Windows 没有 defaults / LANG，用系统区域设置（例如 zh-CN）。
#[cfg(windows)]
fn detect_system_language() -> String {
    lang_of_tag(&sys_locale::get_locale().unwrap_or_default()).to_string()
}

#[cfg(not(windows))]
fn detect_system_language() -> String {
    let apple = Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let tag = first_apple_language(&apple)
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_default();
    lang_of_tag(&tag).to_string()
}

/// 系统语言（进程内缓存）。返回 `zh` 或 `en`。
pub fn system_language() -> String {
    static SYSTEM: OnceLock<String> = OnceLock::new();
    SYSTEM.get_or_init(detect_system_language).clone()
}

/// 当前生效的设置：没保存过设置（首次启动）时语言取系统语言，其余照旧。
/// 启动建菜单和 get_settings 都用它，保证界面与菜单语言一致。
pub fn effective_settings(engine: &Engine) -> Result<Settings, String> {
    let mut s = engine.get_settings().map_err(|e| e.to_string())?;
    if !engine.settings_saved().map_err(|e| e.to_string())? {
        s.language = system_language();
    }
    Ok(s)
}

// ---------- 菜单状态 ----------

/// 菜单运行时状态（`app.manage` 后使用）：当前语言、「信息」菜单是否可用、需要切换 enabled 的项。
#[derive(Default)]
pub struct MenuState {
    has_message: AtomicBool,
    lang: Mutex<String>,
    message_items: Mutex<Vec<MenuItemKind<Wry>>>,
}

/// 构造整个菜单栏。调用方需保证在主线程（见 `refresh`）。
/// 返回菜单，以及「信息」菜单里需要随选中状态切换 enabled 的项。
#[cfg_attr(windows, allow(dead_code))]
pub fn build(app: &AppHandle<Wry>, s: &Settings, has_message: bool) -> tauri::Result<(Menu<Wry>, Vec<MenuItemKind<Wry>>)> {
    let lang = s.language.as_str();
    let tx = |key: &str| text(lang, key);
    let item = |id: &str, key: &str, enabled: bool, accel: Option<&str>| {
        MenuItem::with_id(app, id, tx(key), enabled, accel)
    };
    let sep = PredefinedMenuItem::separator(app)?;

    // 百邮
    // 「关于」自己画：系统默认面板只有名字和版本，太小（见 about.rs）
    let about = item("about", "app.about", true, None)?;
    let check_update = item("check-update", "app.check-update", true, None)?;
    let diagnostics = item("diagnostics", "app.diagnostics", true, None)?;
    let settings = item("settings", "app.settings", true, Some("CmdOrCtrl+,"))?;
    let accounts = item("accounts", "app.accounts", true, None)?;
    let add_account = item("add-account", "app.add-account", true, None)?;
    let services = PredefinedMenuItem::services(app, Some(tx("app.services").as_str()))?;
    let hide = PredefinedMenuItem::hide(app, Some(tx("app.hide").as_str()))?;
    let hide_others = PredefinedMenuItem::hide_others(app, Some(tx("app.hide-others").as_str()))?;
    let show_all = PredefinedMenuItem::show_all(app, Some(tx("app.show-all").as_str()))?;
    let command_center = item("command-palette", "app.command-center", true, Some("CmdOrCtrl+K"))?;
    let quit = PredefinedMenuItem::quit(app, Some(tx("app.quit").as_str()))?;
    let app_menu = Submenu::with_items(
        app,
        tx("app.name"),
        true,
        &[
            &about,
            &sep,
            &check_update,
            &diagnostics,
            &sep,
            &settings,
            &accounts,
            &add_account,
            &sep,
            &services,
            &sep,
            &hide,
            &hide_others,
            &show_all,
            &sep,
            &command_center,
            &sep,
            &quit,
        ],
    )?;

    // 文件
    let compose = item("compose", "file.compose", true, Some("CmdOrCtrl+N"))?;
    let sync = item("sync", "file.sync", true, Some("CmdOrCtrl+R"))?;
    let close = PredefinedMenuItem::close_window(app, Some(tx("file.close").as_str()))?;
    // 打印 / 导出作用于「当前选中的邮件」，没有选中时置灰（与「信息」菜单同一套 has_message 状态）
    let print = item("print", "file.print", has_message, Some("CmdOrCtrl+P"))?;
    let export_eml = item("export-eml", "file.export-eml", has_message, None)?;
    let export_pdf = item("export-pdf", "file.export-pdf", has_message, None)?;
    let export_html = item("export-html", "file.export-html", has_message, None)?;
    let export = Submenu::with_items(app, tx("file.export"), has_message, &[&export_eml, &export_pdf, &export_html])?;
    let file_menu = Submenu::with_items(
        app,
        tx("file.name"),
        true,
        &[&compose, &sync, &close, &sep, &print, &export],
    )?;

    // 编辑
    let undo = PredefinedMenuItem::undo(app, Some(tx("edit.undo").as_str()))?;
    let redo = PredefinedMenuItem::redo(app, Some(tx("edit.redo").as_str()))?;
    let cut = PredefinedMenuItem::cut(app, Some(tx("edit.cut").as_str()))?;
    let copy = PredefinedMenuItem::copy(app, Some(tx("edit.copy").as_str()))?;
    let paste = PredefinedMenuItem::paste(app, Some(tx("edit.paste").as_str()))?;
    let select_all = PredefinedMenuItem::select_all(app, Some(tx("edit.select-all").as_str()))?;
    let find = item("find", "edit.find", true, Some("CmdOrCtrl+F"))?;
    let edit_menu = Submenu::with_items(
        app,
        tx("edit.name"),
        true,
        &[&undo, &redo, &sep, &cut, &copy, &paste, &select_all, &sep, &find],
    )?;

    // 查看
    let toggle_theme = item("toggle-theme", "view.toggle-theme", true, Some("Shift+CmdOrCtrl+L"))?;
    let view_unread = item("view-unread", "view.unread-only", true, None)?;
    let view_threaded = CheckMenuItem::with_id(
        app,
        "view-threaded",
        tx("view.threaded"),
        true,
        s.threaded,
        None::<&str>,
    )?;
    let zoom_in = item("zoom-in", "view.zoom-in", true, Some("CmdOrCtrl++"))?;
    let zoom_out = item("zoom-out", "view.zoom-out", true, Some("CmdOrCtrl+-"))?;
    let zoom_reset = item("zoom-reset", "view.zoom-reset", true, Some("CmdOrCtrl+0"))?;
    let toggle_sidebar = item("toggle-sidebar", "view.toggle-sidebar", true, Some("Alt+CmdOrCtrl+S"))?;
    let view_menu = Submenu::with_items(
        app,
        tx("view.name"),
        true,
        &[
            &toggle_theme,
            &view_unread,
            &view_threaded,
            &sep,
            &zoom_in,
            &zoom_out,
            &zoom_reset,
            &sep,
            &toggle_sidebar,
        ],
    )?;

    // 邮箱（文件夹跳转；⌘1-⌘5 为真正的加速键）
    let go_inbox = item("go-inbox", "mailbox.inbox", true, Some("CmdOrCtrl+1"))?;
    let go_pinned = item("go-pinned", "mailbox.pinned", true, Some("CmdOrCtrl+2"))?;
    let go_drafts = item("go-drafts", "mailbox.drafts", true, Some("CmdOrCtrl+3"))?;
    let go_sent = item("go-sent", "mailbox.sent", true, Some("CmdOrCtrl+4"))?;
    let go_archive = item("go-archive", "mailbox.archive", true, Some("CmdOrCtrl+5"))?;
    let go_snoozed = item("go-snoozed", "mailbox.snoozed", true, None)?;
    let go_spam = item("go-spam", "mailbox.spam", true, None)?;
    let go_trash = item("go-trash", "mailbox.trash", true, None)?;
    let archive_by_date = item("archive-by-date", "mailbox.archive-by-date", true, None)?;
    let mailbox_menu = Submenu::with_items(
        app,
        tx("mailbox.name"),
        true,
        &[
            &go_inbox,
            &go_pinned,
            &go_drafts,
            &go_sent,
            &go_archive,
            &go_snoozed,
            &go_spam,
            &go_trash,
            &sep,
            &archive_by_date,
        ],
    )?;

    // 信息（对当前邮件；没有选中邮件时整组置灰）。单键只作提示文字，不注册加速键。
    let reply = item("reply", "message.reply", has_message, None)?;
    let reply_all = item("reply-all", "message.reply-all", has_message, None)?;
    let forward = item("forward", "message.forward", has_message, None)?;
    let archive = item("archive", "message.archive", has_message, None)?;
    let delete = item("delete", "message.delete", has_message, None)?;
    let mark_unread = item("mark-unread", "message.mark-unread", has_message, Some("Shift+CmdOrCtrl+U"))?;
    let pin = item("pin", "message.pin", has_message, None)?;
    let star = item("star", "message.star", has_message, None)?;
    let snooze = item("snooze", "message.snooze", has_message, None)?;
    let block_sender = item("block-sender", "message.block-sender", has_message, None)?;
    let block_domain = item("block-domain", "message.block-domain", has_message, None)?;
    let block_menu = Submenu::with_items(app, tx("message.block"), has_message, &[&block_sender, &block_domain])?;
    let mark_spam = item("mark-spam", "message.mark-spam", has_message, None)?;
    let move_to = item("move-to", "message.move-to", has_message, None)?;
    let message_menu = Submenu::with_items(
        app,
        tx("message.name"),
        has_message,
        &[
            &reply,
            &reply_all,
            &forward,
            &sep,
            &archive,
            &delete,
            &mark_unread,
            &pin,
            &star,
            &snooze,
            &sep,
            &block_menu,
            &mark_spam,
            &move_to,
        ],
    )?;
    let message_items = vec![
        MenuItemKind::MenuItem(reply),
        MenuItemKind::MenuItem(reply_all),
        MenuItemKind::MenuItem(forward),
        MenuItemKind::MenuItem(archive),
        MenuItemKind::MenuItem(delete),
        MenuItemKind::MenuItem(mark_unread),
        MenuItemKind::MenuItem(pin),
        MenuItemKind::MenuItem(star),
        MenuItemKind::MenuItem(snooze),
        MenuItemKind::MenuItem(block_sender),
        MenuItemKind::MenuItem(block_domain),
        MenuItemKind::Submenu(block_menu),
        MenuItemKind::MenuItem(mark_spam),
        MenuItemKind::MenuItem(move_to),
        MenuItemKind::Submenu(message_menu.clone()),
        MenuItemKind::MenuItem(print.clone()),
        MenuItemKind::Submenu(export.clone()),
    ];

    // 窗口
    let minimize = PredefinedMenuItem::minimize(app, Some(tx("window.minimize").as_str()))?;
    let zoom = PredefinedMenuItem::zoom(app, Some(tx("window.zoom").as_str()))?;
    let bring_all = PredefinedMenuItem::bring_all_to_front(app, Some(tx("window.bring-all").as_str()))?;
    let window_menu = Submenu::with_items(app, tx("window.name"), true, &[&minimize, &zoom, &sep, &bring_all])?;
    #[cfg(target_os = "macos")]
    window_menu.set_as_windows_menu_for_nsapp()?;

    // 帮助
    let shortcuts = item("shortcuts", "help.shortcuts", true, None)?;
    let help = item("help", "help.help", true, None)?;
    // 「反馈问题…」：弹出 feedback-sdk 窗口（前端处理）；下面的「反馈问题」跳转 GitHub Issues
    let feedback_sdk = item("feedback-sdk", "help.feedback-sdk", true, None)?;
    let feedback = item("feedback", "help.feedback", true, None)?;
    let help_menu = Submenu::with_items(app, tx("help.name"), true, &[&shortcuts, &help, &sep, &feedback_sdk, &feedback])?;
    #[cfg(target_os = "macos")]
    help_menu.set_as_help_menu_for_nsapp()?;

    let menu = Menu::with_items(
        app,
        &[
            &app_menu,
            &file_menu,
            &edit_menu,
            &view_menu,
            &mailbox_menu,
            &message_menu,
            &window_menu,
            &help_menu,
        ],
    )?;
    Ok((menu, message_items))
}

/// 安装菜单（启动时调用，主线程）。要求 `MenuState` 已 `app.manage`。
pub fn install(app: &AppHandle<Wry>, s: &Settings) {
    // Windows 上不放窗口菜单栏（会挤在标题栏下面），改用托盘图标；快捷键由前端处理
    #[cfg(windows)]
    {
        *app.state::<MenuState>().lang.lock().unwrap() = s.language.clone();
        crate::tray::install(app, s);
        return;
    }
    #[cfg(not(windows))]
    install_menu_bar(app, s);
    // macOS：「隐藏程序坞图标」开关（改用菜单栏图标）
    #[cfg(target_os = "macos")]
    crate::tray::apply_dock(app, s);
}

#[cfg(not(windows))]
fn install_menu_bar(app: &AppHandle<Wry>, s: &Settings) {
    let state = app.state::<MenuState>();
    let has_message = state.has_message.load(Ordering::SeqCst);
    *state.lang.lock().unwrap() = s.language.clone();
    match build(app, s, has_message) {
        Ok((menu, message_items)) => {
            if let Err(e) = app.set_menu(menu) {
                eprintln!("菜单栏安装失败: {e}");
            }
            *state.message_items.lock().unwrap() = message_items;
        }
        Err(e) => eprintln!("菜单栏构建失败: {e}"),
    }
}

/// 语言或设置变化后重建菜单（切到主线程执行，菜单对象只能在主线程创建）。
pub fn refresh(app: &AppHandle<Wry>, s: &Settings) {
    let handle = app.clone();
    let s = s.clone();
    let _ = app.run_on_main_thread(move || install(&handle, &s));
}

/// 「信息」菜单是否可用（前端选中/取消选中邮件时调用）。重建菜单后也保持该状态。
pub fn set_has_message(app: &AppHandle<Wry>, has_message: bool) {
    app.state::<MenuState>().has_message.store(has_message, Ordering::SeqCst);
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let state = handle.state::<MenuState>();
        let items = state.message_items.lock().unwrap();
        for item in items.iter() {
            let _ = match item {
                MenuItemKind::MenuItem(i) => i.set_enabled(has_message),
                MenuItemKind::Submenu(s) => s.set_enabled(has_message),
                _ => Ok(()),
            };
        }
    });
}

/// 前端命令：同步「信息」菜单的可用状态（有选中邮件 = true）。
#[tauri::command]
pub fn set_menu_state(app: AppHandle, has_message: bool) {
    set_has_message(&app, has_message);
}

// ---------- 诊断信息 ----------

/// 诊断信息用到的账号字段（不含邮件内容、密码）。
pub struct DiagAccount {
    pub email: String,
    pub status: AccountStatus,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
}

/// 邮箱打码：`alice@example.com` → `a***@example.com`。
pub fn mask_email(email: &str) -> String {
    match email.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}***@{domain}")
        }
        None => "***".into(),
    }
}

/// 生成诊断文本：版本、系统、账号同步状态与最近错误。
pub fn diagnostics_text(lang: &str, version: &str, system: &str, accounts: &[DiagAccount]) -> String {
    let tx = |key: &str| text(lang, key);
    let mut out = format!(
        "{}\n{}: {}\n{}: {}\n{}: {}\n",
        tx("diag.title"),
        tx("diag.version"),
        version,
        tx("diag.system"),
        system,
        tx("diag.accounts"),
        accounts.len(),
    );
    if accounts.is_empty() {
        out.push_str(&format!("{}\n", tx("diag.none")));
    }
    for a in accounts {
        let status = match a.status {
            AccountStatus::Ok => tx("diag.status-ok"),
            AccountStatus::Syncing => tx("diag.status-syncing"),
            AccountStatus::Error => tx("diag.status-error"),
        };
        let last_sync = match a.last_sync_at {
            Some(ms) => chrono::Local
                .timestamp_millis_opt(ms)
                .single()
                .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_else(|| ms.to_string()),
            None => tx("diag.never"),
        };
        out.push_str(&format!(
            "- {} | {}: {} | {}: {}\n",
            mask_email(&a.email),
            tx("diag.status"),
            status,
            tx("diag.last-sync"),
            last_sync,
        ));
        if let Some(err) = a.last_error.as_deref().filter(|e| !e.is_empty()) {
            out.push_str(&format!("  {}: {}\n", tx("diag.last-error"), err));
        }
    }
    out.push_str(&tx("diag.note"));
    out
}

fn system_info() -> String {
    let arch = std::env::consts::ARCH;
    if cfg!(target_os = "macos") {
        let v = Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "?".into());
        format!("macOS {v} ({arch})")
    } else {
        format!("{} ({arch})", std::env::consts::OS)
    }
}

fn copy_diagnostics(app: &AppHandle<Wry>) {
    let lang = app.state::<MenuState>().lang.lock().unwrap().clone();
    let accounts: Vec<DiagAccount> = app
        .try_state::<AppState>()
        .and_then(|st| st.engine.list_accounts().ok())
        .unwrap_or_default()
        .into_iter()
        .map(|a| DiagAccount {
            email: a.email,
            status: a.status,
            last_sync_at: a.last_sync_at,
            last_error: a.last_error,
        })
        .collect();
    let body = diagnostics_text(&lang, env!("CARGO_PKG_VERSION"), &system_info(), &accounts);
    let _ = app.clipboard().write_text(body);
}

// ---------- 菜单栏 ----------

fn open_url(app: &AppHandle<Wry>, url: &str) {
    let _ = app.opener().open_url(url, None::<&str>);
}

/// 菜单点击分发：原生项直接处理，其余自定义项转发为 `menu://<id>` 事件。
pub fn on_event(app: &AppHandle<Wry>, id: &str) {
    match id {
        "about" => crate::about::show(app),
        // 在软件里检查（前端显示结果）；前端没响应也不要紧，用户可以在介绍页看
        "check-update" => {
            let _ = app.emit("update://check", ());
        }
        "help" => open_url(app, &readme_url()),
        "feedback" => open_url(app, &issues_url()),
        "diagnostics" => copy_diagnostics(app),
        _ if ACTION_IDS.contains(&id) => {
            let _ = app.emit(&format!("menu://{id}"), ());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn keys(src: &str) -> BTreeSet<String> {
        parse_locale(src).into_keys().collect()
    }

    #[test]
    fn all_locale_keys_match() {
        let zh = keys(LOCALE_ZH);
        for (name, src) in [("en", LOCALE_EN), ("ja", LOCALE_JA), ("ko", LOCALE_KO)] {
            let other = keys(src);
            let missing: Vec<_> = zh.difference(&other).collect();
            let extra: Vec<_> = other.difference(&zh).collect();
            assert!(missing.is_empty(), "{name} 缺 key: {missing:?}");
            assert!(extra.is_empty(), "{name} 多出 key: {extra:?}");
        }
    }

    #[test]
    fn placeholders_match_across_locales() {
        let re = |s: &str| -> BTreeSet<String> {
            let mut out = BTreeSet::new();
            let mut rest = s;
            while let Some(a) = rest.find('{') {
                if let Some(b) = rest[a..].find('}') {
                    out.insert(rest[a..a + b + 1].to_string());
                    rest = &rest[a + b + 1..];
                } else {
                    break;
                }
            }
            out
        };
        let zh = parse_locale(LOCALE_ZH);
        for (name, src) in [("en", LOCALE_EN), ("ja", LOCALE_JA), ("ko", LOCALE_KO)] {
            for (k, v) in parse_locale(src) {
                assert_eq!(re(&v), re(&zh[&k]), "{name} 的 {k} 占位符和中文不一致");
            }
        }
    }

    #[test]
    fn locale_values_are_non_empty() {
        for src in [LOCALE_ZH, LOCALE_EN, LOCALE_JA, LOCALE_KO] {
            for (k, v) in parse_locale(src) {
                assert!(!v.trim().is_empty(), "空文案: {k}");
            }
        }
    }

    #[test]
    fn text_falls_back_to_english_then_key() {
        assert_eq!(text("zh", "app.quit"), "退出百邮");
        assert_eq!(text("en", "app.quit"), "Quit 100mail");
        assert_eq!(text("zh", "no.such.key"), "no.such.key");
        assert_eq!(text("en", "no.such.key"), "no.such.key");
    }

    #[test]
    fn menu_action_ids_match_frontend_menu_ts() {
        let src = include_str!("../../src/menu.ts");
        let start = src.find("MENU_IDS = [").expect("menu.ts 里找不到 MENU_IDS");
        let body = &src[start..];
        let body = &body[..body.find(']').expect("MENU_IDS 未闭合")];
        let front: BTreeSet<String> = body
            .split('"')
            .enumerate()
            .filter(|(i, _)| i % 2 == 1)
            .map(|(_, s)| s.to_string())
            .collect();
        let back: BTreeSet<String> = ACTION_IDS.iter().map(|s| s.to_string()).collect();
        assert_eq!(front, back, "menu.ts 的 MENU_IDS 必须与 menu.rs 的 ACTION_IDS 一致");
        // 后端原生处理的项不发事件，也不该出现在前端 MENU_IDS 里
        for id in ["check-update", "diagnostics", "help", "feedback"] {
            assert!(!ACTION_IDS.contains(&id), "{id} 是原生项，不应进 ACTION_IDS");
        }
    }

    #[test]
    fn system_language_maps_zh_and_others() {
        assert_eq!(lang_of_tag("zh-Hans-CN"), "zh");
        assert_eq!(lang_of_tag("zh_CN.UTF-8"), "zh");
        assert_eq!(lang_of_tag("en-US"), "en");
        assert_eq!(lang_of_tag("ja-JP"), "ja");
        assert_eq!(lang_of_tag("ko-KR"), "ko");
        assert_eq!(lang_of_tag("fr-FR"), "en");
        assert_eq!(lang_of_tag(""), "en");
    }

    #[test]
    fn apple_languages_first_item() {
        let sample = "(\n    \"zh-Hans-CN\",\n    \"en-CN\"\n)\n";
        assert_eq!(first_apple_language(sample).as_deref(), Some("zh-Hans-CN"));
        assert_eq!(first_apple_language("(\n)\n"), None);
    }

    #[test]
    fn email_is_masked() {
        assert_eq!(mask_email("alice@example.com"), "a***@example.com");
        assert_eq!(mask_email("noat"), "***");
    }

    #[test]
    fn diagnostics_has_status_and_error_but_no_full_address() {
        let accounts = vec![
            DiagAccount {
                email: "alice@example.com".into(),
                status: AccountStatus::Error,
                last_sync_at: None,
                last_error: Some("登录失败".into()),
            },
            DiagAccount {
                email: "bob@163.com".into(),
                status: AccountStatus::Ok,
                last_sync_at: Some(1_700_000_000_000),
                last_error: None,
            },
        ];
        let out = diagnostics_text("zh", "0.1.0", "macOS 15 (arm64)", &accounts);
        assert!(out.contains("版本: 0.1.0"));
        assert!(out.contains("a***@example.com"));
        assert!(!out.contains("alice@example.com"));
        assert!(out.contains("出错"));
        assert!(out.contains("最近错误: 登录失败"));
        let en = diagnostics_text("en", "0.1.0", "macOS 15 (arm64)", &[]);
        assert!(en.contains("Accounts: 0"));
        assert!(en.contains("none"));
    }
}
