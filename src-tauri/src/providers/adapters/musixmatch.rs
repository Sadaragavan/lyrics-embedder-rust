use serde_json::Value;

use crate::auth::musixmatch_auth::{is_valid_musixmatch_user_token, DEFAULT_MXM_APP_ID};
use crate::lyrics::matching::{normalize_for_match, similarity_score};
use crate::lyrics::{
    build_evaluated_candidate, clean_search_title, format_lrc_timestamp, format_word_timestamp,
    parse_lyrics, split_artist_credits, EvaluatedCandidateDraft,
};
use crate::persistence::ResolvedSecrets;
use crate::providers::http_client::{HttpResponseData, ProviderHttpClient};
use crate::types::{
    LyricType, ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchCandidate,
    ProviderSearchQuery,
};

use super::musixmatch_signing::{
    build_mxm_headers, get_signing_material, sign_musixmatch_url, utc_yyyymmdd_now,
    MXM_WEB_ORIGIN,
};
use super::{map_http_err, ProviderResult};

const MXM_WS_BASE: &str = "https://www.musixmatch.com/ws/1.1";
const MXM_DECOY_TRACK_ID: i64 = 226_291_677;

#[derive(Debug, Clone)]
struct RankedMxmTrack {
    track_id: i64,
    commontrack_id: Option<i64>,
    title: String,
    artist: String,
    album: String,
    duration_sec: Option<f64>,
    has_subtitles: Option<bool>,
    has_richsync: Option<bool>,
    has_lyrics: Option<bool>,
    instrumental: bool,
    score_thousandths: i64,
    duration_delta_ms: i64,
}

fn json_flag_opt(val: &Value) -> Option<bool> {
    if val.is_null() {
        None
    } else if let Some(b) = val.as_bool() {
        Some(b)
    } else {
        val.as_i64().map(|n| n != 0)
    }
}

fn effective_duration_tolerance(duration_tolerance_sec: f64) -> f64 {
    if duration_tolerance_sec <= 0.0 || !duration_tolerance_sec.is_finite() {
        10.0
    } else {
        duration_tolerance_sec.max(10.0)
    }
}

/// Detects Musixmatch's hardcoded `"NOKIA"` / `"Drake"` (`track_id == 226291677`) decoy
/// response or mismatched poison track metadata when not queried by the user.
pub fn is_decoy_track_response(
    track_id: Option<i64>,
    returned_title: &str,
    returned_artist: &str,
    query: &ProviderSearchQuery,
) -> bool {
    let q_title_norm = normalize_for_match(query.query_text.as_deref().unwrap_or(&query.title));
    let q_artist_norm = normalize_for_match(&query.artist);
    let r_title_norm = normalize_for_match(returned_title);
    let r_artist_norm = normalize_for_match(returned_artist);

    let queried_nokia_drake = q_title_norm.contains("nokia")
        && (q_artist_norm.is_empty() || q_artist_norm.contains("drake"));

    if track_id == Some(MXM_DECOY_TRACK_ID) && !queried_nokia_drake {
        return true;
    }
    if r_title_norm == "nokia" && r_artist_norm.contains("drake") && !queried_nokia_drake {
        return true;
    }
    false
}

fn artist_similarity(query_artist: &str, track_artist: &str) -> f64 {
    let qa = query_artist.trim();
    let ta = track_artist.trim();
    if qa.is_empty() || ta.is_empty() {
        return 1.0;
    }
    let mut best = similarity_score(qa, ta);
    let q_norm = normalize_for_match(qa);
    let t_norm = normalize_for_match(ta);
    if !q_norm.is_empty()
        && !t_norm.is_empty()
        && (t_norm.contains(&q_norm) || q_norm.contains(&t_norm))
    {
        best = best.max(0.85);
    }
    for qc in split_artist_credits(qa) {
        for tc in split_artist_credits(ta) {
            best = best.max(similarity_score(&qc, &tc));
        }
    }
    best
}

fn title_similarity(query_title: &str, track_title: &str) -> f64 {
    let raw = similarity_score(query_title, track_title);
    let cleaned = similarity_score(
        &clean_search_title(query_title),
        &clean_search_title(track_title),
    );
    raw.max(cleaned)
}

/// What Musixmatch said when it refused a request: the API `hint` if there is one, otherwise the
/// start of the reply body. The user token is removed in case the reply echoes the request.
fn refusal_detail(body: &[u8], request_url: &str) -> String {
    let text = String::from_utf8_lossy(body);
    let hint = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["message"]["header"]["hint"].as_str().map(str::to_string))
        .filter(|h| !h.trim().is_empty());
    let mut detail = match &hint {
        Some(h) => format!("hint: {h}"),
        None => format!("reply: {}", text.split_whitespace().collect::<Vec<_>>().join(" ")),
    };
    let token = url::Url::parse(request_url).ok().and_then(|u| {
        u.query_pairs()
            .find(|(k, _)| k == "usertoken")
            .map(|(_, v)| v.into_owned())
    });
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        detail = detail.replace(&token, "[REDACTED]");
    }
    detail.chars().take(160).collect()
}

async fn signed_mxm_get(
    unsigned_url: &str,
    web_origin: &str,
    date_override: Option<&str>,
    http: &ProviderHttpClient,
) -> Result<Option<Value>, (ProviderErrorCode, String)> {
    let date_str = date_override
        .map(ToString::to_string)
        .unwrap_or_else(utc_yyyymmdd_now);

    for attempt in 0..2 {
        let force_refresh = attempt == 1;
        let mat = get_signing_material(web_origin, http, force_refresh)
            .await
            .map_err(|msg| (ProviderErrorCode::Network, msg))?;
        let signed_url = sign_musixmatch_url(unsigned_url, &mat.secret_key, &date_str)
            .map_err(|msg| (ProviderErrorCode::ParseError, msg))?;
        let headers = build_mxm_headers(&mat.app_version);
        let resp: HttpResponseData = http
            .get_bytes(&signed_url, &headers, 8_000)
            .await
            .map_err(map_http_err)?;

        if resp.status == 429 {
            let msg = match resp.retry_after_sec {
                Some(s) => format!("Musixmatch rate limited requests (HTTP 429, retry after {s}s)."),
                None => "Musixmatch rate limited requests (HTTP 429).".to_string(),
            };
            return Err((ProviderErrorCode::RateLimited, msg));
        }

        if resp.status == 401 || resp.status == 403 {
            if attempt == 0 {
                continue;
            }
            let detail = refusal_detail(&resp.body, unsigned_url);
            // A 403 that isn't API JSON comes from a server in front of the API, not from
            // a token or signature check.
            if resp.status == 403 && resp.json_value().is_err() {
                return Err((
                    ProviderErrorCode::Network,
                    format!(
                        "Musixmatch blocked the request (HTTP 403, {detail}). Signing in again is unlikely to help."
                    ),
                ));
            }
            return Err((
                ProviderErrorCode::AuthRequired,
                format!(
                    "Musixmatch rejected usertoken or signature (HTTP {}, {detail}). Sign in again via Settings.",
                    resp.status
                ),
            ));
        }

        if resp.status == 404 {
            return Ok(None);
        }
        if resp.status == 402 {
            return Err((
                ProviderErrorCode::CaptchaBlocked,
                "Musixmatch requested verification (captcha). Sign in again via Settings."
                    .to_string(),
            ));
        }
        if resp.status >= 400 {
            return Err((
                ProviderErrorCode::Network,
                format!("Musixmatch HTTP {}.", resp.status),
            ));
        }

        let val = resp.json_value().map_err(map_http_err)?;
        let header_status = val["message"]["header"]["status_code"]
            .as_i64()
            .unwrap_or(200);
        if header_status == 429 {
            return Err((
                ProviderErrorCode::RateLimited,
                "Musixmatch rate limited requests (status 429).".to_string(),
            ));
        }
        if header_status == 401 || header_status == 403 {
            if attempt == 0 {
                continue;
            }
            let detail = refusal_detail(&resp.body, unsigned_url);
            return Err((
                ProviderErrorCode::AuthRequired,
                format!(
                    "Musixmatch rejected usertoken or signature (status {header_status}, {detail}). Sign in again via Settings."
                ),
            ));
        }
        if header_status == 402
            || val["message"]["header"]["hint"]
                .as_str()
                .is_some_and(|h| h.to_ascii_lowercase().contains("captcha"))
        {
            return Err((
                ProviderErrorCode::CaptchaBlocked,
                "Musixmatch requested verification (captcha). Sign in again via Settings."
                    .to_string(),
            ));
        }
        if header_status == 404 {
            return Ok(None);
        }
        if header_status != 200 {
            return Err((
                ProviderErrorCode::Network,
                format!("Musixmatch API status {header_status}."),
            ));
        }
        return Ok(Some(val));
    }

    Err((
        ProviderErrorCode::AuthRequired,
        "Musixmatch session expired; sign in again via Settings.".to_string(),
    ))
}

async fn fetch_richsync_nonfatal(
    unsigned_url: &str,
    web_origin: &str,
    date_override: Option<&str>,
    http: &ProviderHttpClient,
) -> Option<Value> {
    let date_str = date_override
        .map(ToString::to_string)
        .unwrap_or_else(utc_yyyymmdd_now);
    let mat = get_signing_material(web_origin, http, false).await.ok()?;
    let signed_url = sign_musixmatch_url(unsigned_url, &mat.secret_key, &date_str).ok()?;
    let headers = build_mxm_headers(&mat.app_version);
    let resp = http.get_bytes(&signed_url, &headers, 6_000).await.ok()?;
    if resp.status != 200 {
        return None;
    }
    let val = resp.json_value().ok()?;
    let status_code = val["message"]["header"]["status_code"].as_i64().unwrap_or(200);
    if status_code != 200 {
        return None;
    }
    Some(val)
}

fn parse_richsync_lrc(richsync_body: &str) -> Option<String> {
    let lines_arr = serde_json::from_str::<Vec<Value>>(richsync_body).ok()?;
    let mut lrc_lines = Vec::new();
    for line in lines_arr {
        let ts_ms = (line["ts"].as_f64().unwrap_or(0.0) * 1000.0).round() as i64;
        let mut words_s = String::new();
        if let Some(words) = line["l"].as_array() {
            for w in words {
                let ch = w["c"].as_str().unwrap_or("");
                let off_ms = (w["o"].as_f64().unwrap_or(0.0) * 1000.0).round() as i64;
                words_s.push_str(&format!("{}{}", format_word_timestamp(ts_ms + off_ms), ch));
            }
        }
        if !words_s.is_empty() {
            lrc_lines.push(format!("{}{}", format_lrc_timestamp(ts_ms), words_s));
        }
    }
    if lrc_lines.is_empty() {
        None
    } else {
        Some(lrc_lines.join("\n"))
    }
}

fn parse_subtitle_body(sub_body: &str) -> Option<String> {
    let trimmed = sub_body.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('[') && serde_json::from_str::<Vec<Value>>(trimmed).is_ok() {
        let arr = serde_json::from_str::<Vec<Value>>(trimmed).ok()?;
        let lines: Vec<String> = arr
            .iter()
            .filter_map(|item| {
                let text = item["text"].as_str()?.trim();
                let sec = item["time"]["total"].as_f64().unwrap_or(0.0);
                let ms = (sec * 1000.0).round() as i64;
                Some(format!("{}{}", format_lrc_timestamp(ms), text))
            })
            .collect();
        if !lines.is_empty() {
            return Some(lines.join("\n"));
        }
    }

    let parsed = parse_lyrics(trimmed);
    if !parsed.lines.is_empty() && parsed.lines.iter().any(|l| l.time_ms.is_some()) {
        return Some(trimmed.to_string());
    }
    None
}

fn build_track_detail_url(
    ws_base: &str,
    method: &str,
    track: &RankedMxmTrack,
    app_id: &str,
    token: &str,
    extra_params: &[(&str, &str)],
) -> String {
    let mut url = format!(
        "{}/{method}?format=json&track_id={}&app_id={}&usertoken={}",
        ws_base.trim_end_matches('/'),
        track.track_id,
        urlencoding::encode(app_id),
        urlencoding::encode(token)
    );
    if let Some(cid) = track.commontrack_id {
        url.push_str(&format!("&commontrack_id={cid}"));
    }
    for (k, v) in extra_params {
        url.push_str(&format!("&{}={}", k, urlencoding::encode(v)));
    }
    url
}

fn rank_search_tracks(
    track_list: &[Value],
    q_title: &str,
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
) -> (Vec<RankedMxmTrack>, bool) {
    let tol = effective_duration_tolerance(duration_tolerance_sec);
    let mut ranked = Vec::new();
    let mut saw_decoy = false;

    for item in track_list {
        let track = if item["track"].is_object() {
            &item["track"]
        } else {
            item
        };
        if !track.is_object() {
            continue;
        }
        let track_id = track["track_id"].as_i64().unwrap_or(0);
        if track_id <= 0 {
            continue;
        }
        let title = track["track_name"].as_str().unwrap_or("").trim().to_string();
        let artist = track["artist_name"].as_str().unwrap_or("").trim().to_string();

        if is_decoy_track_response(Some(track_id), &title, &artist, query) {
            saw_decoy = true;
            continue;
        }

        let restricted = json_flag_opt(&track["restricted"]).unwrap_or(false);
        let has_subtitles = json_flag_opt(&track["has_subtitles"]);
        let has_richsync = json_flag_opt(&track["has_richsync"]);
        let has_lyrics = json_flag_opt(&track["has_lyrics"]);
        let instrumental = json_flag_opt(&track["instrumental"]).unwrap_or(false);

        if restricted && has_subtitles != Some(true) && has_lyrics != Some(true) {
            continue;
        }

        let t_sim = title_similarity(q_title, &title);
        if t_sim < 0.45 {
            continue;
        }
        let a_sim = artist_similarity(&query.artist, &artist);
        if !query.artist.trim().is_empty() && !artist.is_empty() && a_sim < 0.35 {
            continue;
        }

        let dur_sec = track["track_length"].as_f64().filter(|&d| d > 0.0);
        let duration_delta_ms = match (query.duration_sec.filter(|&d| d > 0.0), dur_sec) {
            (Some(qd), Some(td)) => {
                let diff = (qd - td).abs();
                if diff > tol {
                    continue;
                }
                (diff * 1000.0).round() as i64
            }
            _ => i64::MAX,
        };

        let combined_score = (t_sim * 0.65 + a_sim * 0.35) * 1000.0;
        ranked.push(RankedMxmTrack {
            track_id,
            commontrack_id: track["commontrack_id"].as_i64().filter(|&id| id > 0),
            title,
            artist,
            album: track["album_name"].as_str().unwrap_or("").trim().to_string(),
            duration_sec: dur_sec,
            has_subtitles,
            has_richsync,
            has_lyrics,
            instrumental,
            score_thousandths: combined_score.round() as i64,
            duration_delta_ms,
        });
    }

    ranked.sort_by(|a, b| {
        let a_sync = a.has_subtitles.unwrap_or(false) || a.has_richsync.unwrap_or(false);
        let b_sync = b.has_subtitles.unwrap_or(false) || b.has_richsync.unwrap_or(false);
        b_sync
            .cmp(&a_sync)
            .then_with(|| b.score_thousandths.cmp(&a.score_thousandths))
            .then_with(|| a.duration_delta_ms.cmp(&b.duration_delta_ms))
            .then_with(|| {
                b.has_lyrics
                    .unwrap_or(false)
                    .cmp(&a.has_lyrics.unwrap_or(false))
            })
    });

    (ranked, saw_decoy)
}

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> ProviderResult {
    search_with_urls(
        query,
        duration_tolerance_sec,
        secrets,
        http,
        MXM_WEB_ORIGIN,
        MXM_WS_BASE,
        None,
    )
    .await
}

pub async fn search_with_urls(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
    web_origin: &str,
    ws_base: &str,
    date_override: Option<&str>,
) -> ProviderResult {
    let Some(token) = secrets
        .musixmatch_token
        .as_deref()
        .map(str::trim)
        .filter(|s| is_valid_musixmatch_user_token(s))
    else {
        return Err((
            ProviderErrorCode::AuthRequired,
            "Musixmatch user token is missing. Use Browser Sign-In or paste musixmatchUserToken in Settings."
                .to_string(),
        ));
    };

    let app_id = secrets
        .musixmatch_app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_MXM_APP_ID);

    let q_title = query.query_text.as_deref().unwrap_or(&query.title).trim();
    if q_title.is_empty() {
        return Ok((Vec::new(), false));
    }

    let mut search_url = format!(
        "{}/track.search?format=json&q_track={}&page_size=10&page=1&s_track_rating=desc&quorum_factor=1.0&app_id={}&usertoken={}",
        ws_base.trim_end_matches('/'),
        urlencoding::encode(q_title),
        urlencoding::encode(app_id),
        urlencoding::encode(token)
    );
    let q_artist = query.artist_text.as_deref().unwrap_or(&query.artist).trim();
    if !q_artist.is_empty() {
        search_url.push_str(&format!("&q_artist={}", urlencoding::encode(q_artist)));
    }

    let Some(search_val) = signed_mxm_get(&search_url, web_origin, date_override, http).await? else {
        return Ok((Vec::new(), false));
    };

    let Some(track_list) = search_val["message"]["body"]["track_list"].as_array() else {
        return Ok((Vec::new(), false));
    };

    let (ranked, saw_decoy) = rank_search_tracks(track_list, q_title, query, duration_tolerance_sec);
    if ranked.is_empty() {
        if saw_decoy {
            return Err((
                ProviderErrorCode::AuthRequired,
                "Musixmatch returned decoy track response (NOKIA / 226291677). Check or refresh your session in Settings."
                    .to_string(),
            ));
        }
        return Ok((Vec::new(), false));
    }

    let mut out: Vec<ProviderSearchCandidate> = Vec::new();
    let mut instrumental_detected = false;

    for cand in ranked.iter().take(2) {
        if cand.instrumental && cand.has_subtitles != Some(true) && cand.has_lyrics != Some(true) {
            instrumental_detected = true;
            continue;
        }

        let mut track_candidates = Vec::new();

        // Optional richsync probe: non-fatal on 403/401/error.
        if cand.has_richsync == Some(true) {
            let rich_url = build_track_detail_url(ws_base, "track.richsync.get", cand, app_id, token, &[]);
            if let Some(rich_val) = fetch_richsync_nonfatal(&rich_url, web_origin, date_override, http).await {
                if let Some(rs_body) = rich_val["message"]["body"]["richsync"]["richsync_body"].as_str() {
                    if let Some(word_lrc) = parse_richsync_lrc(rs_body) {
                        track_candidates.push(build_evaluated_candidate(
                            EvaluatedCandidateDraft {
                                id: format!("musixmatch-word:{}", cand.track_id),
                                provider: ProviderId::Musixmatch,
                                title: cand.title.clone(),
                                artist: cand.artist.clone(),
                                album: cand.album.clone(),
                                duration_sec: cand.duration_sec,
                                raw_lyrics: word_lrc,
                                layers: None,
                                attribution: Some(ProviderAttribution {
                                    display_name: "Musixmatch".to_string(),
                                    url: None,
                                }),
                                source_url: None,
                                video_id: None,
                                credit_notes: None,
                                explicit_lyric_type: Some(LyricType::Word),
                                override_check_reasons: Vec::new(),
                                force_likely_match: None,
                            },
                            query,
                            duration_tolerance_sec,
                        ));
                    }
                }
            }
        }

        // Preferred line-synced subtitles via track.subtitles.get (with track.subtitle.get 404 fallback).
        if track_candidates.is_empty() && cand.has_subtitles != Some(false) {
            let sub_url = build_track_detail_url(
                ws_base,
                "track.subtitles.get",
                cand,
                app_id,
                token,
                &[("subtitle_format", "lrc")],
            );
            let sub_resp = match signed_mxm_get(&sub_url, web_origin, date_override, http).await? {
                Some(v) => Some(v),
                None => {
                    let alt_url = build_track_detail_url(
                        ws_base,
                        "track.subtitle.get",
                        cand,
                        app_id,
                        token,
                        &[("subtitle_format", "lrc")],
                    );
                    signed_mxm_get(&alt_url, web_origin, date_override, http).await?
                }
            };
            if let Some(sub_val) = sub_resp {
                let embedded_track = &sub_val["message"]["body"]["track"];
                if embedded_track.is_object()
                    && is_decoy_track_response(
                        embedded_track["track_id"].as_i64(),
                        embedded_track["track_name"].as_str().unwrap_or(""),
                        embedded_track["artist_name"].as_str().unwrap_or(""),
                        query,
                    )
                {
                    return Err((
                        ProviderErrorCode::AuthRequired,
                        "Musixmatch returned decoy subtitle response (NOKIA / 226291677). Refresh your session in Settings."
                            .to_string(),
                    ));
                }
                let sub_body = sub_val["message"]["body"]["subtitle_list"][0]["subtitle"]["subtitle_body"]
                    .as_str()
                    .or_else(|| sub_val["message"]["body"]["subtitle"]["subtitle_body"].as_str());
                if let Some(body_str) = sub_body {
                    if let Some(synced_lrc) = parse_subtitle_body(body_str) {
                        track_candidates.push(build_evaluated_candidate(
                            EvaluatedCandidateDraft {
                                id: format!("musixmatch-sync:{}", cand.track_id),
                                provider: ProviderId::Musixmatch,
                                title: cand.title.clone(),
                                artist: cand.artist.clone(),
                                album: cand.album.clone(),
                                duration_sec: cand.duration_sec,
                                raw_lyrics: synced_lrc,
                                layers: None,
                                attribution: Some(ProviderAttribution {
                                    display_name: "Musixmatch".to_string(),
                                    url: None,
                                }),
                                source_url: None,
                                video_id: None,
                                credit_notes: None,
                                explicit_lyric_type: Some(LyricType::Synced),
                                override_check_reasons: Vec::new(),
                                force_likely_match: None,
                            },
                            query,
                            duration_tolerance_sec,
                        ));
                    }
                }
            }
        }

        // Plain lyrics fallback via track.lyrics.get.
        if track_candidates.is_empty() && cand.has_lyrics != Some(false) {
            let lyrics_url =
                build_track_detail_url(ws_base, "track.lyrics.get", cand, app_id, token, &[]);
            if let Some(lyrics_val) = signed_mxm_get(&lyrics_url, web_origin, date_override, http).await? {
                let embedded_track = &lyrics_val["message"]["body"]["track"];
                if embedded_track.is_object()
                    && is_decoy_track_response(
                        embedded_track["track_id"].as_i64(),
                        embedded_track["track_name"].as_str().unwrap_or(""),
                        embedded_track["artist_name"].as_str().unwrap_or(""),
                        query,
                    )
                {
                    return Err((
                        ProviderErrorCode::AuthRequired,
                        "Musixmatch returned decoy lyrics response (NOKIA / 226291677). Refresh your session in Settings."
                            .to_string(),
                    ));
                }
                let lyr = &lyrics_val["message"]["body"]["lyrics"];
                if json_flag_opt(&lyr["instrumental"]) == Some(true) {
                    instrumental_detected = true;
                } else if let Some(plain) = lyr["lyrics_body"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    track_candidates.push(build_evaluated_candidate(
                        EvaluatedCandidateDraft {
                            id: format!("musixmatch-plain:{}", cand.track_id),
                            provider: ProviderId::Musixmatch,
                            title: cand.title.clone(),
                            artist: cand.artist.clone(),
                            album: cand.album.clone(),
                            duration_sec: cand.duration_sec,
                            raw_lyrics: plain.to_string(),
                            layers: None,
                            attribution: Some(ProviderAttribution {
                                display_name: "Musixmatch".to_string(),
                                url: None,
                            }),
                            source_url: None,
                            video_id: None,
                            credit_notes: None,
                            explicit_lyric_type: Some(LyricType::Plain),
                            override_check_reasons: Vec::new(),
                            force_likely_match: None,
                        },
                        query,
                        duration_tolerance_sec,
                    ));
                }
            }
        }

        if !track_candidates.is_empty() {
            out.extend(track_candidates);
            break;
        }
    }

    let instrumental_only = out.is_empty() && instrumental_detected;
    Ok((out, instrumental_only))
}
