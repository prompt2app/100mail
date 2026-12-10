// Mac 打包时给附带的命令行工具 bin/100mail 签名（beforeBuildCommand 里 cargo build 之后执行）。
// Tauri 只签主程序和 externalBin，不签 bundle.resources 里的文件，这里用同一个签名身份补签。
// 只在 macOS 且设了 APPLE_SIGNING_IDENTITY 时生效；没设或是 ad-hoc（"-"）、其他系统直接跳过。
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, resolve } from "node:path";

const id = process.env.APPLE_SIGNING_IDENTITY;
if (process.platform !== "darwin" || !id || id === "-") process.exit(0);

const cli = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/100mail");
if (!existsSync(cli)) {
  console.error(`[sign-cli] 找不到 ${cli}`);
  process.exit(1);
}
execFileSync("codesign", ["--force", "--options", "runtime", "--timestamp", "-s", id, cli], { stdio: "inherit" });
console.log(`[sign-cli] 已签名 ${cli}`);
