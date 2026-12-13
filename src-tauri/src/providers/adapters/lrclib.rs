use serde::Deserialize;

use crate::lyrics::{
    build_evaluated_candidate, clean_search_title, deduplicate_and_sort_candidates,
    split_artist_credits, EvaluatedCandidateDraft,
};
use crate::providers::http_client::ProviderHttpClient;
use crate::types::{
    LyricType, ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchCandidate,
    ProviderSearchQuery,
};

use super::{map_http_err, ProviderResult};

const DEFAULT_LRCLIB_BASE_URL: &str = "https://lrclib.net/api";
const LRCLIB_USER_AGENT: &str = "LyricsEmbedder4/0.1.0";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibRecord {
    id: Option<serde_json::Value>,
    track_name: Option<String>,
    name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    instrumental: Option<bool>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

fn get_base_url() -> String {
    std::env::var("LRC_EMBEDDER_TEST_LRCLIB_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_LRCLIB_BASE_URL.to_string())
        .trim_end_matches('/')
        .to_string()
}

fn to_candidate(
    rec: LrclibRecord,
    query: &ProviderSearchQuery,
    tol: f64,
) -> Option<ProviderSearchCandidate> {
    if rec.instrumental == Some(true) {
        return None;
    }
    let raw = rec
        .synced_lyrics
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            rec.plain_lyrics
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })?
        .to_string();

    let title = rec.track_name.or(rec.name).unwrap_or_default().trim().to_string();
    let artist = rec.artist_name.unwrap_or_default().trim().to_string();
    let album = rec.album_name.unwrap_or_default().trim().to_string();
    let dur = rec.duration.filter(|d| d.is_finite() && *d > 0.0);
    let id_str = rec
        .id
        .as_ref()
        .map(|v| v.to_string().trim_matches('"').to_string())
        .unwrap_or_else(|| format!("{title}-{artist}"));

    Some(build_evaluated_candidate(
        EvaluatedCandidateDraft {
            id: format!("lrclib:{id_str}"),
            provider: ProviderId::Lrclib,
            title,
            artist,
            album,
            duration_sec: dur,
            raw_lyrics: raw,
            layers: None,
            attribution: Some(ProviderAttribution {
                display_name: "LRCLIB".to_string(),
                url: Some("https://lrclib.net".to_string()),
            }),
            source_url: rec
                .id
                .map(|v| format!("https://lrclib.net/api/get/{}", v.to_string().trim_matches('"'))),
            video_id: None,
            credit_notes: None,
            explicit_lyric_type: None,
            override_check_reasons: Vec::new(),
            force_likely_match: None,
        },
        query,
        tol,
    ))
}

async fn fetch_search(url: &str, http: &ProviderHttpClient) -> Result<(Vec<LrclibRecord>, bool), (ProviderErrorCode, String)> {
    let resp = http
        .get_bytes(url, &[("User-Agent", LRCLIB_USER_AGENT)], 8_000)
        .await
        .map_err(map_http_err)?;
    if resp.status == 404 {
        return Ok((Vec::new(), false));
    }
    if !(200..300).contains(&resp.status) {
        return Err((
            ProviderErrorCode::Network,
            format!("LRCLIB HTTP status {}", resp.status),
        ));
    }
    let val: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|e| {
        (
            ProviderErrorCode::ParseError,
            format!("Invalid LRCLIB JSON: {e}"),
        )
    })?;
    if val.is_array() {
        let recs: Vec<LrclibRecord> = serde_json::from_value(val).unwrap_or_default();
        let inst = recs.iter().any(|r| r.instrumental == Some(true));
        Ok((recs, inst))
    } else if val.is_object() {
        let rec: LrclibRecord = serde_json::from_value(val).map_err(|e| {
            (
                ProviderErrorCode::ParseError,
                format!("Invalid LRCLIB object: {e}"),
            )
        })?;
        let inst = rec.instrumental == Some(true);
        Ok((vec![rec], inst))
    } else {
        Ok((Vec::new(), false))
    }
}

fn has_good_synced(candidates: &[ProviderSearchCandidate]) -> bool {
    candidates
        .iter()
        .any(|c| c.likely_match && matches!(c.lyric_type, LyricType::Synced | LyricType::Word))
}

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    http: &ProviderHttpClient,
) -> ProviderResult {
    let base = get_base_url();
    let title = query.query_text.as_deref().unwrap_or(&query.title).trim();
    let artist = query.artist_text.as_deref().unwrap_or(&query.artist).trim();
    if title.is_empty() {
        return Ok((Vec::new(), false));
    }

    let mut candidates = Vec::new();
    let mut instrumental = false;

    // 1. Exact /api/get if title, artist, and duration present
    if !artist.is_empty() {
        if let Some(dur) = query.duration_sec.filter(|d| *d > 0.0) {
            let mut get_url = format!(
                "{base}/get?track_name={}&artist_name={}&duration={}",
                urlencoding::encode(title),
                urlencoding::encode(artist),
                dur.round() as i64
            );
            if let Some(al) = query.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                get_url.push_str(&format!("&album_name={}", urlencoding::encode(al)));
            }
            if let Ok((recs, inst)) = fetch_search(&get_url, http).await {
                instrumental |= inst;
                for r in recs {
                    if let Some(c) = to_candidate(r, query, duration_tolerance_sec) {
                        candidates.push(c);
                    }
                }
            }
        }
    }

    // 2. Fielded search
    if !has_good_synced(&candidates) && !artist.is_empty() {
        let mut s_url = format!(
            "{base}/search?track_name={}&artist_name={}",
            urlencoding::encode(title),
            urlencoding::encode(artist)
        );
        if let Some(al) = query.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            s_url.push_str(&format!("&album_name={}", urlencoding::encode(al)));
        }
        let (recs, inst) = fetch_search(&s_url, http).await?;
        instrumental |= inst;
        for r in recs {
            if let Some(c) = to_candidate(r, query, duration_tolerance_sec) {
                candidates.push(c);
            }
        }
    }

    // 3. Cleaned title + primary artist credit fallback
    if !has_good_synced(&candidates) {
        let cleaned_t = clean_search_title(title);
        let first_artist = split_artist_credits(artist)
            .into_iter()
            .next()
            .unwrap_or_default();
        let q_str = if first_artist.is_empty() {
            cleaned_t
        } else {
            format!("{cleaned_t} {first_artist}")
        };
        let q_url = format!("{base}/search?q={}", urlencoding::encode(q_str.trim()));
        let (recs, inst) = fetch_search(&q_url, http).await?;
        instrumental |= inst;
        for r in recs {
            if let Some(c) = to_candidate(r, query, duration_tolerance_sec) {
                candidates.push(c);
            }
        }
    }

    let mut pmap = std::collections::HashMap::new();
    pmap.insert(ProviderId::Lrclib, 1);
    let deduped = deduplicate_and_sort_candidates(candidates, &pmap);
    let any_lyrics = !deduped.is_empty();
    Ok((deduped, instrumental && !any_lyrics))
}
