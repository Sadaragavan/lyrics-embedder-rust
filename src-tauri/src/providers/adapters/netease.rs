use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::auth::netease_webview::normalize_netease_music_u;
use crate::lyrics::{
    assemble_multilayer_candidate, build_evaluated_candidate, format_lrc_timestamp,
    format_word_timestamp, EvaluatedCandidateDraft,
};
use crate::persistence::ResolvedSecrets;
use crate::providers::http_client::{HttpError, HttpErrorKind, HttpResponseData, ProviderHttpClient};
use crate::providers::qrc_crypto::{decrypt_netease_eapi_bytes, encrypt_netease_eapi_params};
use crate::types::{
    LyricType, ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchCandidate,
    ProviderSearchQuery,
};

use super::{env_endpoint, map_regional_err, ProviderResult};

const NETEASE_SEARCH_URL: &str = "https://interface3.music.163.com/eapi/cloudsearch/pc";
const NETEASE_LYRIC_URL: &str = "https://interface3.music.163.com/eapi/song/lyric/v1";
const NETEASE_FALLBACK_SEARCH_URL: &str = "https://music.163.com/api/search/get";
const NETEASE_FALLBACK_LYRIC_URL: &str = "https://music.163.com/api/song/lyric";

static YRC_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(\d+),(\d+)\](.*)$").unwrap());
static YRC_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\((\d+),(\d+),\d+\)([^\(]*)").unwrap());

pub fn parse_netease_yrc(yrc: &str) -> String {
    let mut lines = Vec::new();
    for raw_line in yrc.replace("\r\n", "\n").split('\n') {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('{') {
            continue;
        }
        let Some(caps) = YRC_LINE_RE.captures(trimmed) else {
            continue;
        };
        let line_ms: i64 = caps[1].parse().unwrap_or(0);
        let rest = &caps[3];
        let mut word_buf = String::new();
        for wc in YRC_WORD_RE.captures_iter(rest) {
            let wms: i64 = wc[1].parse().unwrap_or(line_ms);
            word_buf.push_str(&format!("{}{}", format_word_timestamp(wms), &wc[3]));
        }
        if !word_buf.is_empty() {
            lines.push(format!("{}{}", format_lrc_timestamp(line_ms), word_buf));
        }
    }
    lines.join("\n")
}

fn must_fail_fast(err: &HttpError) -> bool {
    err.is_transport_failure()
}

/// Returns the decoded JSON reply. A reply that is not JSON, or an HTTP error without an API
/// `code`, is an error rather than an empty result.
fn decode_reply(resp: HttpResponseData) -> Result<Value, HttpError> {
    let val = decode_eapi_json(&resp);
    let has_code = val["code"].as_i64().is_some();
    if has_code || ((200..300).contains(&resp.status) && !val.is_null()) {
        return Ok(val);
    }
    let resp = resp.ensure_success()?;
    Err(HttpError {
        kind: HttpErrorKind::Parse("not JSON".to_string()),
        message: format!("Invalid NetEase response (HTTP {}).", resp.status),
        unreachable: false,
    })
}

fn rejected_error(val: &Value) -> (ProviderErrorCode, String) {
    let code = val["code"].as_i64().unwrap_or(0);
    (
        ProviderErrorCode::Network,
        format!("NetEase request rejected (code {code})."),
    )
}

fn decode_eapi_json(resp: &HttpResponseData) -> Value {
    let text = decrypt_netease_eapi_bytes(&resp.body).unwrap_or_else(|_| resp.text_utf8());
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

fn code_ok(val: &Value) -> bool {
    matches!(val["code"].as_i64(), None | Some(200))
}

fn song_artists(song: &Value) -> String {
    for key in ["ar", "artists"] {
        if let Some(arr) = song[key].as_array() {
            return arr
                .iter()
                .filter_map(|x| x["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ");
        }
    }
    String::new()
}

fn song_album(song: &Value) -> String {
    song["al"]["name"]
        .as_str()
        .or_else(|| song["album"]["name"].as_str())
        .unwrap_or("")
        .to_string()
}

fn song_duration_sec(song: &Value) -> Option<f64> {
    song["dt"]
        .as_f64()
        .or_else(|| song["duration"].as_f64())
        .filter(|ms| *ms > 0.0)
        .map(|ms| ms / 1000.0)
}

struct NeteaseLyrics {
    primary: String,
    trans: Option<String>,
    roma: Option<String>,
    has_word: bool,
}

fn parse_lyric_payload(val: &Value) -> Option<NeteaseLyrics> {
    if !code_ok(val) {
        return None;
    }
    let yrc_raw = val["yrc"]["lyric"].as_str().unwrap_or("").trim();
    let lrc_raw = val["lrc"]["lyric"].as_str().unwrap_or("").trim();
    let trans = val["tlyric"]["lyric"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let roma = val["romalrc"]["lyric"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let parsed_yrc = if yrc_raw.is_empty() {
        String::new()
    } else {
        parse_netease_yrc(yrc_raw)
    };
    let has_word = !parsed_yrc.is_empty();
    let primary = if has_word {
        parsed_yrc
    } else {
        lrc_raw.to_string()
    };
    if primary.trim().is_empty() {
        return None;
    }
    Some(NeteaseLyrics {
        primary,
        trans: trans.map(str::to_string),
        roma: roma.map(str::to_string),
        has_word,
    })
}

async fn fallback_search(
    keyword: &str,
    headers: &[(&str, &str)],
    http: &ProviderHttpClient,
) -> Result<Vec<Value>, (ProviderErrorCode, String)> {
    let base = env_endpoint(
        "LRC_EMBEDDER_TEST_NETEASE_FALLBACK_SEARCH_URL",
        NETEASE_FALLBACK_SEARCH_URL,
    );
    let url = format!(
        "{base}?s={}&type=1&limit=5&offset=0",
        urlencoding::encode(keyword)
    );
    let resp = http
        .get_bytes(&url, headers, 8_000)
        .await
        .map_err(map_regional_err)?;
    let val = decode_reply(resp).map_err(map_regional_err)?;
    if !code_ok(&val) {
        return Err(rejected_error(&val));
    }
    Ok(val["result"]["songs"].as_array().cloned().unwrap_or_default())
}

async fn fallback_lyric(
    song_id: i64,
    headers: &[(&str, &str)],
    http: &ProviderHttpClient,
) -> Result<Value, HttpError> {
    let base = env_endpoint(
        "LRC_EMBEDDER_TEST_NETEASE_FALLBACK_LYRIC_URL",
        NETEASE_FALLBACK_LYRIC_URL,
    );
    let url = format!("{base}?id={song_id}&lv=1&tv=1&rv=1");
    decode_reply(http.get_bytes(&url, headers, 8_000).await?)
}

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> ProviderResult {
    let keyword = format!(
        "{} {}",
        query.query_text.as_deref().unwrap_or(&query.title).trim(),
        query.artist_text.as_deref().unwrap_or(&query.artist).trim()
    )
    .trim()
    .to_string();
    if keyword.is_empty() {
        return Ok((Vec::new(), false));
    }

    let payload = json!({
        "s": keyword,
        "type": 1,
        "limit": 5,
        "offset": 0,
        "total": true,
        "header": "{}"
    });
    let params_hex = encrypt_netease_eapi_params("/api/cloudsearch/pc", &payload.to_string());
    let mut headers: Vec<(&str, &str)> = vec![
        ("User-Agent", "Mozilla/5.0"),
        ("Referer", "https://music.163.com/"),
    ];
    let cookie_val;
    if let Some(ref c) = secrets.netease_cookie {
        if let Ok(music_u) = normalize_netease_music_u(c) {
            cookie_val = format!("MUSIC_U={music_u}");
            headers.push(("Cookie", &cookie_val));
        }
    }

    let search_url = env_endpoint("LRC_EMBEDDER_TEST_NETEASE_SEARCH_URL", NETEASE_SEARCH_URL);
    let search_resp = http
        .post_form(
            &search_url,
            &format!("params={params_hex}"),
            &headers,
            8_000,
        )
        .await
        .map_err(map_regional_err)?;
    let search_val = decode_reply(search_resp).map_err(map_regional_err)?;

    let primary_rejected = !code_ok(&search_val);
    let mut songs: Vec<Value> = search_val["result"]["songs"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if primary_rejected {
        songs = fallback_search(&keyword, &headers, http).await?;
    }

    let lyric_url = env_endpoint("LRC_EMBEDDER_TEST_NETEASE_LYRIC_URL", NETEASE_LYRIC_URL);
    let mut out: Vec<ProviderSearchCandidate> = Vec::new();
    let mut lyric_error: Option<(ProviderErrorCode, String)> = None;
    for song in songs.iter().take(4) {
        let Some(song_id) = song["id"].as_i64() else {
            continue;
        };
        let title = song["name"].as_str().unwrap_or("").to_string();
        let artist = song_artists(song);
        let album = song_album(song);
        let dur_sec = song_duration_sec(song);

        let lrc_payload = json!({
            "id": song_id,
            "cp": false,
            "lv": 0,
            "tv": 0,
            "rv": 0,
            "yv": 0,
            "header": "{}"
        });
        let lrc_params = encrypt_netease_eapi_params("/api/song/lyric/v1", &lrc_payload.to_string());

        let reply = match http
            .post_form(
                &lyric_url,
                &format!("params={lrc_params}"),
                &headers,
                8_000,
            )
            .await
        {
            Ok(lrc_resp) => decode_reply(lrc_resp),
            Err(e) => Err(e),
        };
        let lyrics = match reply {
            Ok(val) if code_ok(&val) => parse_lyric_payload(&val),
            // Only a reachable reply carrying a non-200 code may use the public fallback.
            Ok(_) => match fallback_lyric(song_id, &headers, http).await {
                Ok(val) if code_ok(&val) => parse_lyric_payload(&val),
                Ok(val) => {
                    lyric_error = Some(rejected_error(&val));
                    None
                }
                Err(e) => {
                    if must_fail_fast(&e) {
                        return Err(map_regional_err(e));
                    }
                    lyric_error = Some(map_regional_err(e));
                    None
                }
            },
            Err(e) => {
                if must_fail_fast(&e) {
                    return Err(map_regional_err(e));
                }
                lyric_error = Some(map_regional_err(e));
                None
            }
        };
        let Some(lyrics) = lyrics else {
            continue;
        };

        let assembled = assemble_multilayer_candidate(
            &lyrics.primary,
            lyrics.trans.as_deref(),
            lyrics.roma.as_deref(),
        );
        let cand = build_evaluated_candidate(
            EvaluatedCandidateDraft {
                id: format!("netease:{song_id}"),
                provider: ProviderId::Netease,
                title,
                artist,
                album,
                duration_sec: dur_sec,
                raw_lyrics: assembled.raw_lyrics,
                layers: Some(assembled.layers),
                attribution: Some(ProviderAttribution {
                    display_name: "NetEase Cloud Music".to_string(),
                    url: Some(format!("https://music.163.com/#/song?id={song_id}")),
                }),
                source_url: Some(format!("https://music.163.com/#/song?id={song_id}")),
                video_id: None,
                credit_notes: Some(assembled.credit_notes),
                explicit_lyric_type: if lyrics.has_word {
                    Some(LyricType::Word)
                } else {
                    None
                },
                override_check_reasons: Vec::new(),
                force_likely_match: None,
            },
            query,
            duration_tolerance_sec,
        );
        out.push(cand);
    }

    match lyric_error {
        Some(err) if out.is_empty() => Err(err),
        _ => Ok((out, false)),
    }
}
