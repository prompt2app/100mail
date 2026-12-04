//! Windows 托盘图标。Windows 上没有 macOS 那样的全局菜单栏，也没有「点程序坞图标叫回窗口」，
//! 关掉主窗口后要靠托盘图标找回来：单击打开主窗口，右键菜单有写邮件、立即收取、退出。
//! 快捷键（Ctrl+N 等）由前端处理（见 src/menu.ts 的 installWindowsShortcuts）。

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Wry};

use mail_core::model::Settings;

const TRAY_ID: &str = "main";

fn label(lang: &str, key: &str) -> &'static str {
    let en = lang == "en";
    match key {
        "open" => if en { "Open 100mail" } else { "打开百邮" },
        "compose" => if en { "New Message" } else { "写邮件" },
        "sync" => if en { "Fetch Now" } else { "立即收取" },
        "settings" => if en { "Settings…" } else { "设置…" },
        "quit" => if en { "Quit 100mail" } else { "退出百邮" },
        _ => "",
    }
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
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    if let Err(e) = b.build(app) {
        tracing::warn!("托盘图标创建失败：{e}");
    }
}
