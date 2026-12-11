use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::lyrics::{
    assemble_multilayer_candidate, build_evaluated_candidate, format_lrc_timestamp,
    format_word_timestamp, EvaluatedCandidateDraft,
};
use crate::providers::http_client::ProviderHttpClient;
use crate::types::{
    LyricType, ProviderAttribution, ProviderErrorCode, ProviderId, ProviderSearchQuery,
};

use super::{map_http_err, ProviderResult};

const LIMUSIC_DEFAULT_BASE_URL: &str = "https://lyrics.limusic.app";
const LIMUSIC_USER_AGENT: &str = "LyricsEmbedder4/0.1.0 (lookup-only)";
static VIDEO_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{1,32}$").unwrap());

#[derive(Debug, Deserialize)]
struct LimusicWord {
    text: Option<String>,
    start_ms: Option<i64>,
    #[allow(dead_code)]
    end_ms: Option<i64>,
    #[allow(dead_code)]
    bg: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct LimusicLine {
    time_ms: Option<i64>,
    text: Option<String>,
    #[allow(dead_code)]
    agent: Option<String>,
    romanized: Option<String>,
    translation: Option<String>,
    words: Option<Vec<LimusicWord>>,
}

#[derive(Debug, Deserialize)]
struct LimusicAnswer {
    origin: Option<String>,
    #[allow(dead_code)]
    revision: Option<serde_json::Value>,
    authors: Option<Vec<String>>,
    video_id: Option<String>,
    instrumental: Option<bool>,
    #[allow(dead_code)]
    singers: Option<Vec<String>>,
    lines: Option<Vec<LimusicLine>>,
}

fn format_limusic_credit(origin: Option<&str>, authors: Option<&[String]>) -> String {
    let mut credit = "Limusic".to_string();
    if let Some(auth_list) = authors {
        let valid: Vec<&str> = auth_list
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(5)
            .collect();
        if !valid.is_empty() {
            credit.push_str(" · ");
            credit.push_str(&valid.join(", "));
        }
    }
    if let Some(orig) = origin.map(|s| s.trim().to_ascii_lowercase()) {
        let label = match orig.as_str() {
            "unison" => Some("Unison"),
            "boidu" => Some("Boidu"),
            "lyricsplus" => Some("LyricsPlus"),
            _ => None,
        };
        if let Some(l) = label {
            credit.push_str(&format!(" (via {l})"));
        }
    }
    credit
}

pub async fn search(
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    http: &ProviderHttpClient,
) -> ProviderResult {
    let Some(video_id) = query.youtube_video_id.as_deref().map(str::trim) else {
        return Ok((Vec::new(), false));
    };
    if !VIDEO_ID_RE.is_match(video_id) {
        return Ok((Vec::new(), false));
    }

    let base = std::env::var("LRC_EMBEDDER_TEST_LIMUSIC_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| LIMUSIC_DEFAULT_BASE_URL.to_string());
    let base_clean = base.trim_end_matches('/');

    let mut url = format!("{base_clean}/v1/lyrics/{video_id}");
    if let Some(dur) = query.duration_sec.filter(|d| *d > 0.0) {
        let secs = dur.round() as i64;
        url = format!(
            "{url}?title={}&artist={}&duration={secs}",
            urlencoding::encode(&query.title),
            urlencoding::encode(&query.artist)
        );
    }

    let resp = http
        .get_bytes(&url, &[("User-Agent", LIMUSIC_USER_AGENT)], 2_000)
        .await
        .map_err(map_http_err)?;

    if resp.status == 404 {
        return Ok((Vec::new(), false));
    }
    if !(200..300).contains(&resp.status) {
        return Err((
            ProviderErrorCode::Network,
            format!("Limusic HTTP status {}", resp.status),
        ));
    }

    let answer: LimusicAnswer = serde_json::from_slice(&resp.body).map_err(|e| {
        (
            ProviderErrorCode::ParseError,
            format!("Invalid Limusic JSON response: {e}"),
        )
    })?;

    if answer.instrumental == Some(true) {
        return Ok((Vec::new(), true));
    }

    let Some(lines) = answer.lines else {
        return Ok((Vec::new(), false));
    };
    if lines.is_empty() {
        return Ok((Vec::new(), false));
    }

    let mut primary_lines = Vec::new();
    let mut trans_lines = Vec::new();
    let mut roma_lines = Vec::new();
    let mut has_real_word_timings = false;

    for line in &lines {
        let time_ms = line.time_ms.unwrap_or(0).max(0);
        let prefix = format_lrc_timestamp(time_ms);

        let primary_body = if let Some(words) = &line.words {
            let timed_words: Vec<&LimusicWord> =
                words.iter().filter(|w| w.start_ms.is_some()).collect();
            if !timed_words.is_empty() {
                has_real_word_timings = true;
                words
                    .iter()
                    .map(|w| {
                        let txt = w.text.as_deref().unwrap_or("");
                        if let Some(sms) = w.start_ms {
                            format!("{}{}", format_word_timestamp(sms), txt)
                        } else {
                            txt.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("")
            } else {
                line.text.as_deref().unwrap_or("").to_string()
            }
        } else {
            line.text.as_deref().unwrap_or("").to_string()
        };

        primary_lines.push(format!("{prefix}{}", primary_body.trim_end()));
        if let Some(tr) = line.translation.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            trans_lines.push(format!("{prefix}{tr}"));
        }
        if let Some(ro) = line.romanized.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            roma_lines.push(format!("{prefix}{ro}"));
        }
    }

    let primary_raw = primary_lines.join("\n");
    if primary_raw.trim().is_empty() {
        return Ok((Vec::new(), false));
    }
    let tr_opt = if trans_lines.is_empty() {
        None
    } else {
        Some(trans_lines.join("\n"))
    };
    let ro_opt = if roma_lines.is_empty() {
        None
    } else {
        Some(roma_lines.join("\n"))
    };

    let assembled = assemble_multilayer_candidate(
        &primary_raw,
        tr_opt.as_deref(),
        ro_opt.as_deref(),
    );

    let credit = format_limusic_credit(answer.origin.as_deref(), answer.authors.as_deref());
    let unsure = query.youtube_match_confidence.as_deref() == Some("unsure");

    let mut check_reasons = Vec::new();
    let force_likely = if unsure {
        check_reasons.push("Unsure YouTube Music video ID match".to_string());
        Some(false)
    } else {
        None
    };

    let cand = build_evaluated_candidate(
        EvaluatedCandidateDraft {
            id: format!("limusic:{video_id}"),
            provider: ProviderId::Limusic,
            title: query.title.clone(),
            artist: query.artist.clone(),
            album: query.album.clone().unwrap_or_default(),
            duration_sec: query.duration_sec,
            raw_lyrics: assembled.raw_lyrics,
            layers: Some(assembled.layers),
            attribution: Some(ProviderAttribution {
                display_name: credit,
                url: None,
            }),
            source_url: None,
            video_id: answer.video_id.or_else(|| Some(video_id.to_string())),
            credit_notes: None,
            explicit_lyric_type: Some(if has_real_word_timings {
                LyricType::Word
            } else {
                LyricType::Synced
            }),
            override_check_reasons: check_reasons,
            force_likely_match: force_likely,
        },
        query,
        duration_tolerance_sec,
    );

    Ok((vec![cand], false))
}
