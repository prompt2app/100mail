//! 把 Google OAuth 客户端编进程序，发版后用户不必自己配 oauth.json。
//!
//! 来源（优先级从高到低）：
//! 1. 环境变量 P2A_GOOGLE_CLIENT_ID / P2A_GOOGLE_CLIENT_SECRET（option_env! 直接读到，这里不处理）
//! 2. 仓库根目录的 google-oauth.json（已加入 .gitignore，不进仓库）：
//!    {"google":{"clientId":"...","clientSecret":"..."}}
//!
//! 两者都没有时不设置，运行时只认数据目录里的 oauth.json。

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=P2A_GOOGLE_CLIENT_ID");
    println!("cargo:rerun-if-env-changed=P2A_GOOGLE_CLIENT_SECRET");
    let file = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../google-oauth.json");
    println!("cargo:rerun-if-changed={}", file.display());

    if std::env::var("P2A_GOOGLE_CLIENT_ID").map(|s| !s.trim().is_empty()).unwrap_or(false) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&file) else { return };
    let v: serde_json::Value = serde_json::from_str(&text).expect("google-oauth.json 不是合法 JSON");
    let g = &v["google"];
    if let Some(id) = g["clientId"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        println!("cargo:rustc-env=P2A_GOOGLE_CLIENT_ID={id}");
        if let Some(secret) = g["clientSecret"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            println!("cargo:rustc-env=P2A_GOOGLE_CLIENT_SECRET={secret}");
        }
    }
}
