//! 百邮 100mail 桌面外壳：把 mail-core 引擎装进 Tauri 2。

mod about;
mod account_setup;
mod auth_window;
mod autostart;
mod cli;
mod commands;
mod first_click;
mod menu;
mod notify;
// Windows 一直有托盘图标；macOS 只在「隐藏程序坞图标」时放菜单栏图标
#[cfg(any(windows, target_os = "macos"))]
mod tray;

use std::sync::Arc;

use commands::{AppState, KeyringSecrets, TauriSink};
use mail_core::engine::Engine;
use tauri::Manager;

/// 日志目录：macOS ~/Library/Logs/100mail，Windows %LOCALAPPDATA%\100mail\logs。
fn log_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("100mail").join("logs"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Library/Logs/100mail"))
    }
}

/// 日志写到 log_dir()/100mail.log（启动时超过 5MB 就清空重写），
/// 用于排查「一直在同步」「收不到信」这类问题：每个账号、每个文件夹的同步开始/结束/错误都会记录。
fn init_logging() {
    let Some(dir) = log_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("100mail.log");
    if std::fs::metadata(&path).map(|m| m.len() > 5 * 1024 * 1024).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else { return };
    let filter = tracing_subscriber::EnvFilter::try_from_env("P2A_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,mail_core=debug"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .try_init();
    tracing::info!("百邮启动 v{}", env!("CARGO_PKG_VERSION"));
}

pub fn run() {
    init_logging();
    let builder = tauri::Builder::default();
    // 单实例：已经在运行时再次打开只通知现有实例并退出（避免重启恢复 + 开机自启同时启动出两个菜单栏图标）。
    // 必须是第一个插件；设了 P2A_DATA_DIR 测试模式时放行多开，避免影响真实百邮。
    let builder = if commands::test_data_dir().is_none() {
        builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // 开机自启晚于系统恢复启动时，不要把主窗口弹出来，静默退掉重复实例即可
            if args.iter().any(|a| a == autostart::ARG) {
                tracing::info!("检测到已有百邮运行，忽略重复的开机自启");
                return;
            }
            show_main(app);
        }))
    } else {
        builder
    };
    builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![autostart::ARG]),
        ))
        // 后台运行：关主窗口（红色按钮 / ⌘W）只是隐藏，继续收信、更新角标和通知；⌘Q 或菜单「退出百邮」才真正退出
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                hide_main(window);
            }
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let dir = commands::data_dir(&handle).map_err(|e| Box::<dyn std::error::Error>::from(e))?;
            // 测试数据目录（P2A_DATA_DIR）：密码用目录里的 secrets.json，不碰钥匙串里所有账号合存的那一条
            let secrets: Arc<dyn mail_core::engine::Secrets> = if commands::test_data_dir().is_some() {
                tracing::warn!("测试模式：数据目录 {}，密码存 secrets.json，不使用钥匙串", dir.display());
                Arc::new(
                    mail_core::cli_support::FileSecrets::open(&dir.join("secrets.json"))
                        .map_err(|e| Box::<dyn std::error::Error>::from(e.to_string()))?,
                )
            } else {
                Arc::new(KeyringSecrets)
            };
            let engine = Engine::open(&dir, secrets, Arc::new(TauriSink { app: handle.clone() }))
                .map_err(|e| Box::<dyn std::error::Error>::from(e.to_string()))?;
            // start() 内部使用 tokio::spawn，需要在运行时上下文中调用
            let e2 = engine.clone();
            tauri::async_runtime::spawn(async move {
                e2.start();
            });
            // macOS：窗口在后台时第一下点击只激活应用、按钮收不到，装了监听后第一下就生效
            first_click::install();
            // 菜单栏：首次启动按系统语言，之后跟设置（zh/en）；设置变化时在 set_settings 里重建
            app.manage(menu::MenuState::default());
            let settings = menu::effective_settings(&engine).unwrap_or_default();
            menu::install(&handle, &settings);
            // 系统通知：注册 macOS 前台展示代理；通知开着则请求一次授权
            notify::init(&handle, settings.notifications);
            // 自测：P2A_TEST_NOTIFY=1 启动后 6 秒发一条测试通知（看日志里走的哪条通道）
            if std::env::var("P2A_TEST_NOTIFY").is_ok() {
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(6)).await;
                    notify::test_banner(&h);
                    if let Some(w) = tauri::Manager::get_webview_window(&h, "main") {
                        let r = w.set_badge_count(Some(3));
                        tracing::info!("测试角标 3：{:?}", r);
                    }
                });
            }
            app.manage(AppState { engine });
            // Windows：主窗口不用系统标题栏（LHZP-3613）。界面按 macOS 隐藏标题栏设计，顶栏本身就是标题栏，
            // 再叠一条系统标题栏，顶部就空出一大截；最小化 / 最大化 / 关闭由前端 WindowControls 画在右上角。
            // 去掉边框后 Tauri 自己接管四边拖动改大小；保留阴影（Windows 11 上还有圆角）。
            #[cfg(windows)]
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_decorations(false);
                let _ = w.set_shadow(true);
            }
            // 主窗口在 tauri.conf.json 里是隐藏创建的：手动打开时在这里显示；
            // 开机自动启动（带 --autostart 参数）时不弹窗口，在后台收信，点程序坞/托盘图标再打开
            if autostart::launched_at_login() {
                #[cfg(target_os = "macos")]
                tray::on_main_hidden(&handle);
                tracing::info!("开机自动启动：主窗口不显示，后台收信");
            } else if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
            Ok(())
        })
        .on_menu_event(|app, event| menu::on_event(app, event.id().as_ref()))
        .invoke_handler(tauri::generate_handler![
            commands::list_providers,
            commands::get_sender_icon,
            commands::detect_provider,
            commands::test_account,
            commands::add_account,
            commands::update_account,
            commands::remove_account,
            commands::list_accounts,
            commands::list_folders,
            commands::create_folder,
            commands::delete_folder,
            commands::list_contacts,
            commands::check_update,
            commands::delete_contact,
            commands::sync_now,
            commands::list_messages,
            commands::get_thread,
            commands::get_message,
            commands::load_remote_images,
            commands::get_raw_message,
            commands::export_message,
            commands::set_seen,
            commands::mark_all_read,
            commands::set_flagged,
            commands::set_pinned,
            commands::archive,
            commands::undo_move,
            commands::count_by_date,
            commands::archive_by_date,
            commands::list_blocklist,
            commands::add_block_rule,
            commands::import_block_rules,
            commands::remove_block_rule,
            commands::preview_block,
            commands::block_senders,
            commands::list_block_log,
            commands::restore_blocked,
            commands::set_account_enabled,
            commands::list_rules,
            commands::add_rule,
            commands::update_rule,
            commands::remove_rule,
            commands::reorder_rules,
            commands::preview_rule,
            commands::oauth_configured,
            commands::oauth_start,
            commands::oauth_cancel,
            commands::read_clipboard_auth_code,
            commands::clipboard_file_paths,
            commands::save_pasted_file,
            auth_window::open_auth_window,
            auth_window::close_auth_window,
            auth_window::submit_auth_code,
            account_setup::test_account_steps,
            commands::trash,
            commands::move_messages,
            commands::mark_spam,
            commands::snooze,
            commands::unsnooze,
            commands::save_attachment,
            commands::open_attachment,
            commands::save_draft,
            commands::get_draft,
            commands::delete_draft,
            commands::send,
            commands::cancel_send,
            commands::list_outbox,
            commands::retry_send,
            commands::search_contacts,
            commands::address_book,
            commands::sync_address_books,
            commands::get_settings,
            commands::set_settings,
            commands::request_notification_permission,
            commands::set_dock_badge,
            commands::frontend_log,
            autostart::get_autostart,
            autostart::set_autostart,
            cli::get_cli_access,
            cli::set_cli_access,
            cli::get_cli_status,
            cli::install_cli,
            menu::set_menu_state,
        ])
        .build(tauri::generate_context!())
        .expect("百邮启动失败")
        .run(|app, event| {
            // 点程序坞图标时把隐藏的主窗口叫回来
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                show_main(app);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}

/// 隐藏主窗口（后台运行）。全屏时先退出全屏再隐藏，否则 macOS 会留下一块黑屏空间。
fn hide_main(window: &tauri::Window) {
    if window.is_fullscreen().unwrap_or(false) {
        let _ = window.set_fullscreen(false);
        let w = window.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
            let _ = w.hide();
            #[cfg(target_os = "macos")]
            tray::on_main_hidden(w.app_handle());
        });
    } else {
        let _ = window.hide();
        // 开着「隐藏程序坞图标」时，点叉号关窗口后隐藏程序坞图标（最小化不走这里，图标留着）
        #[cfg(target_os = "macos")]
        tray::on_main_hidden(window.app_handle());
    }
    tracing::info!("主窗口已隐藏，百邮在后台继续收信");
}

/// 显示并聚焦主窗口（点程序坞图标、点通知时用）。
pub fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = tauri::Manager::get_webview_window(app, "main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    // 开着「隐藏程序坞图标」时，窗口打开期间恢复程序坞图标并把百邮切到前台
    #[cfg(target_os = "macos")]
    tray::on_main_shown(app);
}
