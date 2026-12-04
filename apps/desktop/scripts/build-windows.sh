#!/usr/bin/env bash
# 在 macOS 上交叉打包 Windows 安装包（x64，NSIS）。需要：rustup target x86_64-pc-windows-msvc、cargo-xwin、makensis（brew install nsis）。
# 在 Windows 本机打包直接用：pnpm tauri build（tauri.windows.conf.json 会带上 100mail.exe 命令行）。
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=../..
T=x86_64-pc-windows-msvc
cargo xwin build --release --target $T -p mail-cli --manifest-path $ROOT/Cargo.toml
mkdir -p $ROOT/target/release
cp $ROOT/target/$T/release/100mail.exe $ROOT/target/release/100mail.exe
pnpm tauri build --runner cargo-xwin --target $T --bundles nsis \
  -c '{"build":{"beforeBuildCommand":"pnpm build"}}'
ls -la $ROOT/target/$T/release/bundle/nsis/
