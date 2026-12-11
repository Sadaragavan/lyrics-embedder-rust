use crate::logging;
use crate::lyrics::{
    build_evaluated_candidate, parse_ttml_to_lrc, EvaluatedCandidateDraft,
};
use crate::persistence::settings_store::{validate_boidu_base_url, DEFAULT_BOIDU_BASE_URL};
use crate::persistence::ResolvedSecrets;
use crate::providers::http_client::ProviderHttpClient;
use crate::types::{ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchQuery};

use super::{map_http_err, ProviderResult};

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    boidu_base_url: Option<&str>,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> ProviderResult {
    let title = query.query_text.as_deref().unwrap_or(&query.title).trim();
    if title.is_empty() {
        return Ok((Vec::new(), false));
    }

    let base = boidu_base_url
        .and_then(validate_boidu_base_url)
        .unwrap_or_else(|| DEFAULT_BOIDU_BASE_URL.to_string());
    let endpoint = format!("{base}/getLyrics");

    let mut url = format!(
        "{endpoint}?s={}&a={}",
        urlencoding::encode(title),
        urlencoding::encode(query.artist.trim())
    );
    if let Some(dur) = query.duration_sec.filter(|d| *d > 0.0) {
        url.push_str(&format!("&d={}", dur.round() as i64));
    }
    let with_album = if let Some(al) = query.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        format!("{url}&al={}", urlencoding::encode(al))
    } else {
        url.clone()
    };

    let api_key = secrets
        .boidu_api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty());

    let mut headers: Vec<(&str, &str)> = vec![("User-Agent", "LyricsEmbedder4/0.1.0")];
    if let Some(k) = api_key {
        headers.push(("X-API-Key", k));
    }

    let mut resp = http
        .get_bytes(&with_album, &headers, 8_000)
        .await
        .map_err(map_http_err)?;

    if (resp.status == 401 || resp.status == 403 || resp.status == 404) && with_album != url {
        resp = http
            .get_bytes(&url, &headers, 8_000)
            .await
            .map_err(map_http_err)?;
    }

    if resp.status == 404 {
        return Ok((Vec::new(), false));
    }
    if resp.status == 401 || resp.status == 403 {
        if api_key.is_some() {
            return Err((
                ProviderErrorCode::AuthRequired,
                "Boidu rejected the configured X-API-Key.".to_string(),
            ));
        }
        logging::info(
            "boidu",
            "Boidu keyless request returned 401/403 (track uncached on hosted server); treating as cache miss",
        );
        return Ok((Vec::new(), false));
    }
    if resp.status == 429 {
        let msg = match resp.retry_after_sec {
            Some(sec) => format!("Boidu rate limited (Retry-After: {sec}s)."),
            None => "Boidu rate limited (HTTP 429).".to_string(),
        };
        return Err((ProviderErrorCode::RateLimited, msg));
    }
    if !(200..300).contains(&resp.status) {
        return Err((
            ProviderErrorCode::Network,
            format!("Boidu HTTP status {}", resp.status),
        ));
    }

    let val = resp.json_value().map_err(map_http_err)?;
    let raw = if let Some(ttml) = val["ttml"].as_str().filter(|s| !s.trim().is_empty()) {
        parse_ttml_to_lrc(ttml)
    } else if let Some(lrc) = val["lyrics"].as_str().filter(|s| !s.trim().is_empty()) {
        lrc.to_string()
    } else if let Some(lrc) = val["syncedLyrics"].as_str().filter(|s| !s.trim().is_empty()) {
        lrc.to_string()
    } else {
        String::new()
    };

    if raw.trim().is_empty() {
        return Ok((Vec::new(), false));
    }

    let cand = build_evaluated_candidate(
        EvaluatedCandidateDraft {
            id: format!("boidu:{title}:{}", query.artist.trim()),
            provider: ProviderId::Boidu,
            title: query.title.clone(),
            artist: query.artist.clone(),
            album: query.album.clone().unwrap_or_default(),
            duration_sec: query.duration_sec,
            raw_lyrics: raw,
            layers: None,
            attribution: Some(ProviderAttribution {
                display_name: "Boidu".to_string(),
                url: None,
            }),
            source_url: None,
            video_id: None,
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
