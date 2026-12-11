use crate::lyrics::{
    assemble_multilayer_candidate, build_evaluated_candidate, format_lrc_timestamp,
    parse_ttml_to_lrc, EvaluatedCandidateDraft,
};
use crate::providers::http_client::{HttpResponseData, ProviderHttpClient};
use crate::types::{ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchQuery};

use super::{map_http_err, ProviderResult};

const UNISON_PRIMARY_URL: &str = "https://unison.betterlyrics.org/lyrics";
const UNISON_FALLBACK_URL: &str = "https://unison.boidu.dev/lyrics";

fn build_unison_request_url(base_url: &str, query: &ProviderSearchQuery) -> Option<String> {
    if let Some(vid) = query
        .youtube_video_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(format!("{base_url}?v={}", urlencoding::encode(vid)));
    }
    let title = query.query_text.as_deref().unwrap_or(&query.title).trim();
    if title.is_empty() {
        return None;
    }
    let mut url = format!(
        "{base_url}?song={}&artist={}",
        urlencoding::encode(title),
        urlencoding::encode(query.artist.trim())
    );
    if let Some(d) = query.duration_sec.filter(|d| *d > 0.0) {
        url.push_str(&format!("&duration={}", d.round() as i64));
    }
    Some(url)
}

async fn fetch_unison_with_fallback(
    query: &ProviderSearchQuery,
    primary_base: &str,
    fallback_base: &str,
    http: &ProviderHttpClient,
) -> Result<HttpResponseData, (ProviderErrorCode, String)> {
    let Some(primary_url) = build_unison_request_url(primary_base, query) else {
        return Err((ProviderErrorCode::ParseError, "Missing search query".into()));
    };
    let headers = [("User-Agent", "LyricsEmbedder4/0.1.0")];

    match http.get_bytes(&primary_url, &headers, 8_000).await {
        Ok(resp)
            if resp.status == 404
                || resp.status == 429
                || resp.status == 503
                || (200..300).contains(&resp.status) =>
        {
            Ok(resp)
        }
        Ok(resp) if !fallback_base.is_empty() && fallback_base != primary_base => {
            if let Some(fallback_url) = build_unison_request_url(fallback_base, query) {
                http.get_bytes(&fallback_url, &headers, 8_000)
                    .await
                    .map_err(map_http_err)
            } else {
                Ok(resp)
            }
        }
        Ok(resp) => Ok(resp),
        Err(err) if !fallback_base.is_empty() && fallback_base != primary_base => {
            if let Some(fallback_url) = build_unison_request_url(fallback_base, query) {
                http.get_bytes(&fallback_url, &headers, 8_000)
                    .await
                    .map_err(map_http_err)
            } else {
                Err(map_http_err(err))
            }
        }
        Err(err) => Err(map_http_err(err)),
    }
}

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    http: &ProviderHttpClient,
) -> ProviderResult {
    search_with_endpoints(
        query,
        duration_tolerance_sec,
        UNISON_PRIMARY_URL,
        UNISON_FALLBACK_URL,
        http,
    )
    .await
}

pub async fn search_with_endpoints(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    primary_base: &str,
    fallback_base: &str,
    http: &ProviderHttpClient,
) -> ProviderResult {
    if build_unison_request_url(primary_base, query).is_none() {
        return Ok((Vec::new(), false));
    }

    let resp = fetch_unison_with_fallback(query, primary_base, fallback_base, http).await?;

    if resp.status == 404 {
        return Ok((Vec::new(), false));
    }
    if resp.status == 429 {
        let msg = match resp.retry_after_sec {
            Some(sec) => format!("Unison rate limited (Retry-After: {sec}s)."),
            None => "Unison rate limited (HTTP 429).".to_string(),
        };
        return Err((ProviderErrorCode::RateLimited, msg));
    }
    if resp.status == 503 {
        let body_text = resp.text_utf8();
        let is_pending = body_text.contains("LOOKUP_PENDING")
            || serde_json::from_str::<serde_json::Value>(&body_text)
                .ok()
                .and_then(|v| {
                    v["code"]
                        .as_str()
                        .or_else(|| v["error"].as_str())
                        .map(|s| s.eq_ignore_ascii_case("LOOKUP_PENDING"))
                })
                .unwrap_or(false);
        if is_pending {
            let msg = match resp.retry_after_sec {
                Some(sec) => format!("Unison LOOKUP_PENDING; retry after {sec}s."),
                None => "Unison LOOKUP_PENDING; try retrying shortly.".to_string(),
            };
            return Err((ProviderErrorCode::RateLimited, msg));
        }
        return Err((
            ProviderErrorCode::Network,
            "Unison temporarily unavailable (HTTP 503).".to_string(),
        ));
    }
    if !(200..300).contains(&resp.status) {
        return Err((
            ProviderErrorCode::Network,
            format!("Unison HTTP status {}", resp.status),
        ));
    }

    let val = resp.json_value().map_err(map_http_err)?;

    let primary_raw = if let Some(data_lyrics) = val["data"]["lyrics"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
    {
        let fmt = val["data"]["format"].as_str().unwrap_or("");
        if fmt.eq_ignore_ascii_case("ttml") || data_lyrics.trim_start().starts_with('<') {
            parse_ttml_to_lrc(data_lyrics)
        } else {
            data_lyrics.to_string()
        }
    } else if let Some(ttml) = val["ttml"].as_str().filter(|s| !s.trim().is_empty()) {
        parse_ttml_to_lrc(ttml)
    } else if let Some(lrc) = val["lrc"].as_str().filter(|s| !s.trim().is_empty()) {
        lrc.to_string()
    } else if let Some(arr) = val["lines"].as_array() {
        arr.iter()
            .filter_map(|item| {
                let text = item["text"].as_str()?.trim();
                let ms = item["timeMs"]
                    .as_i64()
                    .or_else(|| item["startTimeMs"].as_i64())
                    .unwrap_or(0);
                Some(format!("{}{}", format_lrc_timestamp(ms), text))
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        String::new()
    };

    if primary_raw.trim().is_empty() {
        return Ok((Vec::new(), false));
    }

    let trans = val["translation"].as_str().map(str::to_string);
    let roma = val["romanization"].as_str().map(str::to_string);
    let assembled = assemble_multilayer_candidate(&primary_raw, trans.as_deref(), roma.as_deref());

    let cand = build_evaluated_candidate(
        EvaluatedCandidateDraft {
            id: format!("unison:{}:{}", query.title, query.artist),
            provider: ProviderId::Unison,
            title: query.title.clone(),
            artist: query.artist.clone(),
            album: query.album.clone().unwrap_or_default(),
            duration_sec: query.duration_sec,
            raw_lyrics: assembled.raw_lyrics,
            layers: Some(assembled.layers),
            attribution: Some(ProviderAttribution {
                display_name: "Unison".to_string(),
                url: None,
            }),
            source_url: None,
            video_id: query.youtube_video_id.clone(),
            credit_notes: None,
            explicit_lyric_type: None,
            override_check_reasons: Vec::new(),
            force_likely_match: None,
        },
        query,
        duration_tolerance_sec,
    );

    Ok((vec![cand], false))
}
