//! 设置 → AI 智能体：命令行授权的读写，以及把应用包里的 100mail 命令行链接到 ~/.local/bin。
//! 授权存数据库 kv 表（键 cli_access），和命令行读的是同一份，见 mail_core::cli_support。

use std::path::{Path, PathBuf};

use mail_core::cli_support::{self, CliAccess};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

/// 应用包里的命令行可执行文件位置（见 tauri.conf.json 的 resources）。
const BUNDLED_REL: &str = "bin/100mail";
/// 安装目标：~/.local/bin/100mail（不需要管理员权限）。
const LINK_REL: &str = ".local/bin/100mail";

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

fn home() -> CmdResult<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| "找不到 HOME 目录".to_string())
}

/// 找到命令行可执行文件：先看 .app 的 Resources/bin，开发环境再看和应用同目录的 100mail（cargo build 产物）。
fn bundled_binary(app: &AppHandle) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join(BUNDLED_REL));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("100mail"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn in_path(dir: &Path) -> bool {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d == dir)).unwrap_or(false)
}

fn status_for(app: &AppHandle) -> CmdResult<CliStatus> {
    let link = home()?.join(LINK_REL);
    let bin = bundled_binary(app);
    let installed = match (&bin, std::fs::read_link(&link)) {
        (Some(b), Ok(target)) => target == *b,
        _ => false,
    };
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

/// 把应用包里的 100mail 软链接到 ~/.local/bin/100mail。已有同名普通文件时不覆盖，只替换链接。
#[tauri::command]
pub async fn install_cli(app: AppHandle) -> CmdResult<CliStatus> {
    let bin = bundled_binary(&app).ok_or_else(|| "这个版本里没有带命令行工具，请使用正式打包的百邮".to_string())?;
    let link = home()?.join(LINK_REL);
    if let Some(dir) = link.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建 {} 失败：{e}", dir.display()))?;
    }
    match std::fs::symlink_metadata(&link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            std::fs::remove_file(&link).map_err(|e| format!("替换旧链接失败：{e}"))?;
        }
        Ok(_) => return Err(format!("{} 已经存在，而且不是百邮的链接。请先把它删除后再安装", link.display())),
        Err(_) => {}
    }
    std::os::unix::fs::symlink(&bin, &link).map_err(|e| format!("创建链接失败：{e}"))?;
    status_for(&app)
}
