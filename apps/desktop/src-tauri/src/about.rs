//! macOS「关于百邮」面板。
//!
//! 系统自带的关于面板大小随内容变化：只给名字和版本时只有一小块，版本号还会显示成「0.1.9 (0.1.9)」。
//! 这里自己调用 `orderFrontStandardAboutPanelWithOptions:`，补上简介、官网 / 源代码链接（可点击）
//! 和版权行；构建号传空字符串，括号里那份重复的版本号就不显示了。
//! 说明文字用 HTML 生成富文本：居中、可点链接；深色模式下系统会自动把黑字映射成浅色。

use tauri::{AppHandle, Wry};

/// 「去试试」链接：Prompt2App 生成页，按界面语言选中/英/日版，带 ref 方便官网统计来源。
fn builder_url(lang: &str) -> &'static str {
    match lang {
        "zh" => "https://prompt2app.dev/builder/?ref=100mail",
        "ja" => "https://prompt2app.dev/ja/builder/?ref=100mail",
        _ => "https://prompt2app.dev/en/builder/?ref=100mail",
    }
}

/// 「关于」面板说明区的 HTML（单独拆出来便于测试）。
pub fn credits_html(lang: &str) -> String {
    use crate::menu::{text, REPO_URL};
    const SITE_URL: &str = "https://prompt2app.dev";
    let esc = |s: String| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let colon = if matches!(lang, "zh" | "ja") { "：" } else { ": " };
    let link = |label: &str, url: &str| {
        let shown = url.trim_start_matches("https://");
        format!(r#"{}{colon}<a href="{url}">{shown}</a>"#, esc(text(lang, label)))
    };
    format!(
        concat!(
            // 必须声明编码：不写的话系统按 Latin-1 / GBK 之类解析，中日韩文字会变成乱码
            r#"<meta charset="utf-8">"#,
            r#"<div style="font-family:-apple-system,'PingFang SC',sans-serif;font-size:13px;line-height:1.7;text-align:center;color:#000">"#,
            "<div>{tagline}</div>",
            r#"<div style="font-size:12px">{made} <a href="{builder}">{try_it}</a></div>"#,
            r#"<div style="font-size:12px">{site}<br>{source}</div>"#,
            r#"<div style="font-size:11px;color:#666">{license}</div>"#,
            "</div>"
        ),
        tagline = esc(text(lang, "about.tagline")),
        made = esc(text(lang, "about.madeWith")),
        try_it = esc(text(lang, "about.tryIt")),
        builder = builder_url(lang),
        site = link("about.website", SITE_URL),
        source = link("about.source", REPO_URL),
        license = esc(text(lang, "about.license")),
    )
}

#[cfg(target_os = "macos")]
pub fn show(app: &AppHandle<Wry>) {
    let lang = crate::menu::current_lang(app);
    let _ = app.run_on_main_thread(move || show_native(&lang));
}

#[cfg(target_os = "macos")]
fn show_native(lang: &str) {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{
        NSAboutPanelOptionApplicationName, NSAboutPanelOptionApplicationVersion, NSAboutPanelOptionCredits,
        NSAboutPanelOptionVersion, NSApplication, NSAttributedStringAppKitDocumentFormats,
    };
    use objc2_foundation::{ns_string, NSAttributedString, NSData, NSDictionary, NSString};

    let Some(mtm) = MainThreadMarker::new() else { return };
    let name = NSString::from_str(&crate::menu::text(lang, "app.name"));
    let version = NSString::from_str(env!("CARGO_PKG_VERSION"));
    // 构建号置空：系统就不会在版本后面再加一份「(0.1.9)」
    let build = NSString::from_str("");
    let copyright = NSString::from_str("© 2026 Prompt2App");
    let html = NSData::with_bytes(credits_html(lang).as_bytes());
    // SAFETY: 传入的是合法的 HTML 数据；不需要读回文档属性
    let credits: Option<Retained<NSAttributedString>> =
        unsafe { NSAttributedString::initWithHTML_documentAttributes(NSAttributedString::alloc(), &html, None) };

    // SAFETY: 这些 NSAboutPanelOption* 都是 AppKit 导出的常量字符串
    let (k_name, k_app_ver, k_ver, k_credits) = unsafe {
        (
            NSAboutPanelOptionApplicationName,
            NSAboutPanelOptionApplicationVersion,
            NSAboutPanelOptionVersion,
            NSAboutPanelOptionCredits,
        )
    };
    let mut keys: Vec<&NSString> = vec![
        k_name,
        k_app_ver,
        k_ver,
        ns_string!("Copyright"),
    ];
    let mut values: Vec<&AnyObject> = vec![&name, &version, &build, &copyright];
    if let Some(c) = credits.as_deref() {
        keys.push(k_credits);
        values.push(c);
    }
    let options = NSDictionary::from_slices(&keys, &values);
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: 键都是面板支持的选项，值的类型与各键要求一致（NSString / NSAttributedString）
    unsafe { app.orderFrontStandardAboutPanelWithOptions(&options) };
}

#[cfg(not(target_os = "macos"))]
pub fn show(_app: &AppHandle<Wry>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_have_links_and_text_per_language() {
        for lang in ["zh", "en", "ja", "ko"] {
            let h = credits_html(lang);
            assert!(h.contains(r#"href="https://prompt2app.dev""#), "{lang}");
            assert!(h.contains(crate::menu::REPO_URL), "{lang}");
            assert!(h.contains("/builder/?ref=100mail"), "{lang}");
            assert!(!h.contains("about."), "{lang} 缺文案：{h}");
            assert!(h.starts_with(r#"<meta charset="utf-8">"#), "{lang} 要声明 UTF-8，否则乱码");
        }
    }
}
