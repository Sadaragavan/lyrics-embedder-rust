use std::sync::LazyLock;

use base64::Engine as _;
use md5::{Digest, Md5};
use regex::Regex;
use serde_json::Value;

use crate::lyrics::{
    assemble_multilayer_candidate, build_evaluated_candidate, format_lrc_timestamp,
    format_word_timestamp, has_word_timestamps, EvaluatedCandidateDraft,
};
use crate::providers::http_client::{HttpError, ProviderHttpClient};
use crate::providers::qrc_crypto::decode_kugou_krc_bytes;
use crate::types::{
    LyricType, ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchCandidate,
    ProviderSearchQuery,
};

use super::{env_endpoint as endpoint, map_http_err, ProviderResult};

const KUGOU_SEARCH_URL: &str = "https://lyrics.kugou.com/search";
const KUGOU_DOWNLOAD_URL: &str = "https://lyrics.kugou.com/download";
const KUGOU_COMPLEXSEARCH_URL: &str = "https://complexsearch.kugou.com/v2/search/song";
const KUGOU_KRCS_URL: &str = "https://krcs.kugou.com/search";
const KUGOU_SIGN_SALT: &str = "NVPh5oo715zSCg0FQv3fJ2WvJ0n";
const KUGOU_WEB_UA: &str = "Mozilla/5.0";
const KUGOU_MOBILE_UA: &str =
    "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Mobile Safari/537.36";

static KRC_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(\d+),(\d+)\](.*)$").unwrap());
static KRC_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(\d+),(\d+),\d+>([^<]*)").unwrap());
static KRC_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
static KRC_LANG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[language:([^\]]+)\]$").unwrap());

fn sign_kugou_params(params: &[(&str, String)]) -> String {
    let mut sorted: Vec<&(&str, String)> = params.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let joined = sorted
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let mut hasher = Md5::new();
    hasher.update(format!("{joined}{KUGOU_SIGN_SALT}").as_bytes());
    hex::encode(hasher.finalize())
}

pub fn parse_kugou_krc_text(krc_text: &str) -> (String, Option<String>, Option<String>, Vec<i64>) {
    let mut primary_lines = Vec::new();
    let mut line_times = Vec::new();
    let mut language_blocks: Vec<Value> = Vec::new();

    for raw_line in krc_text.replace("\r\n", "\n").split('\n') {
        let trimmed = raw_line.trim();
        if let Some(lcap) = KRC_LANG_RE.captures(trimmed) {
            if let Ok(decoded_bytes) = base64::engine::general_purpose::STANDARD.decode(lcap[1].trim())
            {
                if let Ok(json_val) = serde_json::from_slice::<Value>(&decoded_bytes) {
                    language_blocks.push(json_val);
                }
            }
            continue;
        }

        let Some(caps) = KRC_LINE_RE.captures(trimmed) else {
            continue;
        };
        let line_ms: i64 = caps[1].parse().unwrap_or(0);
        let body = &caps[3];
        let mut word_buf = String::new();
        for wc in KRC_WORD_RE.captures_iter(body) {
            let rel_ms: i64 = wc[1].parse().unwrap_or(0);
            let abs_ms = line_ms + rel_ms;
            word_buf.push_str(&format!("{}{}", format_word_timestamp(abs_ms), &wc[3]));
        }
        line_times.push(line_ms);
        if !word_buf.is_empty() {
            primary_lines.push(format!("{}{}", format_lrc_timestamp(line_ms), word_buf));
        } else {
            let plain = KRC_TAG_RE.replace_all(body, "");
            primary_lines.push(format!("{}{}", format_lrc_timestamp(line_ms), plain.trim()));
        }
    }

    let mut trans_raw: Option<String> = None;
    let mut roma_raw: Option<String> = None;
    for json_val in language_blocks {
        let Some(content) = json_val["content"].as_array() else {
            continue;
        };
        for entry in content {
            let kind = entry["type"].as_i64().unwrap_or(-1);
            let Some(arr) = entry["lyricContent"].as_array() else {
                continue;
            };
            let lines: Vec<String> = arr
                .iter()
                .enumerate()
                .filter_map(|(i, row)| {
                    let ts = line_times.get(i).copied().unwrap_or(0);
                    let txt = row
                        .as_array()
                        .map(|tokens| {
                            tokens
                                .iter()
                                .filter_map(|t| t.as_str())
                                .collect::<Vec<_>>()
                                .join("")
                        })
                        .or_else(|| row.as_str().map(str::to_string))?;
                    if txt.trim().is_empty() {
                        None
                    } else {
                        Some(format!("{}{}", format_lrc_timestamp(ts), txt.trim()))
                    }
                })
                .collect();
            if !lines.is_empty() {
                if kind == 1 {
                    trans_raw = Some(lines.join("\n"));
                } else if kind == 0 {
                    roma_raw = Some(lines.join("\n"));
                }
            }
        }
    }

    (primary_lines.join("\n"), trans_raw, roma_raw, line_times)
}

fn decode_payload(bytes: &[u8]) -> Option<(String, Option<String>, Option<String>)> {
    if bytes.starts_with(b"krc1") {
        let text = decode_kugou_krc_bytes(bytes).ok()?;
        let (primary, trans, roma, _) = parse_kugou_krc_text(&text);
        Some((primary, trans, roma))
    } else {
        String::from_utf8(bytes.to_vec()).ok().map(|t| (t, None, None))
    }
}

async fn fetch_search_candidates(
    url: &str,
    http: &ProviderHttpClient,
) -> Result<Vec<Value>, (ProviderErrorCode, String)> {
    let resp = http
        .get_bytes(url, &[("User-Agent", KUGOU_WEB_UA)], 8_000)
        .await
        .and_then(|r| r.ensure_success())
        .map_err(map_http_err)?;
    let val = resp.json_value().map_err(map_http_err)?;
    Ok(val["candidates"].as_array().cloned().unwrap_or_default())
}

async fn complexsearch_candidates(
    keyword: &str,
    http: &ProviderHttpClient,
) -> Result<Vec<Value>, (ProviderErrorCode, String)> {
    let params: Vec<(&str, String)> = vec![
        ("keyword", keyword.to_string()),
        ("page", "1".to_string()),
        ("pagesize", "30".to_string()),
        ("bitrate", "0".to_string()),
        ("isfuzzy", "0".to_string()),
        ("tag", "1".to_string()),
        ("share_token", String::new()),
    ];
    let signature = sign_kugou_params(&params);
    let query_string = params
        .iter()
        .map(|(k, v)| format!("{k}={}", urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let base = endpoint("LRC_EMBEDDER_TEST_KUGOU_COMPLEXSEARCH_URL", KUGOU_COMPLEXSEARCH_URL);
    let url = format!("{base}?{query_string}&signature={signature}");

    let resp = http
        .get_bytes(&url, &[("User-Agent", KUGOU_MOBILE_UA)], 8_000)
        .await
        .and_then(|r| r.ensure_success())
        .map_err(map_http_err)?;
    let val = resp.json_value().map_err(map_http_err)?;
    let lists = val["data"]["lists"]
        .as_array()
        .or_else(|| val["data"]["song_list"].as_array())
        .cloned()
        .unwrap_or_default();

    let krcs_base = endpoint("LRC_EMBEDDER_TEST_KUGOU_KRCS_URL", KUGOU_KRCS_URL);
    let mut out = Vec::new();
    let mut hash_error: Option<HttpError> = None;
    for item in lists.iter().take(5) {
        let Some(hash) = item["FileHash"]
            .as_str()
            .or_else(|| item["file_hash"].as_str())
            .filter(|h| !h.is_empty())
        else {
            continue;
        };
        let krcs_url = format!(
            "{krcs_base}?ver=1&man=yes&client=mobi&hash={}",
            urlencoding::encode(hash)
        );
        let reply = http
            .get_bytes(&krcs_url, &[("User-Agent", KUGOU_MOBILE_UA)], 8_000)
            .await
            .and_then(|r| r.ensure_success())
            .and_then(|r| r.json_value());
        match reply {
            Ok(val) => {
                if let Some(cands) = val["candidates"].as_array() {
                    out.extend(cands.iter().cloned());
                }
            }
            Err(e) if e.is_transport_failure() => return Err(map_http_err(e)),
            Err(e) => hash_error = Some(e),
        }
    }
    match hash_error {
        Some(e) if out.is_empty() => Err(map_http_err(e)),
        _ => Ok(out),
    }
}

fn rank_candidates(
    items: Vec<Value>,
    query_duration_sec: Option<f64>,
    duration_tolerance_sec: f64,
) -> Vec<Value> {
    let target = query_duration_sec.filter(|d| *d > 0.0);
    let mut scored: Vec<(f64, usize, Value)> = items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let dur_sec = item["duration"].as_f64().map(|ms| ms / 1000.0);
            let diff = match (dur_sec, target) {
                (Some(d), Some(q)) => (d - q).abs(),
                _ => f64::MAX,
            };
            (diff, i, item)
        })
        .collect();

    scored.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });

    let any_within_tolerance = scored.iter().any(|(diff, _, _)| *diff <= duration_tolerance_sec);
    scored
        .into_iter()
        .filter(|(diff, _, _)| !any_within_tolerance || *diff <= duration_tolerance_sec)
        .map(|(_, _, item)| item)
        .take(4)
        .collect()
}

async fn download_payload(
    download_base: &str,
    cid: &str,
    accesskey: &str,
    fmt: &str,
    http: &ProviderHttpClient,
) -> Result<Option<Vec<u8>>, HttpError> {
    let dl_url = format!(
        "{download_base}?ver=1&client=pc&id={}&accesskey={}&fmt={fmt}&charset=utf8",
        urlencoding::encode(cid),
        urlencoding::encode(accesskey)
    );
    let dl_resp = http
        .get_bytes(&dl_url, &[("User-Agent", KUGOU_WEB_UA)], 8_000)
        .await?
        .ensure_success()?;
    let dl_json = dl_resp.json_value()?;
    // Both `krc1` and plain LRC (`contenttype == 2`) bodies arrive Base64-encoded.
    Ok(dl_json["content"].as_str().and_then(|content| {
        base64::engine::general_purpose::STANDARD
            .decode(content.trim())
            .ok()
    }))
}

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    http: &ProviderHttpClient,
) -> ProviderResult {
    let title = query.query_text.as_deref().unwrap_or(&query.title).trim();
    let artist = query.artist_text.as_deref().unwrap_or(&query.artist).trim();
    let keyword = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist} - {title}")
    };
    if keyword.trim().is_empty() {
        return Ok((Vec::new(), false));
    }

    let dur_ms = query
        .duration_sec
        .filter(|&d| d > 0.0)
        .map(|d| (d * 1000.0).round() as i64)
        .unwrap_or(0);

    let search_base = endpoint("LRC_EMBEDDER_TEST_KUGOU_SEARCH_URL", KUGOU_SEARCH_URL);
    let encoded_keyword = urlencoding::encode(&keyword);
    let mut raw_candidates = fetch_search_candidates(
        &format!("{search_base}?ver=1&man=yes&client=pc&keyword={encoded_keyword}&duration={dur_ms}"),
        http,
    )
    .await?;
    if raw_candidates.is_empty() && dur_ms > 0 {
        raw_candidates = fetch_search_candidates(
            &format!("{search_base}?ver=1&man=yes&client=pc&keyword={encoded_keyword}"),
            http,
        )
        .await?;
    }
    if raw_candidates.is_empty() {
        raw_candidates = complexsearch_candidates(&keyword, http).await?;
    }

    let ranked = rank_candidates(raw_candidates, query.duration_sec, duration_tolerance_sec);
    let download_base = endpoint("LRC_EMBEDDER_TEST_KUGOU_DOWNLOAD_URL", KUGOU_DOWNLOAD_URL);

    let mut out: Vec<ProviderSearchCandidate> = Vec::new();
    let mut download_error: Option<HttpError> = None;
    for item in ranked {
        let Some(cid) = item["id"].as_str() else {
            continue;
        };
        let Some(accesskey) = item["accesskey"].as_str() else {
            continue;
        };

        let mut payload: Option<(String, Option<String>, Option<String>)> = None;
        for fmt in ["krc", "lrc"] {
            let bytes = match download_payload(&download_base, cid, accesskey, fmt, http).await {
                Ok(Some(bytes)) => bytes,
                Ok(None) => continue,
                Err(e) if e.is_transport_failure() => return Err(map_http_err(e)),
                Err(e) => {
                    download_error = Some(e);
                    continue;
                }
            };
            if let Some(decoded) = decode_payload(&bytes) {
                if !decoded.0.trim().is_empty() {
                    payload = Some(decoded);
                    break;
                }
            }
        }
        let Some((primary_raw, trans_raw, roma_raw)) = payload else {
            continue;
        };

        let assembled = assemble_multilayer_candidate(
            &primary_raw,
            trans_raw.as_deref(),
            roma_raw.as_deref(),
        );
        let dur_sec = item["duration"].as_f64().map(|ms| ms / 1000.0);
        let has_word = has_word_timestamps(&primary_raw);

        out.push(build_evaluated_candidate(
            EvaluatedCandidateDraft {
                id: format!("kugou:{cid}"),
                provider: ProviderId::Kugou,
                title: item["song"].as_str().unwrap_or(&query.title).to_string(),
                artist: item["singer"].as_str().unwrap_or(&query.artist).to_string(),
                album: query.album.clone().unwrap_or_default(),
                duration_sec: dur_sec,
                raw_lyrics: assembled.raw_lyrics,
                layers: Some(assembled.layers),
                attribution: Some(ProviderAttribution {
                    display_name: "Kugou Music".to_string(),
                    url: None,
                }),
                source_url: None,
                video_id: None,
                credit_notes: Some(assembled.credit_notes),
                explicit_lyric_type: if has_word { Some(LyricType::Word) } else { None },
                override_check_reasons: Vec::new(),
                force_likely_match: None,
            },
            query,
            duration_tolerance_sec,
        ));
    }

    match download_error {
        Some(e) if out.is_empty() => Err(map_http_err(e)),
        _ => Ok((out, false)),
    }
}
