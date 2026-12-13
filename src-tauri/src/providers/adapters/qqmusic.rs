use std::sync::LazyLock;

use base64::Engine as _;
use regex::Regex;
use serde_json::{json, Value};

use crate::lyrics::{
    assemble_multilayer_candidate, build_evaluated_candidate, format_lrc_timestamp,
    format_word_timestamp, EvaluatedCandidateDraft,
};
use crate::providers::http_client::{HttpError, ProviderHttpClient};
use crate::providers::qrc_crypto::decode_qqmusic_qrc_hex;
use crate::types::{
    LyricType, ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchCandidate,
    ProviderSearchQuery,
};

use super::{env_endpoint, map_regional_err, ProviderResult};

const QQ_MUSICU_URL: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const QQ_FALLBACK_MUSICU_URL: &str = "https://c.y.qq.com/cgi-bin/musicu.fcg";
const QQ_SMARTBOX_URL: &str = "https://c.y.qq.com/soso/fcgi-bin/smartbox_new.fcg";
const QQ_PLAY_SINGLE_SONG_URL: &str = "https://c.y.qq.com/soso/fcgi-bin/fcg_play_single_song.fcg";
const QQ_QUERY_LYRIC_URL: &str = "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg";
const QQ_HEADERS: [(&str, &str); 2] = [
    ("User-Agent", "Mozilla/5.0"),
    ("Referer", "https://y.qq.com/"),
];
const QQ_COMM: &str = "13020508";

static QRC_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(\d+),(\d+)\](.*)$").unwrap());
static QRC_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([^\(]*?)\((\d+),(\d+)\)").unwrap());
static CONTENT_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)LyricContent="([^"]*)""#).unwrap());

pub fn parse_qq_qrc_xml(xml_or_text: &str) -> String {
    let content = CONTENT_ATTR_RE
        .captures(xml_or_text)
        .map(|c| {
            c[1].replace("&quot;", "\"")
                .replace("&amp;", "&")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
        })
        .unwrap_or_else(|| xml_or_text.to_string());

    let mut out = Vec::new();
    for line in content.replace("\r\n", "\n").split('\n') {
        let trimmed = line.trim();
        let Some(caps) = QRC_LINE_RE.captures(trimmed) else {
            continue;
        };
        let line_ms: i64 = caps[1].parse().unwrap_or(0);
        let body = &caps[3];
        let mut words_buf = String::new();
        for wc in QRC_WORD_RE.captures_iter(body) {
            let w_txt = &wc[1];
            let w_ms: i64 = wc[2].parse().unwrap_or(line_ms);
            words_buf.push_str(&format!("{}{}", format_word_timestamp(w_ms), w_txt));
        }
        if !words_buf.is_empty() {
            out.push(format!("{}{}", format_lrc_timestamp(line_ms), words_buf));
        }
    }
    out.join("\n")
}

fn decode_b64_or_plain(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with('[') || trimmed.starts_with('<') {
        return trimmed.to_string();
    }
    base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_else(|| trimmed.to_string())
}

fn is_undecoded_hex(text: &str) -> bool {
    text.len() >= 32 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn must_fail_fast(err: &HttpError) -> bool {
    err.is_transport_failure()
}

fn rejected_error(val: &Value) -> (ProviderErrorCode, String) {
    let code = val["req_0"]["code"]
        .as_i64()
        .filter(|c| *c != 0 && *c != 200)
        .or_else(|| val["code"].as_i64())
        .unwrap_or(0);
    (
        ProviderErrorCode::Network,
        format!("QQ Music search rejected (code {code})."),
    )
}

fn qq_code_ok(val: &Value) -> bool {
    let outer_ok = match val["code"].as_i64() {
        Some(c) => c == 0 || c == 200,
        None => true,
    };
    let inner_ok = match val["req_0"]["code"].as_i64() {
        Some(c) => c == 0 || c == 200,
        None => true,
    };
    outer_ok && inner_ok
}

fn song_duration_sec(song: &Value) -> Option<f64> {
    song["interval"]
        .as_f64()
        .filter(|d| *d > 0.0)
        .or_else(|| song["duration"].as_f64().map(|ms| ms / 1000.0))
}

fn rank_songs(
    songs: Vec<Value>,
    query_duration_sec: Option<f64>,
    duration_tolerance_sec: f64,
) -> Vec<Value> {
    let target = query_duration_sec.filter(|d| *d > 0.0);
    let mut scored: Vec<(f64, usize, Value)> = songs
        .into_iter()
        .enumerate()
        .map(|(i, song)| {
            let diff = match (song_duration_sec(&song), target) {
                (Some(d), Some(q)) => (d - q).abs(),
                _ => f64::MAX,
            };
            (diff, i, song)
        })
        .collect();

    scored.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });

    let any_within_tolerance = scored
        .iter()
        .any(|(diff, _, _)| *diff <= duration_tolerance_sec);
    scored
        .into_iter()
        .filter(|(diff, _, _)| !any_within_tolerance || *diff <= duration_tolerance_sec)
        .map(|(_, _, song)| song)
        .take(4)
        .collect()
}

fn primary_song_list(val: &Value) -> Vec<Value> {
    val["req_0"]["data"]["body"]["song"]["list"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

async fn lite_fallback_search(
    keyword: &str,
    http: &ProviderHttpClient,
) -> Result<Value, HttpError> {
    let url = env_endpoint("LRC_EMBEDDER_TEST_QQMUSIC_FALLBACK_URL", QQ_FALLBACK_MUSICU_URL);
    let session_body = json!({
        "comm": { "ct": "11", "cv": QQ_COMM },
        "req_0": {
            "module": "music.login.LoginServer",
            "method": "GetSession",
            "param": { "ct": "11", "cv": QQ_COMM }
        }
    });
    let session_val = http
        .post_json_checked(&url, &session_body, &QQ_HEADERS, 8_000)
        .await?;
    let session = session_val["req_0"]["data"]["session"].clone();

    let search_body = json!({
        "comm": { "ct": "11", "cv": QQ_COMM },
        "req_0": {
            "module": "music.search.SearchCgiService",
            "method": "DoSearchForQQMusicLite",
            "param": {
                "searchid": "",
                "remoteplace": "txt.yqq.top",
                "search_type": 0,
                "query": keyword,
                "page_num": 1,
                "num_per_page": 5,
                "highlight": 0,
                "session": session
            }
        }
    });
    http.post_json_checked(&url, &search_body, &QQ_HEADERS, 8_000)
        .await
}

async fn legacy_fallback_search(
    keyword: &str,
    http: &ProviderHttpClient,
) -> Result<Vec<Value>, HttpError> {
    let smartbox_base = env_endpoint("LRC_EMBEDDER_TEST_QQMUSIC_SMARTBOX_URL", QQ_SMARTBOX_URL);
    let smartbox_url = format!(
        "{smartbox_base}?format=json&key={}",
        urlencoding::encode(keyword)
    );
    let smartbox_val = http
        .get_bytes(&smartbox_url, &QQ_HEADERS, 8_000)
        .await?
        .ensure_success()?
        .json_value()?;
    let items = smartbox_val["data"]["song"]["itemlist"]
        .as_array()
        .cloned()
        .unwrap_or_default();

    let play_base = env_endpoint(
        "LRC_EMBEDDER_TEST_QQMUSIC_PLAY_SONG_URL",
        QQ_PLAY_SINGLE_SONG_URL,
    );
    let mut songs = Vec::new();
    for item in items.iter().take(5) {
        let Some(mid) = item["mid"].as_str().filter(|m| !m.is_empty()) else {
            continue;
        };
        let play_url = format!(
            "{play_base}?format=json&songmid={}",
            urlencoding::encode(mid)
        );
        let play_val = http
            .get_bytes(&play_url, &QQ_HEADERS, 8_000)
            .await?
            .ensure_success()?
            .json_value()?;
        if let Some(arr) = play_val["data"].as_array() {
            songs.extend(arr.iter().cloned());
        }
    }
    Ok(songs)
}

struct LyricPayload {
    primary: String,
    trans: Option<String>,
    roma: Option<String>,
    has_word: bool,
}

async fn fetch_lyrics(
    song_id: i64,
    song_mid: &str,
    http: &ProviderHttpClient,
) -> Result<Option<LyricPayload>, HttpError> {
    let musicu_url = env_endpoint("LRC_EMBEDDER_TEST_QQMUSIC_URL", QQ_MUSICU_URL);
    let lrc_body = json!({
        "comm": { "ct": "11", "cv": QQ_COMM },
        "req_0": {
            "module": "music.musichallSong.PlayLyricInfo",
            "method": "GetPlayLyricInfo",
            "param": {
                "songID": song_id,
                "songMID": song_mid,
                "qrc": 1,
                "roma": 1,
                "trans": 1,
                "crypt": 1
            }
        }
    });
    let mut payload: Option<LyricPayload> = None;
    let mut primary_error: Option<HttpError> = None;
    match http
        .post_json_checked(&musicu_url, &lrc_body, &QQ_HEADERS, 8_000)
        .await
    {
        Ok(l_val) => {
            let data = &l_val["req_0"]["data"];
            let qrc_hex = data["lyric"].as_str().unwrap_or("").trim();
            let trans_raw = data["trans"].as_str().map(decode_b64_or_plain).unwrap_or_default();
            let roma_raw = data["roma"].as_str().map(decode_b64_or_plain).unwrap_or_default();

            let decrypted = decode_qqmusic_qrc_hex(qrc_hex).ok();
            let qrc_decoded = decrypted
                .as_deref()
                .map(parse_qq_qrc_xml)
                .unwrap_or_default();
            let has_word = !qrc_decoded.trim().is_empty();
            let primary_raw = if has_word {
                qrc_decoded
            } else {
                match decrypted {
                    // Decrypted but not word-timed: keep it only when it is already LRC.
                    Some(text) if text.trim_start().starts_with('[') => text,
                    Some(_) => String::new(),
                    None => Some(decode_b64_or_plain(qrc_hex))
                        .filter(|s| !is_undecoded_hex(s))
                        .unwrap_or_default(),
                }
            };
            if !primary_raw.trim().is_empty() {
                payload = Some(LyricPayload {
                    primary: primary_raw,
                    trans: Some(trans_raw).filter(|t| !t.trim().is_empty()),
                    roma: Some(roma_raw).filter(|r| !r.trim().is_empty()),
                    has_word,
                });
            }
        }
        Err(e) => {
            if must_fail_fast(&e) {
                return Err(e);
            }
            primary_error = Some(e);
        }
    }

    if payload.is_none() && !song_mid.is_empty() {
        let legacy_base = env_endpoint("LRC_EMBEDDER_TEST_QQMUSIC_LYRIC_URL", QQ_QUERY_LYRIC_URL);
        let legacy_url = format!(
            "{legacy_base}?songmid={}&format=json&nobase64=1",
            urlencoding::encode(song_mid)
        );
        let val = http
            .get_bytes(&legacy_url, &QQ_HEADERS, 8_000)
            .await?
            .ensure_success()?
            .json_value()?;
        let primary_raw = decode_b64_or_plain(val["lyric"].as_str().unwrap_or_default());
        if !primary_raw.trim().is_empty() {
            payload = Some(LyricPayload {
                primary: primary_raw,
                trans: Some(decode_b64_or_plain(val["trans"].as_str().unwrap_or_default()))
                    .filter(|t| !t.trim().is_empty()),
                roma: Some(decode_b64_or_plain(val["roma"].as_str().unwrap_or_default()))
                    .filter(|r| !r.trim().is_empty()),
                has_word: false,
            });
        }
    }

    match (payload, primary_error) {
        (None, Some(err)) => Err(err),
        (payload, _) => Ok(payload),
    }
}

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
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

    let musicu_url = env_endpoint("LRC_EMBEDDER_TEST_QQMUSIC_URL", QQ_MUSICU_URL);
    let search_body = json!({
        "comm": { "ct": "11", "cv": QQ_COMM },
        "req_0": {
            "method": "DoSearchForQQMusicDesktop",
            "module": "music.search.SearchCgiService",
            "param": {
                "query": keyword,
                "num_per_page": 5,
                "page_num": 1,
                "search_type": 0
            }
        }
    });

    // A reachable-but-rejecting endpoint may fall back; its error is kept so that an empty
    // fallback is never reported (or cached) as a genuine "no results".
    let mut pending_error: Option<(ProviderErrorCode, String)> = None;
    let search_val = match http
        .post_json_checked(&musicu_url, &search_body, &QQ_HEADERS, 8_000)
        .await
    {
        Ok(v) => {
            if !qq_code_ok(&v) {
                pending_error = Some(rejected_error(&v));
            }
            v
        }
        Err(e) => {
            if must_fail_fast(&e) {
                return Err(map_regional_err(e));
            }
            pending_error = Some(map_regional_err(e));
            Value::Null
        }
    };

    let mut songs = primary_song_list(&search_val);
    if songs.is_empty() || !qq_code_ok(&search_val) {
        songs = match lite_fallback_search(&keyword, http).await {
            Ok(val) => {
                if !qq_code_ok(&val) {
                    pending_error = Some(rejected_error(&val));
                }
                primary_song_list(&val)
            }
            Err(e) => {
                if must_fail_fast(&e) {
                    return Err(map_regional_err(e));
                }
                pending_error = Some(map_regional_err(e));
                Vec::new()
            }
        };
    }
    if songs.is_empty() {
        songs = legacy_fallback_search(&keyword, http)
            .await
            .map_err(map_regional_err)?;
    }
    if songs.is_empty() {
        if let Some(err) = pending_error {
            return Err(err);
        }
    }

    let ranked = rank_songs(songs, query.duration_sec, duration_tolerance_sec);

    let mut out: Vec<ProviderSearchCandidate> = Vec::new();
    let mut lyric_error: Option<(ProviderErrorCode, String)> = None;
    for song in ranked {
        let song_id = song["id"].as_i64().unwrap_or(0);
        let song_mid = song["mid"].as_str().unwrap_or("").to_string();
        if song_id == 0 && song_mid.is_empty() {
            continue;
        }
        let title = song["name"].as_str().unwrap_or("").to_string();
        let artist = song["singer"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x["name"].as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let album = song["album"]["name"].as_str().unwrap_or("").to_string();
        let dur_sec = song_duration_sec(&song);

        let payload = match fetch_lyrics(song_id, &song_mid, http).await {
            Ok(Some(payload)) => payload,
            Ok(None) => continue,
            Err(e) => {
                if must_fail_fast(&e) {
                    return Err(map_regional_err(e));
                }
                lyric_error = Some(map_regional_err(e));
                continue;
            }
        };

        let assembled = assemble_multilayer_candidate(
            &payload.primary,
            payload.trans.as_deref(),
            payload.roma.as_deref(),
        );
        let cand = build_evaluated_candidate(
            EvaluatedCandidateDraft {
                id: format!("qqmusic:{song_id}"),
                provider: ProviderId::Qqmusic,
                title,
                artist,
                album,
                duration_sec: dur_sec,
                raw_lyrics: assembled.raw_lyrics,
                layers: Some(assembled.layers),
                attribution: Some(ProviderAttribution {
                    display_name: "QQ Music".to_string(),
                    url: Some(format!("https://y.qq.com/n/ryqq/songDetail/{song_mid}")),
                }),
                source_url: Some(format!("https://y.qq.com/n/ryqq/songDetail/{song_mid}")),
                video_id: None,
                credit_notes: Some(assembled.credit_notes),
                explicit_lyric_type: if payload.has_word {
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
