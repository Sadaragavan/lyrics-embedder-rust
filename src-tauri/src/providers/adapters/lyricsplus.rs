use serde_json::Value;

use crate::lyrics::{
    assemble_multilayer_candidate, build_evaluated_candidate, format_lrc_timestamp,
    format_word_timestamp, EvaluatedCandidateDraft,
};
use crate::providers::http_client::{HttpError, ProviderHttpClient};
use crate::types::{
    LyricType, ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchQuery,
};

use super::{map_http_err, ProviderResult};

const LYRICSPLUS_MIRRORS: &[&str] = &[
    "https://lyricsplus.binimum.org",
    "https://lyricsplus.prjktla.my.id",
    "https://lyricsplus.atomix.one",
    "https://lyricsplus-seven.vercel.app",
];
const MIRROR_TIMEOUT_MS: u64 = 4_500;
const LYRICSPLUS_PATH: &str = "/v2/lyrics/get";
const USER_AGENT: &str = "LyricsEmbedder4/0.1.0";

fn mirror_bases() -> Vec<String> {
    if let Ok(raw) = std::env::var("LRC_EMBEDDER_TEST_LYRICSPLUS_URL") {
        let overrides: Vec<String> = raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_string())
            .collect();
        if !overrides.is_empty() {
            return overrides;
        }
    }
    LYRICSPLUS_MIRRORS.iter().map(|s| s.to_string()).collect()
}

fn build_url(
    base: &str,
    title: &str,
    artist: &str,
    album: Option<&str>,
    duration_sec: Option<f64>,
) -> String {
    let endpoint = if base.ends_with(LYRICSPLUS_PATH) {
        base.to_string()
    } else {
        format!("{base}{LYRICSPLUS_PATH}")
    };
    let mut url = format!(
        "{endpoint}?title={}&artist={}&source=apple,lyricsplus,musixmatch,spotify,musixmatch-word",
        urlencoding::encode(title),
        urlencoding::encode(artist)
    );
    if let Some(al) = album {
        url.push_str(&format!("&album={}", urlencoding::encode(al)));
    }
    if let Some(d) = duration_sec.filter(|d| *d > 0.0) {
        url.push_str(&format!("&duration={}", d.round() as i64));
    }
    url
}

fn parse_total_duration(val: &Value) -> Option<f64> {
    match val {
        Value::Number(n) => n.as_f64().map(|v| if v > 1000.0 { v / 1000.0 } else { v }),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            if let Ok(v) = trimmed.parse::<f64>() {
                return Some(if v > 1000.0 { v / 1000.0 } else { v });
            }
            let parts: Vec<f64> = trimmed
                .split(':')
                .filter_map(|p| p.trim().parse::<f64>().ok())
                .collect();
            match parts.as_slice() {
                [m, s] => Some(m * 60.0 + s),
                [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Returns the romanization for a line, preferring word-timed syllables when present. The Latin
/// echo check runs on the untimed text so timestamp tags cannot hide a duplicate.
fn transliteration_text(item: &Value, original: &str) -> Option<String> {
    let tr = &item["transliteration"];
    let syllables = tr["syllabus"].as_array().filter(|a| !a.is_empty());

    let (plain, rendered) = if let Some(syllables) = syllables {
        let mut plain = String::new();
        let mut rendered = String::new();
        for sy in syllables {
            let txt = sy["text"].as_str().unwrap_or("");
            plain.push_str(txt);
            if let Some(ms) = sy["time"].as_i64() {
                rendered.push_str(&format_word_timestamp(ms));
            }
            rendered.push_str(txt);
        }
        (plain, rendered)
    } else {
        let text = tr
            .as_str()
            .or_else(|| tr["text"].as_str())
            .unwrap_or("")
            .to_string();
        (text.clone(), text)
    };

    let plain = plain.trim();
    if plain.is_empty() || plain.eq_ignore_ascii_case(original.trim()) {
        return None;
    }
    Some(rendered.trim().to_string())
}

fn build_candidate(
    val: &Value,
    query: &ProviderSearchQuery,
    title: &str,
    duration_tolerance_sec: f64,
) -> ProviderResult {
    let Some(lines_arr) = val["lyrics"].as_array() else {
        return Ok((Vec::new(), false));
    };

    let mut primary_lines = Vec::new();
    let mut roma_lines = Vec::new();
    let mut has_words = false;

    for item in lines_arr {
        let time_ms = item["time"].as_i64().unwrap_or(0).max(0);
        let prefix = format_lrc_timestamp(time_ms);
        let plain_text = item["text"].as_str().unwrap_or("").to_string();
        let text_body = if let Some(syllables) = item["syllabus"].as_array().filter(|a| !a.is_empty())
        {
            has_words = true;
            syllables
                .iter()
                .map(|sy| {
                    let s_txt = sy["text"].as_str().unwrap_or("");
                    if let Some(t) = sy["time"].as_i64() {
                        format!("{}{}", format_word_timestamp(t), s_txt)
                    } else {
                        s_txt.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("")
        } else {
            plain_text.clone()
        };
        primary_lines.push(format!("{prefix}{}", text_body.trim_end()));

        if let Some(tr) = transliteration_text(item, &plain_text) {
            roma_lines.push(format!("{prefix}{tr}"));
        }
    }

    let primary_raw = primary_lines.join("\n");
    if primary_raw.trim().is_empty() {
        return Ok((Vec::new(), false));
    }
    let roma_raw = if roma_lines.is_empty() {
        None
    } else {
        Some(roma_lines.join("\n"))
    };
    let assembled = assemble_multilayer_candidate(&primary_raw, None, roma_raw.as_deref());

    let cand = build_evaluated_candidate(
        EvaluatedCandidateDraft {
            id: format!("lyricsplus:{title}:{}", query.artist.trim()),
            provider: ProviderId::Lyricsplus,
            title: val["metadata"]["title"]
                .as_str()
                .unwrap_or(&query.title)
                .to_string(),
            artist: val["metadata"]["artist"]
                .as_str()
                .unwrap_or(&query.artist)
                .to_string(),
            album: query.album.clone().unwrap_or_default(),
            duration_sec: parse_total_duration(&val["metadata"]["totalDuration"])
                .or(query.duration_sec),
            raw_lyrics: assembled.raw_lyrics,
            layers: Some(assembled.layers),
            attribution: Some(ProviderAttribution {
                display_name: "LyricsPlus".to_string(),
                url: None,
            }),
            source_url: None,
            video_id: None,
            credit_notes: None,
            explicit_lyric_type: Some(if has_words {
                LyricType::Word
            } else {
                LyricType::Synced
            }),
            override_check_reasons: Vec::new(),
            force_likely_match: None,
        },
        query,
        duration_tolerance_sec,
    );

    Ok((vec![cand], false))
}

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    http: &ProviderHttpClient,
) -> ProviderResult {
    let title = query.query_text.as_deref().unwrap_or(&query.title).trim();
    if title.is_empty() {
        return Ok((Vec::new(), false));
    }
    let artist = query.artist_text.as_deref().unwrap_or(&query.artist).trim();
    let album = query
        .album
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let headers = [("User-Agent", USER_AGENT)];

    let mut last_error: Option<HttpError> = None;
    let mut rate_limited = false;

    for base in mirror_bases() {
        let url = build_url(&base, title, artist, album, query.duration_sec);
        let resp = match http.get_bytes(&url, &headers, MIRROR_TIMEOUT_MS).await {
            Ok(resp) => resp,
            Err(err) => {
                last_error = Some(err);
                continue;
            }
        };

        if resp.status == 429 {
            rate_limited = true;
            continue;
        }
        if resp.status >= 500 {
            last_error = Some(HttpError::status(resp.status));
            continue;
        }

        let parsed = resp.json_value();

        if resp.status == 404 {
            match parsed {
                Ok(_) => {
                    if album.is_none() {
                        return Ok((Vec::new(), false));
                    }
                    let retry_url = build_url(&base, title, artist, None, query.duration_sec);
                    let retry_resp = http
                        .get_bytes(&retry_url, &headers, MIRROR_TIMEOUT_MS)
                        .await
                        .map_err(map_http_err)?;
                    if retry_resp.status == 404 {
                        return Ok((Vec::new(), false));
                    }
                    if !(200..300).contains(&retry_resp.status) {
                        return Err(map_http_err(HttpError::status(retry_resp.status)));
                    }
                    let val = retry_resp.json_value().map_err(map_http_err)?;
                    return build_candidate(&val, query, title, duration_tolerance_sec);
                }
                // An HTML 404 is a proxy or parking page, not an answer from the API.
                Err(_) => {
                    last_error = Some(HttpError::status(404));
                    continue;
                }
            }
        }

        match parsed {
            Ok(val) if (200..300).contains(&resp.status) => {
                return build_candidate(&val, query, title, duration_tolerance_sec)
            }
            Ok(_) => return Err(map_http_err(HttpError::status(resp.status))),
            Err(err) => {
                last_error = Some(if (200..300).contains(&resp.status) {
                    err
                } else {
                    HttpError::status(resp.status)
                });
                continue;
            }
        }
    }

    if rate_limited {
        return Err((
            ProviderErrorCode::RateLimited,
            "LyricsPlus mirrors are rate limited (HTTP 429).".to_string(),
        ));
    }
    if let Some(err) = last_error {
        return Err(map_http_err(err));
    }
    Ok((Vec::new(), false))
}
