// 「反馈问题」弹窗（feedback-sdk）：设置页和原生菜单「反馈问题…」都从这里打开，软件名、版本、语言、主题统一在此取。
import { getVersion } from "@tauri-apps/api/app";
import P2AFeedback from "./lib/p2a-feedback.js";
import type { Settings } from "./types";

export async function openFeedback(settings: Pick<Settings, "language" | "theme">): Promise<void> {
  const version = await getVersion().catch(() => "dev");
  P2AFeedback.open({
    app: "100mail",
    version,
    lang: settings.language,
    theme: settings.theme === "system" ? "auto" : settings.theme,
  });
}
