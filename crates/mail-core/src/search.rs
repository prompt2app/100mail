//! 搜索语法解析（第二轮 §29）。
//!
//! 支持：`from:` `to:` `cc:` `subject:` `has:attachments` `in:<文件夹角色>` `is:unread|read|flagged`
//! `since:YYYY-MM-DD` `before:YYYY-MM-DD` `last week`、双引号短语，其余词作为全文搜索词（FTS5 trigram）。
//! 多个条件之间是「且」。日期按固定 UTC+8（本产品面向中国大陆用户）换算成本地零点。

const DAY_MS: i64 = 86_400_000;
/// 日期按东八区零点解释
const LOCAL_OFFSET_MS: i64 = 8 * 3_600_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    From(String),
    To(String),
    Cc(String),
    /// 和某人的往来邮件：发件人、收件人或抄送里有他（通讯录「往来邮件」用）
    With(String),
    Subject(String),
    HasAttachments,
    /// 文件夹角色名（inbox / sent / drafts / trash / junk / archive / all / other）
    In(String),
    Unread,
    Read,
    Flagged,
    /// date >= ms
    Since(i64),
    /// date < ms
    Before(i64),
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// 自由词和引号短语，每一项都必须命中（AND）
    pub text: Vec<String>,
    pub filters: Vec<Filter>,
}

struct Tok {
    raw: String,
    val: String,
    quoted_start: bool,
}

const KEYS: &[&str] = &["from", "to", "cc", "with", "subject", "has", "in", "is", "since", "before"];

fn tokenize(input: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();
    loop {
        while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let quoted_start = chars.peek() == Some(&'"');
        let mut raw = String::new();
        let mut val = String::new();
        let mut in_quote = false;
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() && !in_quote {
                break;
            }
            chars.next();
            raw.push(c);
            if c == '"' {
                in_quote = !in_quote;
            } else {
                val.push(c);
            }
        }
        out.push(Tok { raw, val, quoted_start });
    }
    out
}

/// 解析 `key:value`；key 必须是已知关键字（且不在引号里）
fn split_key(t: &Tok) -> Option<(String, String)> {
    if t.quoted_start {
        return None;
    }
    let idx = t.raw.find(':')?;
    let key = t.raw[..idx].to_ascii_lowercase();
    if !KEYS.contains(&key.as_str()) {
        return None;
    }
    // key 部分不含引号，所以 val 里同样位置之前就是 key 本身
    Some((key, t.val[idx + 1..].to_string()))
}

fn normalize_role(v: &str) -> String {
    match v.to_ascii_lowercase().as_str() {
        "spam" | "junk" => "junk".into(),
        "draft" | "drafts" => "drafts".into(),
        "deleted" | "trash" => "trash".into(),
        "sent" => "sent".into(),
        "archive" | "archived" => "archive".into(),
        "all" => "all".into(),
        "inbox" => "inbox".into(),
        other => other.to_string(),
    }
}

/// 解析 `YYYY-MM-DD` 或 `YYYY/MM/DD`，返回东八区当天零点的毫秒时间戳
pub fn parse_date(v: &str) -> Option<i64> {
    let parts: Vec<&str> = v.trim().split(|c| c == '-' || c == '/').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: i64 = parts[1].parse().ok()?;
    let d: i64 = parts[2].parse().ok()?;
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    Some(days_from_civil(y, m, d) * DAY_MS - LOCAL_OFFSET_MS)
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
    }
}

/// 公历日期 → 自 1970-01-01 起的天数（Howard Hinnant 算法）
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn filter_for(key: &str, value: &str, now_ms: i64) -> Option<Filter> {
    let v = value.trim();
    match key {
        "from" | "to" | "cc" | "with" | "subject" if v.is_empty() => None,
        "with" => Some(Filter::With(v.into())),
        "from" => Some(Filter::From(v.into())),
        "to" => Some(Filter::To(v.into())),
        "cc" => Some(Filter::Cc(v.into())),
        "subject" => Some(Filter::Subject(v.into())),
        "has" if v.eq_ignore_ascii_case("attachments") || v.eq_ignore_ascii_case("attachment") => Some(Filter::HasAttachments),
        "in" if !v.is_empty() => Some(Filter::In(normalize_role(v))),
        "is" => match v.to_ascii_lowercase().as_str() {
            "unread" => Some(Filter::Unread),
            "read" => Some(Filter::Read),
            "flagged" | "starred" => Some(Filter::Flagged),
            _ => None,
        },
        "since" => parse_date(v).map(Filter::Since),
        "before" => parse_date(v).map(Filter::Before),
        _ => {
            let _ = now_ms;
            None
        }
    }
}

/// 解析搜索框文本。`now_ms` 用于 `last week` 等相对时间。
pub fn parse(input: &str, now_ms: i64) -> Parsed {
    let toks = tokenize(input);
    let mut p = Parsed::default();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        i += 1;
        if !t.quoted_start {
            if let Some((key, value)) = split_key(t) {
                if value.trim().is_empty() {
                    // 空取值（如 `from:`）直接忽略，不当作搜索词
                    continue;
                }
                if let Some(f) = filter_for(&key, &value, now_ms) {
                    p.filters.push(f);
                    continue;
                }
                // 不认识的取值（如 has:xxx、since:乱码）当作普通搜索词
                let v = t.val.trim();
                if !v.is_empty() {
                    p.text.push(v.to_string());
                }
                continue;
            }
            if t.val.eq_ignore_ascii_case("last") && i < toks.len() && !toks[i].quoted_start && toks[i].val.eq_ignore_ascii_case("week") {
                p.filters.push(Filter::Since(now_ms - 7 * DAY_MS));
                i += 1;
                continue;
            }
        }
        let v = t.val.trim();
        if !v.is_empty() {
            p.text.push(v.to_string());
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-04 00:00 东八区
    fn now() -> i64 {
        days_from_civil(2026, 12, 4) * DAY_MS - LOCAL_OFFSET_MS
    }

    fn ms(y: i64, m: i64, d: i64) -> i64 {
        parse_date(&format!("{y:04}-{m:02}-{d:02}")).unwrap()
    }

    #[test]
    fn plain_words_are_text_terms() {
        let p = parse("会议 纪要", now());
        assert_eq!(p.text, vec!["会议", "纪要"]);
        assert!(p.filters.is_empty());
    }

    #[test]
    fn quoted_phrase_is_one_term() {
        let p = parse(r#""项目 进度" 预算"#, now());
        assert_eq!(p.text, vec!["项目 进度", "预算"]);
    }

    #[test]
    fn unclosed_quote_takes_rest() {
        let p = parse(r#""abc def"#, now());
        assert_eq!(p.text, vec!["abc def"]);
    }

    #[test]
    fn from_to_cc_subject_with_plain_and_quoted_values() {
        let p = parse(r#"from:zhang to:li@x.com cc:wang subject:发票 from:"Zhang San""#, now());
        assert_eq!(
            p.filters,
            vec![
                Filter::From("zhang".into()),
                Filter::To("li@x.com".into()),
                Filter::Cc("wang".into()),
                Filter::Subject("发票".into()),
                Filter::From("Zhang San".into()),
            ]
        );
        assert!(p.text.is_empty());
    }

    #[test]
    fn keys_are_case_insensitive_and_empty_values_are_dropped() {
        let p = parse("FROM:a from: subject:", now());
        assert_eq!(p.filters, vec![Filter::From("a".into())]);
        assert!(p.text.is_empty());
    }

    #[test]
    fn has_attachments_in_is_flags() {
        let p = parse("has:attachments in:sent is:unread is:flagged is:read", now());
        assert_eq!(
            p.filters,
            vec![
                Filter::HasAttachments,
                Filter::In("sent".into()),
                Filter::Unread,
                Filter::Flagged,
                Filter::Read,
            ]
        );
    }

    #[test]
    fn in_aliases_normalize_to_roles() {
        assert_eq!(parse("in:Spam", now()).filters, vec![Filter::In("junk".into())]);
        assert_eq!(parse("in:deleted", now()).filters, vec![Filter::In("trash".into())]);
        assert_eq!(parse("in:inbox", now()).filters, vec![Filter::In("inbox".into())]);
    }

    #[test]
    fn since_before_use_local_midnight() {
        let p = parse("since:2026-11-01 before:2026/12/01", now());
        assert_eq!(p.filters, vec![Filter::Since(ms(2026, 11, 1)), Filter::Before(ms(2026, 12, 1))]);
        // 东八区零点 = UTC 16:00
        assert_eq!(ms(2026, 11, 1).rem_euclid(DAY_MS), DAY_MS - LOCAL_OFFSET_MS);
    }

    #[test]
    fn invalid_dates_fall_back_to_text() {
        let p = parse("since:2026-02-30 since:abc", now());
        assert!(p.filters.is_empty());
        assert_eq!(p.text, vec!["since:2026-02-30", "since:abc"]);
    }

    #[test]
    fn last_week_becomes_since_seven_days_ago() {
        let p = parse("last week 报价", now());
        assert_eq!(p.filters, vec![Filter::Since(now() - 7 * DAY_MS)]);
        assert_eq!(p.text, vec!["报价"]);
    }

    #[test]
    fn last_without_week_is_text_and_quoted_week_is_text() {
        let p = parse(r#"last "week""#, now());
        assert!(p.filters.is_empty());
        assert_eq!(p.text, vec!["last", "week"]);
    }

    #[test]
    fn unknown_key_is_plain_text() {
        let p = parse("http://a.b foo:bar has:pdf", now());
        assert!(p.filters.is_empty());
        assert_eq!(p.text, vec!["http://a.b", "foo:bar", "has:pdf"]);
    }

    #[test]
    fn quoted_key_like_text_is_not_a_filter() {
        let p = parse(r#""from:zhang""#, now());
        assert!(p.filters.is_empty());
        assert_eq!(p.text, vec!["from:zhang"]);
    }

    #[test]
    fn date_validation() {
        assert!(parse_date("2024-02-29").is_some());
        assert!(parse_date("2025-02-29").is_none());
        assert!(parse_date("2026-13-01").is_none());
        assert!(parse_date("2026-12").is_none());
    }

    #[test]
    fn days_from_civil_known_values() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
    }
}
