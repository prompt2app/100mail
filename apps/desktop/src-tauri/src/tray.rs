//! Windows 托盘图标。Windows 上没有 macOS 那样的全局菜单栏，也没有「点程序坞图标叫回窗口」，
//! 关掉主窗口后要靠托盘图标找回来：单击打开主窗口，右键菜单有写邮件、立即收取、退出。
//! 快捷键（Ctrl+N 等）由前端处理（见 src/menu.ts 的 installWindowsShortcuts）。
//!
//! macOS：设置里打开「隐藏程序坞图标」后，程序坞里没有百邮，改在菜单栏放同一个图标（单色模板图，跟随深浅色），
//! 未读数显示在图标旁边。关掉开关就恢复程序坞图标、移除菜单栏图标。

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Wry};

use mail_core::model::Settings;

const TRAY_ID: &str = "main";

fn label(lang: &str, key: &str) -> String {
    crate::menu::text(lang, &format!("tray.{key}"))
}

fn build_menu(app: &AppHandle<Wry>, lang: &str) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str| MenuItem::with_id(app, format!("tray-{id}"), label(lang, id), true, None::<&str>);
    Menu::with_items(
        app,
        &[
            &item("open")?,
            &PredefinedMenuItem::separator(app)?,
            &item("compose")?,
            &item("sync")?,
            &item("settings")?,
            &PredefinedMenuItem::separator(app)?,
            &item("quit")?,
        ],
    )
}

fn on_menu(app: &AppHandle<Wry>, id: &str) {
    match id {
        "tray-open" => crate::show_main(app),
        "tray-compose" | "tray-settings" | "tray-sync" => {
            let action = id.trim_start_matches("tray-");
            if action != "sync" {
                crate::show_main(app);
            }
            let _ = app.emit(&format!("menu://{action}"), ());
        }
        "tray-quit" => app.exit(0),
        _ => {}
    }
}

/// 创建托盘图标，或在语言变化后只换菜单。
pub fn install(app: &AppHandle<Wry>, s: &Settings) {
    let lang = s.language.as_str();
    let menu = match build_menu(app, lang) {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!("托盘菜单构建失败：{e}");
            return;
        }
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_menu(Some(menu));
        return;
    }
    let mut b = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("百邮 100mail")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| on_menu(app, e.id().as_ref()))
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                crate::show_main(tray.app_handle());
            }
        });
    #[cfg(target_os = "macos")]
    {
        match tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png")) {
            Ok(icon) => b = b.icon_templated(icon),
            Err(e) => tracing::warn!("菜单栏图标读取失败：{e}"),
        }
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    if let Err(e) = b.build(app) {
        tracing::warn!("托盘图标创建失败：{e}");
    }
}

/// 「隐藏程序坞图标」当前状态：0 = 还没设置过，1 = 显示程序坞图标，2 = 隐藏。
#[cfg(target_os = "macos")]
static LAST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// 照 100Pass 的做法：开着「隐藏程序坞图标」时，窗口开着（包括最小化）就是普通应用、程序坞有图标；
/// 点叉号关掉窗口才隐藏程序坞图标，只留菜单栏图标。窗口开着时切成无图标应用会把窗口挤到别的应用后面，
/// 而且最小化的窗口要放在程序坞里，所以只在关窗口时切。
#[cfg(target_os = "macos")]
fn dock_hidden_mode() -> bool {
    LAST.load(std::sync::atomic::Ordering::SeqCst) == 2
}

/// 主窗口被关掉（隐藏）后调用：隐藏程序坞图标。
#[cfg(target_os = "macos")]
pub fn on_main_hidden(app: &AppHandle<Wry>) {
    if dock_hidden_mode() {
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        tracing::info!("窗口已关，隐藏程序坞图标");
    }
}

/// 主窗口被叫出来时调用：恢复成普通应用（程序坞有图标）并激活，窗口才会到最前面。
#[cfg(target_os = "macos")]
pub fn on_main_shown(app: &AppHandle<Wry>) {
    if !dock_hidden_mode() {
        return;
    }
    let _ = app.run_on_main_thread(|| {
        let Some(mtm) = objc2::MainThreadMarker::new() else { return };
        let ns_app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        ns_app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Regular);
        #[allow(deprecated)]
        ns_app.activateIgnoringOtherApps(true);
    });
}

/// macOS：按设置显示或隐藏程序坞图标（改用菜单栏图标）。每次保存设置都会调用。
/// 打开开关时窗口正开着，程序坞图标先留着，关窗口时才隐藏；关掉开关时恢复成普通应用。
#[cfg(target_os = "macos")]
pub fn apply_dock(app: &AppHandle<Wry>, s: &Settings) {
    use std::sync::atomic::Ordering;
    let want = if s.hide_dock_icon { 2 } else { 1 };
    let prev = LAST.swap(want, Ordering::SeqCst);
    if s.hide_dock_icon {
        install(app, s); // 已有则只按语言换菜单
        set_unread(app, None);
        if prev != want {
            tracing::info!("已开启隐藏程序坞图标：关掉窗口后只留菜单栏图标");
        }
    } else if prev == 2 {
        let _ = app.remove_tray_by_id(TRAY_ID);
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
        tracing::info!("已恢复程序坞图标");
    }
}

/// macOS 隐藏程序坞图标时，未读数显示在菜单栏图标旁边（程序坞角标看不到了）。
#[cfg(target_os = "macos")]
/// count 为 None 时沿用上次的未读数（菜单栏图标刚建好时补上）。
pub fn set_unread(app: &AppHandle<Wry>, count: Option<i64>) {
    use std::sync::atomic::{AtomicI64, Ordering};
    static UNREAD: AtomicI64 = AtomicI64::new(0);
    let n = match count {
        Some(n) => {
            UNREAD.store(n, Ordering::SeqCst);
            n
        }
        None => UNREAD.load(Ordering::SeqCst),
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let title = Some(n).filter(|n| *n > 0).map(|n| if n > 999 { "999+".to_string() } else { n.to_string() });
        let _ = tray.set_title(title.as_deref());
    }
}
