use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use strsim::normalized_damerau_levenshtein;
use unicode_normalization::UnicodeNormalization;

use crate::types::{
    CandidateLayerColumn, LyricLayerRole, LyricType, ProviderAttribution, ProviderId,
    ProviderSearchCandidate, ProviderSearchQuery,
};

use super::parser::parse_lyrics;

static PARENS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\(\[\{（【][^\)\]\}）】]*[\)\]\}）】]").unwrap());
static FEAT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:feat\.?|ft\.?|featuring)\b.*$").unwrap());
static NON_ALNUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}\s]+").unwrap());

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
        id: draft.id,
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
        layers: draft.layers,
        duration_diff_sec: duration_diff,
        title_similarity: title_sim,
        artist_similarity: artist_sim,
        version_mismatch,
        part_number_mismatch: None,
        timestamp_sanity_issues: None,
        attribution: draft.attribution,
        source_url: draft.source_url,
        video_id: draft.video_id,
        credit_notes: draft.credit_notes,
    }
}

pub fn deduplicate_and_sort_candidates(
    candidates: Vec<ProviderSearchCandidate>,
    priority_map: &std::collections::HashMap<ProviderId, u32>,
) -> Vec<ProviderSearchCandidate> {
    let mut seen: std::collections::HashMap<String, ProviderSearchCandidate> =
        std::collections::HashMap::new();

    for cand in candidates {
        let key = if cand.raw_lyrics.trim().is_empty() && cand.layers.as_ref().is_none_or(|l| l.is_empty()) {
            format!("id:{}", cand.id)
        } else {
            let norm_lines: String = cand
                .document
                .lines
                .iter()
                .filter_map(|l| l.texts.first().map(|t| normalize_for_match(t)))
                .collect::<Vec<_>>()
                .join("|");
            format!("{}:{}", cand.lyric_type as u8, norm_lines)
        };

        if let Some(existing) = seen.get_mut(&key) {
            if !existing.sources.contains(&cand.provider) {
                existing.sources.push(cand.provider);
            }
            let cand_prio = priority_map.get(&cand.provider).copied().unwrap_or(999);
            let ex_prio = priority_map.get(&existing.provider).copied().unwrap_or(999);
            if cand.likely_match && !existing.likely_match
                || (cand.likely_match == existing.likely_match && cand_prio < ex_prio)
            {
                let sources = existing.sources.clone();
                *existing = cand;
                existing.sources = sources;
            }
        } else {
            seen.insert(key, cand);
        }
    }

    let mut out: Vec<ProviderSearchCandidate> = seen.into_values().collect();
    out.sort_by(|a, b| {
        b.likely_match
            .cmp(&a.likely_match)
            .then_with(|| (b.lyric_type as u8).cmp(&(a.lyric_type as u8)))
            .then_with(|| {
                let pa = priority_map.get(&a.provider).copied().unwrap_or(999);
                let pb = priority_map.get(&b.provider).copied().unwrap_or(999);
                pa.cmp(&pb)
            })
            .then_with(|| {
                b.title_similarity
                    .partial_cmp(&a.title_similarity)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    out
}
