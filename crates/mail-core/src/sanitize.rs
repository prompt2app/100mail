//! HTML 清洗：ammonia 去掉脚本、事件属性、表单、iframe 等；
//! 远程图片默认拦截（去掉 src），`cid:` 内嵌图片转成 data: URL。

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct Sanitized {
    pub html: String,
    /// 是否有被拦下的远程图片（前端据此显示「显示图片」）。
    pub has_remote_images: bool,
}

/// `cid_map`：content-id（不含 <>）→ data: URL。`allow_remote`：是否放行远程图片。
pub fn sanitize_html(raw: &str, cid_map: &HashMap<String, String>, allow_remote: bool) -> Sanitized {
    let blocked = Arc::new(AtomicBool::new(false));
    let blocked_in = blocked.clone();
    let cid_map = cid_map.clone();

    let mut b = ammonia::Builder::default();
    // 营销邮件靠内联 style 排版，class 用于签名等识别；默认白名单会把它们删掉。
    b.add_generic_attributes(["style", "class"]);
    b.url_schemes(HashSet::from(["http", "https", "mailto", "cid", "data"]))
        .link_rel(Some("noopener noreferrer nofollow"))
        .clean_content_tags(HashSet::from(["script", "style", "iframe", "object", "embed", "form", "noscript", "frame", "frameset"]))
        .attribute_filter(move |element, attr, value| {
            let v = value.trim();
            if element == "img" && attr == "src" {
                if let Some(cid) = v.strip_prefix("cid:") {
                    let key = cid.trim_matches(|c| c == '<' || c == '>');
                    return cid_map.get(key).map(|d| Cow::Owned(d.clone()));
                }
                if v.starts_with("http://") || v.starts_with("https://") || v.starts_with("//") {
                    if allow_remote {
                        return Some(value.into());
                    }
                    blocked_in.store(true, Ordering::Relaxed);
                    return None;
                }
                if v.starts_with("data:image/") {
                    return Some(value.into());
                }
                return None;
            }
            if attr == "style" {
                // style 里的 url() 会绕过远程图片拦截（追踪像素），expression/behavior 是旧式脚本入口，一律去掉整条 style。
                let lower = v.to_ascii_lowercase();
                if ["url(", "expression", "javascript:", "@import", "behavior", "-moz-binding"].iter().any(|k| lower.contains(k)) {
                    return None;
                }
            }
            if attr == "href" && v.to_ascii_lowercase().starts_with("data:") {
                return None;
            }
            Some(value.into())
        });
    let html = b.clean(raw).to_string();
    Sanitized { html, has_remote_images: blocked.load(Ordering::Relaxed) }
}

/// 纯文本转 HTML（无 HTML 正文时使用）。
pub fn text_to_html(text: &str) -> String {
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    format!("<div>{}</div>", escaped.replace('\n', "<br>"))
}

/// HTML 转纯文本（用于搜索索引与摘要）。
pub fn html_to_text(html: &str) -> String {
    let stripped = ammonia::Builder::empty().clean(html).to_string();
    stripped
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_script_handlers_and_blocks_remote_images() {
        let raw = r#"<p onclick="x()">hi</p><script>alert(1)</script><img src="https://tracker.example/a.gif" onerror="bad()"><iframe src="evil"></iframe><a href="javascript:alert(2)">l</a>"#;
        let s = sanitize_html(raw, &HashMap::new(), false);
        assert!(!s.html.contains("script"), "{}", s.html);
        assert!(!s.html.contains("onclick"), "{}", s.html);
        assert!(!s.html.contains("onerror"), "{}", s.html);
        assert!(!s.html.contains("tracker.example"), "{}", s.html);
        assert!(!s.html.contains("iframe"), "{}", s.html);
        assert!(!s.html.contains("javascript:"), "{}", s.html);
        assert!(s.has_remote_images);
        let allowed = sanitize_html(raw, &HashMap::new(), true);
        assert!(allowed.html.contains("tracker.example"));
    }

    #[test]
    fn maps_cid_images_to_data_urls() {
        let mut m = HashMap::new();
        m.insert("logo1".to_string(), "data:image/png;base64,AAAA".to_string());
        let s = sanitize_html(r#"<img src="cid:logo1">"#, &m, false);
        assert!(s.html.contains("data:image/png;base64,AAAA"), "{}", s.html);
        assert!(!s.has_remote_images);
    }

    #[test]
    fn keeps_inline_style_and_class_but_strips_dangerous_style() {
        let html = r#"<div class="signature" style="color:#333;font-size:14px">hi</div><p style="background:url(https://track.example/a.gif)">x</p>"#;
        let s = sanitize_html(html, &HashMap::new(), false);
        assert!(s.html.contains(r#"class="signature""#), "{}", s.html);
        assert!(s.html.contains("color:#333"), "{}", s.html);
        assert!(!s.html.contains("track.example"), "{}", s.html);
        let s2 = sanitize_html(r#"<p style="width:expression(alert(1))">y</p>"#, &HashMap::new(), false);
        assert!(!s2.html.contains("expression"), "{}", s2.html);
    }

    #[test]
    fn remote_images_blocked_unless_allowed() {
        let html = r#"<img src="https://x.example/a.png">"#;
        let blocked = sanitize_html(html, &HashMap::new(), false);
        assert!(blocked.has_remote_images);
        assert!(!blocked.html.contains("x.example"));
        let allowed = sanitize_html(html, &HashMap::new(), true);
        assert!(allowed.html.contains("x.example"));
    }
}
