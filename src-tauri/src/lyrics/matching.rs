use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use strsim::normalized_damerau_levenshtein;
use unicode_normalization::UnicodeNormalization;

use crate::types::{
    CandidateLayerColumn, LyricDocument, LyricLayerRole, LyricType, ProviderAttribution,
    ProviderId, ProviderSearchCandidate, ProviderSearchQuery,
};

use super::parser::parse_lyrics;

static PARENS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\(\[\{（【][^\)\]\}）】]*[\)\]\}）】]").unwrap());
static FEAT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:feat\.?|ft\.?|featuring)\b.*$").unwrap());
static NON_ALNUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}\s]+").unwrap());

// Roman numerals are limited to I/V/X so words such as "Mix" never read as a part number.
static PART_NUMBER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\b(?:part|pt|volume|vol|version|ver)(?:\.\s*|\s+)([ivx]+|\d+)\b|\b(?:part|pt|vol)(\d+)\b|#\s*(\d+)\b)",
    )
    .unwrap()
});

static VERSION_MARKERS: &[(&str, &str)] = &[
    ("live", "live"),
    ("acoustic", "acoustic"),
    ("remix", "remix"),
    ("instrumental", "instrumental"),
    ("karaoke", "karaoke"),
    ("sped up", "sped up"),
    ("slowed", "slowed"),
    ("radio edit", "radio edit"),
    ("demo", "demo"),
    ("remaster", "remaster"),
    ("unplugged", "unplugged"),
    ("tv size", "tv size"),
];

pub fn normalize_for_match(input: &str) -> String {
    let stripped: String = input
        .nfkd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect();
    let lower = stripped.to_lowercase();
    let cleaned = NON_ALNUM_RE.replace_all(&lower, " ");
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn clean_search_title(title: &str) -> String {
    let no_feat = FEAT_RE.replace(title, "");
    let no_parens = PARENS_RE.replace_all(&no_feat, " ");
    no_parens.split_whitespace().collect::<Vec<_>>().join(" ").trim().to_string()
}

pub fn split_artist_credits(artist: &str) -> Vec<String> {
    artist
        .split(&[',', ';', '/', '&'][..])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn similarity_score(a: &str, b: &str) -> f64 {
    let na = normalize_for_match(a);
    let nb = normalize_for_match(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    normalized_damerau_levenshtein(&na, &nb)
}

fn extract_version_tags(text: &str) -> HashSet<&'static str> {
    let norm = format!(" {} ", normalize_for_match(text));
    let mut tags = HashSet::new();
    for (needle, tag) in VERSION_MARKERS {
        if norm.contains(&format!(" {needle} ")) {
            tags.insert(*tag);
        }
    }
    tags
}

fn roman_value(token: &str) -> Option<u32> {
    let mut total = 0i64;
    let mut previous = 0i64;
    for c in token.chars().rev() {
        let value = match c.to_ascii_lowercase() {
            'i' => 1,
            'v' => 5,
            'x' => 10,
            _ => return None,
        };
        if value < previous {
            total -= value;
        } else {
            total += value;
            previous = value;
        }
    }
    u32::try_from(total).ok().filter(|v| *v > 0)
}

/// Part / volume / version numbers in arabic or roman form (`Part 2`, `Pt. II`, `Vol.3`, `#4`).
pub fn extract_part_numbers(text: &str) -> BTreeSet<u32> {
    PART_NUMBER_RE
        .captures_iter(text)
        .filter_map(|caps| {
            let token = caps.iter().skip(1).flatten().next()?.as_str();
            token.parse::<u32>().ok().or_else(|| roman_value(token))
        })
        .collect()
}

/// Flags a mismatch only when both sides name part numbers and none of them agree.
pub fn detect_part_number_mismatch(query_text: &str, candidate_text: &str) -> Option<String> {
    let wanted = extract_part_numbers(query_text);
    let found = extract_part_numbers(candidate_text);
    if wanted.is_empty() || found.is_empty() || !wanted.is_disjoint(&found) {
        return None;
    }
    let join = |set: &BTreeSet<u32>| set.iter().map(u32::to_string).collect::<Vec<_>>().join("/");
    Some(format!("part {} vs {}", join(&found), join(&wanted)))
}

/// Sanity checks for timed lyrics: stamps outside the track, or every line sharing one stamp.
pub fn check_timestamp_sanity(
    doc: &LyricDocument,
    track_duration_sec: Option<f64>,
) -> Option<Vec<String>> {
    if !matches!(doc.lyric_type, LyricType::Synced | LyricType::Word) {
        return None;
    }
    let times: Vec<i64> = doc.lines.iter().filter_map(|l| l.time_ms).collect();
    let limit_ms = track_duration_sec
        .filter(|d| *d > 0.0)
        .map(|d| (d + 5.0) * 1000.0);

    let mut issues = Vec::new();
    if times
        .iter()
        .any(|&t| t < 0 || limit_ms.is_some_and(|limit| t as f64 > limit))
    {
        issues.push("Timestamps fall outside the track".to_string());
    }
    if times.len() > 1 && times.iter().all(|&t| t == times[0]) {
        issues.push("All timestamps are identical".to_string());
    }
    (!issues.is_empty()).then_some(issues)
}

pub struct EvaluatedCandidateDraft {
    pub id: String,
    pub provider: ProviderId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: Option<f64>,
    pub raw_lyrics: String,
    pub layers: Option<Vec<CandidateLayerColumn>>,
    pub attribution: Option<ProviderAttribution>,
    pub source_url: Option<String>,
    pub video_id: Option<String>,
    pub credit_notes: Option<Vec<String>>,
    pub explicit_lyric_type: Option<LyricType>,
    pub override_check_reasons: Vec<String>,
    pub force_likely_match: Option<bool>,
}

pub fn build_evaluated_candidate(
    draft: EvaluatedCandidateDraft,
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
) -> ProviderSearchCandidate {
    let doc = parse_lyrics(&draft.raw_lyrics);
    let lyric_type = draft.explicit_lyric_type.unwrap_or(doc.lyric_type);

    let title_sim = similarity_score(&draft.title, &query.title);
    let artist_sim = similarity_score(&draft.artist, &query.artist);
    let duration_diff = match (draft.duration_sec, query.duration_sec) {
        (Some(d), Some(qd)) if qd > 0.0 => Some((d - qd).abs()),
        _ => None,
    };

    let q_tags = extract_version_tags(&query.title);
    let c_tags = extract_version_tags(&draft.title);
    let version_mismatch = c_tags
        .difference(&q_tags)
        .next()
        .map(|s| (*s).to_string())
        .or_else(|| q_tags.difference(&c_tags).next().map(|s| (*s).to_string()));

    let mut check_reasons = draft.override_check_reasons;
    if let Some(diff) = duration_diff {
        if diff > duration_tolerance_sec {
            check_reasons.push(format!("Duration differs by {:.0}s", diff));
        }
    }
    if title_sim < 0.6 && !query.title.trim().is_empty() && !draft.title.trim().is_empty() {
        check_reasons.push("Title mismatch".to_string());
    }
    if artist_sim < 0.5 && !query.artist.trim().is_empty() && !draft.artist.trim().is_empty() {
        check_reasons.push("Artist mismatch".to_string());
    }
    if let Some(vm) = &version_mismatch {
        check_reasons.push(format!("Version tag mismatch ({vm})"));
    }
    let part_number_mismatch = detect_part_number_mismatch(
        &format!("{} {}", query.title, query.album.as_deref().unwrap_or("")),
        &format!("{} {}", draft.title, draft.album),
    );
    if let Some(mismatch) = &part_number_mismatch {
        check_reasons.push(format!("Part number mismatch ({mismatch})"));
    }
    let timestamp_sanity_issues = check_timestamp_sanity(&doc, query.duration_sec);
    if let Some(issues) = &timestamp_sanity_issues {
        check_reasons.extend(issues.iter().cloned());
    }

    let mut has_translation = false;
    let mut has_romanization = false;
    for line in &doc.lines {
        if let Some(roles) = &line.roles {
            if roles.contains(&LyricLayerRole::Translation) {
                has_translation = true;
            }
            if roles.contains(&LyricLayerRole::Romanization) {
                has_romanization = true;
            }
        }
    }

    let likely_match = draft
        .force_likely_match
        .unwrap_or(check_reasons.is_empty());

    ProviderSearchCandidate {
        id: draft.id.clone(),
        provider: draft.provider,
        title: draft.title,
        artist: draft.artist,
        album: draft.album,
        duration_sec: draft.duration_sec,
        lyric_type,
        raw_lyrics: draft.raw_lyrics,
        document: doc,
        has_translation,
        has_romanization,
        instrumental: false,
        likely_match,
        check_reasons,
        sources: vec![draft.provider],
        merged_ids: vec![draft.id],
        layers: draft.layers,
        duration_diff_sec: duration_diff,
        title_similarity: title_sim,
        artist_similarity: artist_sim,
        version_mismatch,
        part_number_mismatch,
        timestamp_sanity_issues,
        attribution: draft.attribution,
        source_url: draft.source_url,
        video_id: draft.video_id,
        credit_notes: draft.credit_notes,
    }
}

/// 0 = within a second of the track, 1 = further off, 2 = unknown.
fn duration_bucket(candidate: &ProviderSearchCandidate) -> u8 {
    match candidate.duration_diff_sec {
        Some(diff) if diff <= 1.0 => 0,
        Some(_) => 1,
        None => 2,
    }
}

/// Priority-list position of each source and lyric format; lower is better.
pub type PriorityRanks = std::collections::HashMap<(ProviderId, LyricType), u32>;

/// A combination that is not listed ranks with the last row of its format.
fn priority_rank(ranks: &PriorityRanks, candidate: &ProviderSearchCandidate) -> u32 {
    let format = candidate.lyric_type;
    ranks
        .get(&(candidate.provider, format))
        .copied()
        .or_else(|| {
            ranks
                .iter()
                .filter(|((_, f), _)| *f == format)
                .map(|(_, rank)| *rank)
                .max()
        })
        .unwrap_or(10_000 + (LyricType::Word as u32 - format as u32))
}

/// Results count as the same only when their words, timing and extra layers all match, so
/// a version with different timing or an added translation stays visible on its own.
fn duplicate_key(cand: &ProviderSearchCandidate) -> String {
    let layers = cand.layers.as_deref().unwrap_or_default();
    if cand.raw_lyrics.trim().is_empty() && layers.is_empty() {
        return format!("id:{}", cand.id);
    }
    let collapse = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut key = format!("{}", cand.lyric_type as u8);
    for line in &cand.document.lines {
        key.push('\n');
        if let Some(ms) = line.time_ms {
            key.push_str(&(ms / 10).to_string());
        }
        for text in &line.texts {
            key.push('\t');
            key.push_str(&collapse(text));
        }
    }
    for column in layers {
        key.push('\u{1f}');
        key.push_str(&collapse(&column.raw_lyrics));
    }
    key
}

pub fn deduplicate_and_sort_candidates(
    candidates: Vec<ProviderSearchCandidate>,
    ranks: &PriorityRanks,
) -> Vec<ProviderSearchCandidate> {
    let mut seen: std::collections::HashMap<String, ProviderSearchCandidate> =
        std::collections::HashMap::new();

    for cand in candidates {
        let key = duplicate_key(&cand);

        if let Some(existing) = seen.get_mut(&key) {
            if !existing.sources.contains(&cand.provider) {
                existing.sources.push(cand.provider);
            }
            for id in &cand.merged_ids {
                if !existing.merged_ids.contains(id) {
                    existing.merged_ids.push(id.clone());
                }
            }
            let cand_prio = priority_rank(ranks, &cand);
            let ex_prio = priority_rank(ranks, existing);
            if cand.likely_match && !existing.likely_match
                || (cand.likely_match == existing.likely_match && cand_prio < ex_prio)
            {
                let sources = std::mem::take(&mut existing.sources);
                let merged_ids = std::mem::take(&mut existing.merged_ids);
                *existing = cand;
                existing.sources = sources;
                existing.merged_ids = merged_ids;
            }
        } else {
            seen.insert(key, cand);
        }
    }

    let mut out: Vec<ProviderSearchCandidate> = seen.into_values().collect();
    out.sort_by(|a, b| {
        b.likely_match
            .cmp(&a.likely_match)
            .then_with(|| priority_rank(ranks, a).cmp(&priority_rank(ranks, b)))
            .then_with(|| duration_bucket(a).cmp(&duration_bucket(b)))
            .then_with(|| {
                let da = a.duration_diff_sec.unwrap_or(f64::MAX);
                let db = b.duration_diff_sec.unwrap_or(f64::MAX);
                da.total_cmp(&db)
            })
            .then_with(|| b.title_similarity.total_cmp(&a.title_similarity))
            .then_with(|| b.artist_similarity.total_cmp(&a.artist_similarity))
    });
    out
}
