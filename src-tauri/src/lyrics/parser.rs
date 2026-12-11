use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::types::{LrcMetadataTag, LyricDocument, LyricLayerRole, LyricLine, LyricType};

static LINE_TS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(\d{1,3}):(\d{2})(?:\.(\d{1,3}))?\]").unwrap());
static WORD_TS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(\d{1,3}):(\d{2})(?:\.(\d{1,3}))?>").unwrap());
static META_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[([a-zA-Z]{2,12}):(.*)\]$").unwrap());
static CREDIT_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:作词|作曲|编曲|制作人?|和声|混音|母带|监制|统筹|策划|出品|录音|吉他|贝斯|鼓|键盘|钢琴|弦乐|词|曲|lyricist|composer|arranger|producer|mixed\s*by|mastered\s*by|vocals?)\s*[:：\-]",
    )
    .unwrap()
});

static KNOWN_LRC_META_KEYS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "ti", "ar", "al", "au", "lr", "by", "re", "ve", "tool", "la", "id", "sign", "total",
        "aa", "yr", "tn", "ds", "ge", "co", "isrc", "cp", "cm",
    ])
});

pub fn parse_timestamp_ms(min_str: &str, sec_str: &str, frac_opt: Option<&str>) -> Option<i64> {
    let mins: i64 = min_str.parse().ok()?;
    let secs: i64 = sec_str.parse().ok()?;
    if secs >= 60 {
        return None;
    }
    let frac_ms = match frac_opt {
        None | Some("") => 0,
        Some(f) if f.len() == 1 => f.parse::<i64>().ok()? * 100,
        Some(f) if f.len() == 2 => f.parse::<i64>().ok()? * 10,
        Some(f) => f[..3].parse::<i64>().ok()?,
    };
    Some(mins * 60_000 + secs * 1000 + frac_ms)
}

pub fn format_timestamp_body(ms: i64) -> String {
    let clamped = ms.max(0);
    let mins = clamped / 60_000;
    let secs = (clamped % 60_000) / 1000;
    let cs = (clamped % 1000) / 10;
    format!("{mins:02}:{secs:02}.{cs:02}")
}

pub fn format_lrc_timestamp(ms: i64) -> String {
    format!("[{}]", format_timestamp_body(ms))
}

pub fn format_word_timestamp(ms: i64) -> String {
    format!("<{}>", format_timestamp_body(ms))
}

pub fn has_word_timestamps(text: &str) -> bool {
    WORD_TS_RE.is_match(text)
}

pub fn strip_word_timestamps(text: &str) -> String {
    WORD_TS_RE.replace_all(text, "").to_string()
}

pub fn contains_cjk_or_kana(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c as u32,
            0x3040..=0x30FF |
            0x3400..=0x4DBF |
            0x4E00..=0x9FFF |
            0xAC00..=0xD7AF |
            0x1100..=0x11FF
        )
    })
}

pub fn contains_cyrillic(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c as u32, 0x0400..=0x052F))
}

pub fn is_likely_romanized_line(line: &str, primary_text: &str) -> bool {
    let clean = strip_word_timestamps(line).trim().to_string();
    if clean.is_empty() || contains_cjk_or_kana(&clean) || contains_cyrillic(&clean) {
        return false;
    }
    let has_latin = clean.chars().any(|c| c.is_ascii_alphabetic());
    if !has_latin {
        return false;
    }
    contains_cjk_or_kana(primary_text) || contains_cyrillic(primary_text)
}

pub fn detect_line_roles(texts: &[String]) -> Vec<LyricLayerRole> {
    if texts.is_empty() {
        return vec![];
    }
    if texts.len() == 1 {
        return vec![LyricLayerRole::Primary];
    }
    let primary = &texts[0];
    let mut roles = Vec::with_capacity(texts.len());
    roles.push(LyricLayerRole::Primary);

    let mut has_trans = false;
    let mut has_roma = false;
    for text in &texts[1..] {
        if !has_roma && is_likely_romanized_line(text, primary) {
            roles.push(LyricLayerRole::Romanization);
            has_roma = true;
        } else if !has_trans {
            roles.push(LyricLayerRole::Translation);
            has_trans = true;
        } else {
            roles.push(LyricLayerRole::Extra);
        }
    }
    roles
}

pub fn reorder_by_role_priority(
    texts: &[String],
    roles: &[LyricLayerRole],
) -> (Vec<String>, Vec<LyricLayerRole>) {
    let mut pairs: Vec<(usize, String, LyricLayerRole)> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let r = roles.get(i).copied().unwrap_or(LyricLayerRole::Extra);
            (i, t.clone(), r)
        })
        .collect();
    pairs.sort_by_key(|(idx, _, role)| (role.priority(), *idx));
    let out_texts = pairs.iter().map(|(_, t, _)| t.clone()).collect();
    let out_roles = pairs.iter().map(|(_, _, r)| *r).collect();
    (out_texts, out_roles)
}

pub fn shift_word_tags(text: &str, offset_ms: i64) -> String {
    if offset_ms == 0 {
        return text.to_string();
    }
    WORD_TS_RE
        .replace_all(text, |caps: &regex::Captures| {
            let ms = parse_timestamp_ms(&caps[1], &caps[2], caps.get(3).map(|m| m.as_str()))
                .unwrap_or(0);
            format_word_timestamp((ms + offset_ms).max(0))
        })
        .to_string()
}

pub fn parse_lyrics(raw: &str) -> LyricDocument {
    let normalized = raw
        .trim_start_matches('\u{FEFF}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let mut offset_ms: i64 = 0;
    let mut metadata: Vec<LrcMetadataTag> = Vec::new();
    let mut synced_groups: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    let mut plain_lines: Vec<String> = Vec::new();
    let mut any_synced = false;

    for raw_line in normalized.split('\n') {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Parse leading metadata tag if no timestamp starts this line
        if !LINE_TS_RE.is_match(trimmed) {
            if let Some(caps) = META_TAG_RE.captures(trimmed) {
                let key = caps[1].to_ascii_lowercase();
                let val = caps[2].trim().to_string();
                if key == "offset" {
                    if let Ok(parsed) = val.parse::<i64>() {
                        offset_ms = parsed;
                    }
                    continue;
                }
                if key == "length" {
                    continue;
                }
                if KNOWN_LRC_META_KEYS.contains(key.as_str()) {
                    metadata.push(LrcMetadataTag { key, value: val });
                    continue;
                }
            }
            plain_lines.push(trimmed.to_string());
            continue;
        }

        let mut rest = trimmed;
        let mut timestamps: Vec<i64> = Vec::new();
        while let Some(caps) = LINE_TS_RE.captures(rest) {
            if let Some(ms) = parse_timestamp_ms(&caps[1], &caps[2], caps.get(3).map(|m| m.as_str())) {
                timestamps.push(ms);
            }
            let end = caps.get(0).unwrap().end();
            rest = &rest[end..];
        }

        if timestamps.is_empty() {
            plain_lines.push(trimmed.to_string());
            continue;
        }

        any_synced = true;
        let text = rest.trim_end().to_string();
        for ts in timestamps {
            synced_groups.entry(ts).or_default().push(text.clone());
        }
    }

    if any_synced {
        let mut lines: Vec<LyricLine> = Vec::new();
        let mut any_word = false;
        for (ts, texts) in synced_groups {
            let shifted_ts = (ts + offset_ms).max(0);
            let shifted_texts: Vec<String> =
                texts.into_iter().map(|t| shift_word_tags(&t, offset_ms)).collect();
            if shifted_texts.iter().any(|t| has_word_timestamps(t)) {
                any_word = true;
            }
            let raw_roles = detect_line_roles(&shifted_texts);
            let (ordered_texts, ordered_roles) = reorder_by_role_priority(&shifted_texts, &raw_roles);
            lines.push(LyricLine {
                time_ms: Some(shifted_ts),
                texts: ordered_texts,
                roles: Some(ordered_roles),
                unconfirmed: None,
            });
        }
        return LyricDocument {
            lyric_type: if any_word { LyricType::Word } else { LyricType::Synced },
            lines,
            metadata,
            offset_applied_ms: offset_ms,
        };
    }

    if plain_lines.is_empty() {
        return LyricDocument {
            lyric_type: LyricType::Empty,
            lines: Vec::new(),
            metadata,
            offset_applied_ms: 0,
        };
    }

    let any_word_plain = plain_lines.iter().any(|l| has_word_timestamps(l));
    let lines = plain_lines
        .into_iter()
        .map(|l| LyricLine {
            time_ms: None,
            texts: vec![l],
            roles: Some(vec![LyricLayerRole::Primary]),
            unconfirmed: None,
        })
        .collect();

    LyricDocument {
        lyric_type: if any_word_plain { LyricType::Word } else { LyricType::Plain },
        lines,
        metadata,
        offset_applied_ms: 0,
    }
}

pub fn attach_line_roles(doc: &LyricDocument, matrix: &[Vec<LyricLayerRole>]) -> LyricDocument {
    let lines = doc
        .lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let mut roles = matrix
                .get(i)
                .cloned()
                .unwrap_or_else(|| line.roles.clone().unwrap_or_else(|| detect_line_roles(&line.texts)));
            while roles.len() < line.texts.len() {
                roles.push(LyricLayerRole::Extra);
            }
            roles.truncate(line.texts.len());
            let (ordered_texts, ordered_roles) = reorder_by_role_priority(&line.texts, &roles);
            LyricLine {
                time_ms: line.time_ms,
                texts: ordered_texts,
                roles: Some(ordered_roles),
                unconfirmed: line.unconfirmed,
            }
        })
        .collect();

    LyricDocument {
        lyric_type: doc.lyric_type,
        lines,
        metadata: doc.metadata.clone(),
        offset_applied_ms: doc.offset_applied_ms,
    }
}

pub fn extract_line_roles(doc: &LyricDocument) -> Vec<Vec<LyricLayerRole>> {
    doc.lines
        .iter()
        .map(|l| l.roles.clone().unwrap_or_else(|| detect_line_roles(&l.texts)))
        .collect()
}

pub fn serialize_lyrics(doc: &LyricDocument, keep_word_timestamps: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    for m in &doc.metadata {
        let key = m.key.trim().to_ascii_lowercase();
        let val = m.value.trim();
        if !key.is_empty() && !val.is_empty() && key != "offset" && key != "length" {
            out.push(format!("[{key}:{val}]"));
        }
    }

    for line in &doc.lines {
        let roles = line
            .roles
            .clone()
            .unwrap_or_else(|| detect_line_roles(&line.texts));
        let (ordered_texts, _) = reorder_by_role_priority(&line.texts, &roles);
        if ordered_texts.is_empty() {
            if let Some(ms) = line.time_ms {
                out.push(format_lrc_timestamp(ms));
            }
            continue;
        }
        for raw_t in ordered_texts {
            let t = if keep_word_timestamps {
                raw_t
            } else {
                strip_word_timestamps(&raw_t)
            };
            let cleaned = t.trim();
            match line.time_ms {
                Some(ms) => out.push(format!("{}{}", format_lrc_timestamp(ms), cleaned)),
                None => {
                    if !cleaned.is_empty() {
                        out.push(cleaned.to_string());
                    }
                }
            }
        }
    }
    out.join("\n")
}

pub fn extract_credit_notes(raw: &str) -> (String, Vec<String>) {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let all_lines: Vec<&str> = normalized.split('\n').collect();
    let mut credits: Vec<String> = Vec::new();
    let mut idx = 0usize;

    while idx < all_lines.len() && credits.len() < 8 {
        let line = all_lines[idx].trim();
        if line.is_empty() {
            idx += 1;
            continue;
        }
        let body = if let Some(caps) = LINE_TS_RE.captures(line) {
            line[caps.get(0).unwrap().end()..].trim()
        } else {
            if META_TAG_RE.is_match(line) {
                break;
            }
            line
        };
        let plain = strip_word_timestamps(body).trim().to_string();
        if CREDIT_NOTE_RE.is_match(&plain) {
            credits.push(plain);
            idx += 1;
        } else {
            break;
        }
    }

    if credits.is_empty() {
        return (raw.to_string(), Vec::new());
    }
    (all_lines[idx..].join("\n"), credits)
}
