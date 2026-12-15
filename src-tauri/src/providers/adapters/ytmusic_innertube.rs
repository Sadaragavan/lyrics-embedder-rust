use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use sha1::{Digest, Sha1};

use crate::lyrics::{
    build_evaluated_candidate, format_lrc_timestamp, EvaluatedCandidateDraft, VideoHit,
};
use crate::persistence::ResolvedSecrets;
use crate::providers::http_client::ProviderHttpClient;
use crate::types::{
    LyricType, ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchCandidate,
    ProviderSearchQuery,
};

use super::{map_http_err, ProviderResult};

const YTM_ORIGIN: &str = "https://music.youtube.com";
const YTM_BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const YTM_ANDROID_UA: &str =
    "com.google.android.apps.youtube.music/7.27.52 (Linux; U; Android 11) gzip";

fn ytm_base() -> String {
    std::env::var("LRC_EMBEDDER_TEST_YTMUSIC_URL")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| YTM_ORIGIN.to_string())
}

fn ytm_search_url() -> String {
    format!("{}/youtubei/v1/search?prettyPrint=false", ytm_base())
}

fn ytm_next_url() -> String {
    format!("{}/youtubei/v1/next?prettyPrint=false", ytm_base())
}

fn ytm_browse_url() -> String {
    format!("{}/youtubei/v1/browse?prettyPrint=false", ytm_base())
}

fn build_sapisidhash(cookie_header: &str) -> Option<String> {
    let sapisid = cookie_header
        .split(';')
        .map(str::trim)
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| *k == "SAPISID" || *k == "__Secure-3PAPISID")
        .map(|(_, v)| v.trim())?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut hasher = Sha1::new();
    hasher.update(format!("{ts} {sapisid} {YTM_ORIGIN}").as_bytes());
    let digest = hex::encode(hasher.finalize());
    Some(format!("SAPISIDHASH {ts}_{digest}"))
}

fn web_remix_context() -> Value {
    json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20250101.01.00",
            "hl": "en",
            "gl": "US"
        }
    })
}

fn android_music_context() -> Value {
    json!({
        "client": {
            "clientName": "ANDROID_MUSIC",
            "clientVersion": "7.27.52",
            "androidSdkVersion": 30,
            "osName": "Android",
            "osVersion": "11",
            "hl": "en",
            "gl": "US"
        }
    })
}

fn parse_duration_text(text: &str) -> Option<f64> {
    let parts: Vec<f64> = text
        .trim()
        .split(':')
        .filter_map(|p| p.parse::<f64>().ok())
        .collect();
    match parts.as_slice() {
        [m, s] => Some(m * 60.0 + s),
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

struct MusicItem {
    video_id: String,
    title: String,
    /// The first credited artist.
    artist: String,
    /// The whole artist credit.
    credits: String,
    album: String,
    duration_sec: Option<f64>,
}

/// Splits a "Artists • Album • 3:45" subtitle into the full artist credit and the album.
fn credits_and_album(runs: &[Value]) -> (String, String) {
    let joined: String = runs.iter().filter_map(|r| r["text"].as_str()).collect();
    let mut groups = joined
        .split('•')
        .map(str::trim)
        .filter(|g| !g.is_empty() && *g != "Song" && *g != "Video");
    let is_detail = |g: &str| {
        parse_duration_text(g).is_some() || g.ends_with(" plays") || g.ends_with(" views")
    };
    let mut next = || {
        groups
            .next()
            .filter(|g| !is_detail(g))
            .unwrap_or_default()
            .to_string()
    };
    let credits = next();
    let album = next();
    (credits, album)
}

fn collect_music_items(val: &Value, out: &mut Vec<MusicItem>) {
    match val {
        Value::Object(map) => {
            if let Some(vid) = map
                .get("playlistItemData")
                .and_then(|d| d.get("videoId"))
                .and_then(Value::as_str)
                .or_else(|| {
                    map.get("navigationEndpoint")
                        .and_then(|n| n.get("watchEndpoint"))
                        .and_then(|w| w.get("videoId"))
                        .and_then(Value::as_str)
                })
            {
                let runs_title = map
                    .get("flexColumns")
                    .and_then(|fc| fc.get(0))
                    .and_then(|c| c["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"][0]["text"].as_str())
                    .unwrap_or("")
                    .to_string();
                let subtitle_runs = map
                    .get("flexColumns")
                    .and_then(|fc| fc.get(1))
                    .and_then(|c| c["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array());
                let mut artist = String::new();
                let mut dur = None;
                let (credits, album) = subtitle_runs
                    .map(|runs| credits_and_album(runs))
                    .unwrap_or_default();
                if let Some(runs) = subtitle_runs {
                    for r in runs {
                        let txt = r["text"].as_str().unwrap_or("").trim();
                        if let Some(d) = parse_duration_text(txt) {
                            dur = Some(d);
                        } else if artist.is_empty()
                            && !txt.is_empty()
                            && txt != "•"
                            && txt != "Song"
                            && txt != "Video"
                        {
                            artist = txt.to_string();
                        }
                    }
                }
                if !runs_title.is_empty() && !out.iter().any(|item| item.video_id == vid) {
                    out.push(MusicItem {
                        video_id: vid.to_string(),
                        title: runs_title,
                        artist,
                        credits,
                        album,
                        duration_sec: dur,
                    });
                }
            }
            for v in map.values() {
                collect_music_items(v, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_music_items(v, out);
            }
        }
        _ => {}
    }
}

fn innertube_headers_with_ua<'a>(
    secrets: &'a ResolvedSecrets,
    auth_buf: &'a mut String,
    user_agent: &'a str,
) -> Vec<(&'a str, &'a str)> {
    let mut headers = vec![
        ("User-Agent", user_agent),
        ("Origin", YTM_ORIGIN),
        ("Referer", "https://music.youtube.com/"),
    ];
    if let Some(ref c) = secrets.yt_music_cookies {
        if !c.trim().is_empty() {
            headers.push(("Cookie", c.trim()));
            if let Some(auth) = build_sapisidhash(c) {
                *auth_buf = auth;
                headers.push(("Authorization", auth_buf.as_str()));
            }
        }
    }
    headers
}

fn innertube_headers<'a>(
    secrets: &'a ResolvedSecrets,
    auth_buf: &'a mut String,
) -> Vec<(&'a str, &'a str)> {
    innertube_headers_with_ua(secrets, auth_buf, YTM_BROWSER_UA)
}

/// Runs a YouTube Music search restricted to songs.
async fn find_songs(
    q_str: &str,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> Result<Vec<MusicItem>, (ProviderErrorCode, String)> {
    let mut auth_buf = String::new();
    let headers = innertube_headers(secrets, &mut auth_buf);
    let body = json!({
        "context": web_remix_context(),
        "query": q_str,
        "params": "EgWKAQIIAWoKEAMQBBAJEAoQBQ=="
    });
    let val = http
        .post_json_checked(&ytm_search_url(), &body, &headers, 8_000)
        .await
        .map_err(map_http_err)?;

    let mut items = Vec::new();
    collect_music_items(&val, &mut items);
    Ok(items)
}

/// Song search results with full credits and albums, for picking a track's video.
pub async fn search_song_hits(
    q_str: &str,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> Result<Vec<VideoHit>, (ProviderErrorCode, String)> {
    let items = find_songs(q_str, secrets, http).await?;
    Ok(items
        .into_iter()
        .take(10)
        .map(|item| VideoHit {
            video_id: item.video_id,
            title: item.title,
            artist: item.credits,
            album: item.album,
            duration_sec: item.duration_sec,
        })
        .collect())
}

pub async fn search_videos(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> ProviderResult {
    let q_str = format!(
        "{} {}",
        query.query_text.as_deref().unwrap_or(&query.title).trim(),
        query.artist_text.as_deref().unwrap_or(&query.artist).trim()
    )
    .trim()
    .to_string();
    if q_str.is_empty() {
        return Ok((Vec::new(), false));
    }

    let items = find_songs(&q_str, secrets, http).await?;

    let mut out = Vec::new();
    for item in items.into_iter().take(6) {
        let (vid, title, artist, dur) =
            (item.video_id, item.title, item.artist, item.duration_sec);
        out.push(build_evaluated_candidate(
            EvaluatedCandidateDraft {
                id: format!("ytmusic-search:{vid}"),
                provider: ProviderId::YtmusicSearch,
                title,
                artist,
                album: String::new(),
                duration_sec: dur,
                raw_lyrics: String::new(),
                layers: None,
                attribution: Some(ProviderAttribution {
                    display_name: "YouTube Music".to_string(),
                    url: Some(format!("https://music.youtube.com/watch?v={vid}")),
                }),
                source_url: Some(format!("https://music.youtube.com/watch?v={vid}")),
                video_id: Some(vid),
                credit_notes: None,
                explicit_lyric_type: Some(LyricType::Empty),
                override_check_reasons: Vec::new(),
                force_likely_match: None,
            },
            query,
            duration_tolerance_sec,
        ));
    }

    Ok((out, false))
}

fn find_mply_browse_id(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(bid) = map
                .get("browseEndpoint")
                .and_then(|b| b.get("browseId"))
                .and_then(Value::as_str)
                .filter(|b| b.starts_with("MPLY"))
            {
                return Some(bid.to_string());
            }
            map.values().find_map(find_mply_browse_id)
        }
        Value::Array(arr) => arr.iter().find_map(find_mply_browse_id),
        _ => None,
    }
}

fn find_titled_lyrics_browse_id(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(title_node) = map.get("title") {
                let is_lyrics = match title_node {
                    Value::String(s) => s.trim().eq_ignore_ascii_case("Lyrics"),
                    other => other
                        .get("runs")
                        .and_then(|r| r.get(0))
                        .and_then(|r| r.get("text"))
                        .and_then(Value::as_str)
                        .map(|t| t.trim().eq_ignore_ascii_case("Lyrics"))
                        .unwrap_or(false),
                };
                if is_lyrics {
                    if let Some(bid) = map
                        .get("endpoint")
                        .and_then(|e| e.get("browseEndpoint"))
                        .and_then(|b| b.get("browseId"))
                        .and_then(Value::as_str)
                    {
                        return Some(bid.to_string());
                    }
                }
            }
            map.values().find_map(find_titled_lyrics_browse_id)
        }
        Value::Array(arr) => arr.iter().find_map(find_titled_lyrics_browse_id),
        _ => None,
    }
}

pub fn find_lyrics_browse_id(val: &Value) -> Option<String> {
    find_mply_browse_id(val).or_else(|| find_titled_lyrics_browse_id(val))
}

/// Converts `timedLyricsData` entries to LRC lines. Blank gap lines can arrive without a
/// `cueRange` and are dropped; a line with words but no time makes the whole set untimed,
/// so no words are lost or given an invented time.
fn timed_lines(entries: &[Value]) -> Option<String> {
    let mut lines = Vec::new();
    for entry in entries {
        let Some(text) = entry["lyricLine"].as_str().map(str::trim) else {
            continue;
        };
        let start = &entry["cueRange"]["startTimeMilliseconds"];
        let start = start
            .as_str()
            .and_then(|s| s.parse::<i64>().ok())
            .or_else(|| start.as_i64());
        match start {
            Some(ms) => lines.push(format!("{}{}", format_lrc_timestamp(ms), text)),
            None if text.chars().any(char::is_alphanumeric) => return None,
            None => {}
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub fn find_timed_lyrics(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => map
            .get("timedLyricsData")
            .and_then(Value::as_array)
            .and_then(|entries| timed_lines(entries))
            .or_else(|| map.values().find_map(find_timed_lyrics)),
        Value::Array(arr) => arr.iter().find_map(find_timed_lyrics),
        _ => None,
    }
}

pub fn find_plain_lyrics(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(shelf) = map.get("musicDescriptionShelfRenderer") {
                let mut joined = String::new();
                if let Some(runs) = shelf
                    .get("description")
                    .and_then(|d| d.get("runs"))
                    .and_then(Value::as_array)
                {
                    for r in runs {
                        if let Some(t) = r.get("text").and_then(Value::as_str) {
                            joined.push_str(t);
                        }
                    }
                } else if let Some(d) = shelf.get("description").and_then(Value::as_str) {
                    joined.push_str(d);
                }
                let clean = joined.trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
            map.values().find_map(find_plain_lyrics)
        }
        Value::Array(arr) => arr.iter().find_map(find_plain_lyrics),
        _ => None,
    }
}

fn innertube_error(val: &Value) -> Option<String> {
    let err = val.get("error")?;
    let status = err.get("status").and_then(Value::as_str).unwrap_or_default();
    let code = err.get("code").and_then(Value::as_i64);
    if status.is_empty() && code.is_none() {
        return None;
    }
    Some(match code {
        Some(c) => format!("{status} ({c})"),
        None => status.to_string(),
    })
}

pub async fn search_lyrics(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> ProviderResult {
    let mut video_candidates: Vec<(String, String, String, Option<f64>)> = Vec::new();
    if let Some(vid) = query.trusted_video_id().filter(|s| !s.is_empty()) {
        video_candidates.push((
            vid.to_string(),
            query.title.clone(),
            query.artist.clone(),
            query.duration_sec,
        ));
    } else {
        let (vids, _) = search_videos(query, duration_tolerance_sec, secrets, http).await?;
        for c in vids.into_iter().take(2) {
            if let Some(v) = c.video_id {
                video_candidates.push((v, c.title, c.artist, c.duration_sec));
            }
        }
    }

    let mut out: Vec<ProviderSearchCandidate> = Vec::new();

    for (vid, title, artist, dur) in video_candidates {
        let mut next_auth_buf = String::new();
        let next_headers = innertube_headers(secrets, &mut next_auth_buf);
        let next_body = json!({
            "context": web_remix_context(),
            "videoId": vid
        });
        let next_val = http
            .post_json_checked(&ytm_next_url(), &next_body, &next_headers, 8_000)
            .await
            .map_err(map_http_err)?;
        let Some(browse_id) = find_lyrics_browse_id(&next_val) else {
            continue;
        };

        let mut synced_raw: Option<String> = None;
        // Sent without the sign-in cookies on purpose: the mobile client rejects a browser
        // session with HTTP 400, which left only the untimed web lyrics.
        let anonymous = ResolvedSecrets::default();
        let mut android_auth_buf = String::new();
        let android_headers =
            innertube_headers_with_ua(&anonymous, &mut android_auth_buf, YTM_ANDROID_UA);
        let android_body = json!({
            "context": android_music_context(),
            "browseId": browse_id
        });
        match http
            .post_json_checked(&ytm_browse_url(), &android_body, &android_headers, 8_000)
            .await
        {
            Ok(val) => match innertube_error(&val) {
                None => synced_raw = find_timed_lyrics(&val).filter(|t| !t.trim().is_empty()),
                Some(reason) => crate::logging::warn(
                    "ytmusic",
                    &format!("Timed lyrics refused ({reason}); using untimed lyrics"),
                ),
            },
            Err(e) => {
                if e.is_transport_failure() {
                    return Err(map_http_err(e));
                }
                crate::logging::warn(
                    "ytmusic",
                    &format!("Timed lyrics request failed ({}); using untimed lyrics", e.message),
                );
            }
        }

        let (raw_lyrics, lyric_type) = if let Some(timed) = synced_raw {
            (timed, LyricType::Synced)
        } else {
            let mut web_auth_buf = String::new();
            let web_headers = innertube_headers(secrets, &mut web_auth_buf);
            let browse_body = json!({
                "context": web_remix_context(),
                "browseId": browse_id
            });
            let browse_val = http
                .post_json_checked(&ytm_browse_url(), &browse_body, &web_headers, 8_000)
                .await
                .map_err(map_http_err)?;
            let Some(plain) = find_plain_lyrics(&browse_val) else {
                continue;
            };
            (plain, LyricType::Plain)
        };

        out.push(build_evaluated_candidate(
            EvaluatedCandidateDraft {
                id: format!("ytmusic-lyrics:{vid}"),
                provider: ProviderId::YtmusicLyrics,
                title,
                artist,
                album: query.album.clone().unwrap_or_default(),
                duration_sec: dur,
                raw_lyrics,
                layers: None,
                attribution: Some(ProviderAttribution {
                    display_name: "YouTube Music".to_string(),
                    url: Some(format!("https://music.youtube.com/watch?v={vid}")),
                }),
                source_url: Some(format!("https://music.youtube.com/watch?v={vid}")),
                video_id: Some(vid),
                credit_notes: None,
                explicit_lyric_type: Some(lyric_type),
                override_check_reasons: Vec::new(),
                force_likely_match: None,
            },
            query,
            duration_tolerance_sec,
        ));
    }

    Ok((out, false))
}
