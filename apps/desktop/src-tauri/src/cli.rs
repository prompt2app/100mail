//! 设置 → AI 智能体：命令行授权的读写，以及把应用包里的 100mail 命令行链接到 ~/.local/bin。
//! 授权存数据库 kv 表（键 cli_access），和命令行读的是同一份，见 mail_core::cli_support。

use std::path::{Path, PathBuf};

use mail_core::cli_support::{self, CliAccess};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

/// 应用包里的命令行可执行文件位置（见 tauri.conf.json / tauri.windows.conf.json 的 resources）。
#[cfg(not(windows))]
const BIN_NAME: &str = "100mail";
#[cfg(windows)]
const BIN_NAME: &str = "100mail.exe";

/// 安装位置。macOS：~/.local/bin/100mail（软链接，不需要管理员权限）。
/// Windows：%LOCALAPPDATA%\Microsoft\WindowsApps\100mail.exe（复制一份；这个目录默认就在用户 PATH 里，
/// 普通用户创建软链接又要开发者模式，所以用复制，升级后在设置里再点一次「安装」即可更新）。
fn link_path() -> CmdResult<PathBuf> {
    #[cfg(windows)]
    {
        let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or_else(|| "找不到 LOCALAPPDATA 目录".to_string())?;
        Ok(base.join("Microsoft").join("WindowsApps").join(BIN_NAME))
    }
    #[cfg(not(windows))]
    {
        Ok(home()?.join(".local/bin").join(BIN_NAME))
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliStatus {
    /// 包里是否带了命令行可执行文件（开发环境里只有 cargo 构建出来的才有）。
    pub bundled: bool,
    /// 命令行可执行文件的路径（bundled 为 false 时为 null）。
    pub binary_path: Option<String>,
    /// 链接位置 ~/.local/bin/100mail。
    pub link_path: String,
    /// 链接存在，并且指向当前应用里的可执行文件。
    pub installed: bool,
    /// ~/.local/bin 是否已经在 PATH 里。
    pub in_path: bool,
    /// 示例命令（界面上可复制）。
    pub example: String,
}

#[cfg(not(windows))]
fn home() -> CmdResult<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| "找不到 HOME 目录".to_string())
}

/// 找到命令行可执行文件：先看 .app 的 Resources/bin，开发环境再看和应用同目录的 100mail（cargo build 产物）。
fn bundled_binary(app: &AppHandle) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join("bin").join(BIN_NAME));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(BIN_NAME));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn in_path(dir: &Path) -> bool {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d == dir)).unwrap_or(false)
}

/// macOS：链接指向当前应用里的可执行文件。Windows：复制的那份和应用里的内容一样（版本一致）。
#[cfg(not(windows))]
fn is_installed(bin: &Path, link: &Path) -> bool {
    std::fs::read_link(link).map(|t| t == bin).unwrap_or(false)
}

#[cfg(windows)]
fn is_installed(bin: &Path, link: &Path) -> bool {
    match (std::fs::read(bin), std::fs::read(link)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn status_for(app: &AppHandle) -> CmdResult<CliStatus> {
    let link = link_path()?;
    let bin = bundled_binary(app);
    let installed = bin.as_deref().map(|b| is_installed(b, &link)).unwrap_or(false);
    let link_dir = link.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok(CliStatus {
        bundled: bin.is_some(),
        binary_path: bin.as_ref().map(|p| p.to_string_lossy().into_owned()),
        link_path: link.to_string_lossy().into_owned(),
        installed,
        in_path: in_path(&link_dir),
        example: "100mail list --unread --limit 5".into(),
    })
}

#[tauri::command]
pub async fn get_cli_access(state: State<'_, AppState>) -> CmdResult<CliAccess> {
    cli_support::load_access(state.engine.store()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_cli_access(state: State<'_, AppState>, access: CliAccess) -> CmdResult<CliAccess> {
    cli_support::save_access(state.engine.store(), &access).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_cli_status(app: AppHandle) -> CmdResult<CliStatus> {
    status_for(&app)
}

/// 安装命令行。macOS：软链接到 ~/.local/bin/100mail（已有同名普通文件时不覆盖，只替换链接）。
/// Windows：复制到 WindowsApps（已有的 100mail.exe 直接覆盖为新版本）。
#[tauri::command]
pub async fn install_cli(app: AppHandle) -> CmdResult<CliStatus> {
    let bin = bundled_binary(&app).ok_or_else(|| "这个版本里没有带命令行工具，请使用正式打包的 100mail".to_string())?;
    let link = link_path()?;
    if let Some(dir) = link.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建 {} 失败：{e}", dir.display()))?;
    }
    #[cfg(windows)]
    {
        std::fs::copy(&bin, &link).map_err(|e| format!("复制到 {} 失败：{e}", link.display()))?;
    }
    #[cfg(not(windows))]
    {
        match std::fs::symlink_metadata(&link) {
            Ok(meta) if meta.file_type().is_symlink() => {
                std::fs::remove_file(&link).map_err(|e| format!("替换旧链接失败：{e}"))?;
            }
            Ok(_) => return Err(format!("{} 已经存在，而且不是 100mail 的链接。请先把它删除后再安装", link.display())),
            Err(_) => {}
        }
        std::os::unix::fs::symlink(&bin, &link).map_err(|e| format!("创建链接失败：{e}"))?;
    }
    status_for(&app)
}
