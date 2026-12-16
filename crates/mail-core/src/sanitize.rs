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
    b.add_generic_attributes(["style", "class", "id", "align", "valign", "bgcolor", "width", "height", "dir"]);
    // 表格排版邮件（Cloudflare 等）的按钮底色、卡片宽度、行间距全靠这些老式属性：
    // 删掉 bgcolor 后按钮成了白底白字，删掉 cellspacing/width 后版面散开（LHZP 邮件按钮不见）。
    b.add_tag_attributes("table", ["border", "cellpadding", "cellspacing", "role"]);
    b.add_tags(["font", "center"]);
    b.add_tag_attributes("font", ["color", "face", "size"]);
    b.url_schemes(HashSet::from(["http", "https", "mailto", "cid", "data"]))
        .link_rel(Some("noopener noreferrer nofollow"))
        .clean_content_tags(HashSet::from(["script", "style", "iframe", "object", "embed", "form", "noscript", "frame", "frameset", "title"]))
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
    // <style> 里有表格折叠、按钮文字颜色、链接颜色等排版规则；ammonia 只能整块删，这里先取出来清洗后放回最前面。
    let css: String = extract_style_blocks(raw).iter().filter_map(|c| clean_css(c)).collect::<Vec<_>>().join("\n");
    let body = b.clean(raw).to_string();
    let html = if css.is_empty() { body } else { format!("<style>{css}</style>{body}") };
    Sanitized { html, has_remote_images: blocked.load(Ordering::Relaxed) }
}

/// 取出所有 `<style>…</style>` 的内容（不区分大小写）。
fn extract_style_blocks(raw: &str) -> Vec<String> {
    let lower = raw.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = lower[pos..].find("<style") {
        let start = pos + i;
        let Some(gt) = lower[start..].find('>') else { break };
        let content_start = start + gt + 1;
        let Some(end) = lower[content_start..].find("</style") else { break };
        out.push(raw[content_start..content_start + end].to_string());
        pos = content_start + end + 7;
    }
    out
}

/// 清洗一段 CSS：去掉注释和 @import，url(...) 换成 none（防追踪像素/远程资源），
/// 带转义符或脚本入口（expression/behavior 等）的整块丢弃；`<` 一律丢弃，防止闭合 style 标签。
fn clean_css(css: &str) -> Option<String> {
    let mut s = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        s.push_str(&rest[..i]);
        match rest[i + 2..].find("*/") {
            Some(j) => rest = &rest[i + 2 + j + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    s.push_str(rest);
    let s = s.replace("<!--", "").replace("-->", "");
    if s.contains('\\') || s.contains('<') {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if ["expression", "javascript:", "behavior", "-moz-binding", "@import", "@font-face", "image-set("]
        .iter()
        .any(|k| lower.contains(k))
    {
        return None;
    }
    // url( 不区分大小写替换成 none
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(k) = lower[i..].find("url(") {
        let at = i + k;
        out.push_str(&s[i..at]);
        match lower[at..].find(')') {
            Some(e) => i = at + e + 1,
            None => {
                i = s.len();
                break;
            }
        }
        out.push_str("none");
    }
    out.push_str(&s[i..]);
    let out = out.trim().to_string();
    if out.is_empty() { None } else { Some(out) }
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
    fn keeps_table_layout_attrs_and_cleaned_style_block() {
        let raw = r##"<html><head><title>Hidden title</title><style>/* c */ .button a{color:#FFFFFF !important} table{border-collapse:collapse} .bg{background:url(https://t.example/p.gif)}</style></head>
<body><table class="button" cellpadding="0" cellspacing="0" bgcolor="#FF6633" width="650" background="https://t.example/b.gif"><tr><td align="center" valign="top"><a href="https://x.example">Verify</a></td></tr></table></body></html>"##;
        let s = sanitize_html(raw, &HashMap::new(), false);
        assert!(s.html.contains(r##"bgcolor="#FF6633""##), "{}", s.html);
        assert!(s.html.contains(r#"cellspacing="0""#), "{}", s.html);
        assert!(s.html.contains(r#"width="650""#), "{}", s.html);
        assert!(s.html.starts_with("<style>"), "{}", s.html);
        assert!(s.html.contains("border-collapse:collapse"), "{}", s.html);
        assert!(!s.html.contains("t.example"), "{}", s.html);
        assert!(!s.html.contains("Hidden title"), "{}", s.html);
        for bad in ["<style>a{x:expression(1)}</style>", "<style>@import 'https://e.example/a.css';</style>", r"<style>a{background:u\72l(https://e.example)}</style>"] {
            let s = sanitize_html(bad, &HashMap::new(), true);
            assert!(!s.html.contains("<style"), "{}", s.html);
        }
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
