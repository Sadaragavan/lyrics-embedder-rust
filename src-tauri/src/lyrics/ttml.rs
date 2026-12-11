use std::sync::LazyLock;

use regex::Regex;

use super::parser::{format_lrc_timestamp, format_word_timestamp};

static P_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<p\b([^>]*)>(.*?)</p>").unwrap());
static SPAN_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<span\b([^>]*)>(.*?)</span>").unwrap());
static BEGIN_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\bbegin\s*=\s*["']([^"']+)["']"#).unwrap());
static TAG_STRIP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());

fn parse_ttml_time_ms(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if let Some(ms_str) = s.strip_suffix("ms") {
        return ms_str.trim().parse::<f64>().ok().map(|v| v.round() as i64);
    }
    if let Some(sec_str) = s.strip_suffix('s') {
        return sec_str
            .trim()
            .parse::<f64>()
            .ok()
            .map(|v| (v * 1000.0).round() as i64);
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.as_slice() {
        [sec] => sec
            .parse::<f64>()
            .ok()
            .map(|v| (v * 1000.0).round() as i64),
        [min, sec] => {
            let m: f64 = min.parse().ok()?;
            let sc: f64 = sec.parse().ok()?;
            Some(((m * 60.0 + sc) * 1000.0).round() as i64)
        }
        [hr, min, sec] => {
            let h: f64 = hr.parse().ok()?;
            let m: f64 = min.parse().ok()?;
            let sc: f64 = sec.parse().ok()?;
            Some((((h * 3600.0) + (m * 60.0) + sc) * 1000.0).round() as i64)
        }
        _ => None,
    }
}

pub fn parse_ttml_to_lrc(xml: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for cap in P_TAG_RE.captures_iter(xml) {
        let attrs = &cap[1];
        let body = &cap[2];
        let line_begin = BEGIN_ATTR_RE
            .captures(attrs)
            .and_then(|c| parse_ttml_time_ms(&c[1]));

        let mut spans: Vec<String> = Vec::new();
        for sp in SPAN_TAG_RE.captures_iter(body) {
            let sp_attrs = &sp[1];
            let sp_text = TAG_STRIP_RE.replace_all(&sp[2], "").replace('\n', " ");
            let begin = BEGIN_ATTR_RE
                .captures(sp_attrs)
                .and_then(|c| parse_ttml_time_ms(&c[1]));
            if let Some(ms) = begin {
                spans.push(format!("{}{}", format_word_timestamp(ms), sp_text));
            } else {
                spans.push(sp_text);
            }
        }

        let line_text = if !spans.is_empty() {
            spans.join("")
        } else {
            TAG_STRIP_RE
                .replace_all(body, "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };

        let cleaned = line_text.trim();
        if cleaned.is_empty() {
            continue;
        }
        if let Some(ms) = line_begin {
            lines.push(format!("{}{}", format_lrc_timestamp(ms), cleaned));
        } else {
            lines.push(cleaned.to_string());
        }
    }
    lines.join("\n")
}
