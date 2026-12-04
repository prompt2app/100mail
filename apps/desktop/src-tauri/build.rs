use std::fs;

/// 只允许内嵌授权码窗口（远程页面）调用的命令，主窗口不需要。
const REMOTE_ONLY: &[&str] = &["submit_auth_code"];

/// 从 src/lib.rs 的 `generate_handler![...]` 里读出全部已注册命令名。
/// 这样新增命令只需在 lib.rs 注册一次，权限会自动生成——
/// 之前手工维护列表漏登记，导致主窗口所有命令被 ACL 拒绝（"Command list_messages not allowed by ACL"）。
fn registered_commands() -> Vec<String> {
    let src = fs::read_to_string("src/lib.rs").expect("read src/lib.rs");
    let start = src.find("generate_handler![").expect("generate_handler! not found in src/lib.rs");
    let body = &src[start + "generate_handler![".len()..];
    let end = body.find(']').expect("unterminated generate_handler!");
    let cmds: Vec<String> = body[..end]
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.starts_with("//"))
        .map(|s| s.rsplit("::").next().unwrap().trim().to_string())
        .collect();
    assert!(cmds.len() > 10, "parsed too few commands from generate_handler!: {cmds:?}");
    cmds
}

fn main() {
    println!("cargo:rerun-if-changed=src/lib.rs");
    let cmds = registered_commands();
    let main_perms: Vec<String> = cmds
        .iter()
        .filter(|c| !REMOTE_ONLY.contains(&c.as_str()))
        .map(|c| format!("  \"allow-{}\",", c.replace('_', "-")))
        .collect();

    // 主窗口权限集：除远程专用命令外的全部应用命令（capabilities/default.json 引用 main-window-commands）
    let toml = format!(
        "# 由 build.rs 根据 src/lib.rs 的 generate_handler! 自动生成，不要手改\n\n[[set]]\nidentifier = \"main-window-commands\"\ndescription = \"百邮主窗口可调用的全部应用命令（不含远程授权码窗口专用命令）\"\npermissions = [\n{}\n]\n",
        main_perms.join("\n")
    );
    fs::create_dir_all("permissions").unwrap();
    let path = "permissions/main-window.toml";
    if fs::read_to_string(path).ok().as_deref() != Some(toml.as_str()) {
        fs::write(path, toml).unwrap();
    }

    // AppManifest::commands 需要 'static 切片；build 脚本是一次性进程，泄漏无妨
    let names: &'static [&'static str] =
        Box::leak(cmds.into_iter().map(|c| &*Box::leak(c.into_boxed_str())).collect::<Vec<&'static str>>().into_boxed_slice());
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(names)),
    )
    .expect("tauri build failed");
}
