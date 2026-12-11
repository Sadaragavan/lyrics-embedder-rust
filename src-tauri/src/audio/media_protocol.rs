use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use http::{header, Method, Request, Response, StatusCode};

use super::path_auth::{authorize_audio_path, detect_audio_format};
use crate::logging;
use crate::types::AudioFormat;

const MAX_OPEN_ENDED_RANGE_BYTES: u64 = 4 * 1024 * 1024;

fn mime_for_format(fmt: AudioFormat) -> &'static str {
    match fmt {
        AudioFormat::Flac => "audio/flac",
        AudioFormat::Opus => "audio/ogg",
        AudioFormat::M4a => "audio/mp4",
        AudioFormat::Mp3 => "audio/mpeg",
        AudioFormat::Wav => "audio/wav",
    }
}

fn parse_single_range(range_header: &str, total: u64) -> Option<(u64, u64)> {
    let spec = range_header.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 || total == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.is_empty() {
        start
            .saturating_add(MAX_OPEN_ENDED_RANGE_BYTES.saturating_sub(1))
            .min(total - 1)
    } else {
        let e: u64 = end_s.parse().ok()?;
        if e < start {
            return None;
        }
        e.min(total - 1)
    };
    Some((start, end))
}

fn with_media_cors(builder: http::response::Builder) -> http::response::Builder {
    builder
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
        .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Range")
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "Content-Length, Content-Range, Accept-Ranges",
        )
}

pub fn handle_media_request(
    req: &Request<Vec<u8>>,
    resolved_track_path: Option<&Path>,
    allowed_folders: &[String],
) -> Response<Vec<u8>> {
    let empty_resp = |status: StatusCode| {
        with_media_cors(Response::builder().status(status))
            .body(Vec::new())
            .unwrap_or_default()
    };

    if req.method() == Method::OPTIONS {
        return empty_resp(StatusCode::NO_CONTENT);
    }

    if req.method() != Method::GET && req.method() != Method::HEAD {
        return empty_resp(StatusCode::METHOD_NOT_ALLOWED);
    }

    let Some(raw_path) = resolved_track_path else {
        return empty_resp(StatusCode::NOT_FOUND);
    };

    let Ok(auth_path) = authorize_audio_path(raw_path, allowed_folders) else {
        logging::warn(
            "media",
            &format!("Denied unauthorized media path: {}", raw_path.display()),
        );
        return empty_resp(StatusCode::FORBIDDEN);
    };

    let Some(fmt) = detect_audio_format(&auth_path) else {
        logging::warn(
            "media",
            &format!("Unsupported media extension: {}", auth_path.display()),
        );
        return empty_resp(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    };
    let mime = mime_for_format(fmt);

    let Ok(mut file) = File::open(&auth_path) else {
        logging::warn("media", &format!("Audio file missing: {}", auth_path.display()));
        return empty_resp(StatusCode::NOT_FOUND);
    };
    let Ok(meta) = file.metadata() else {
        logging::error(
            "media",
            &format!("Failed reading audio file metadata: {}", auth_path.display()),
        );
        return empty_resp(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let total = meta.len();

    if let Some(range_val) = req
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
    {
        let Some((start, end)) = parse_single_range(range_val, total) else {
            return with_media_cors(
                Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{total}")),
            )
            .body(Vec::new())
            .unwrap_or_default();
        };
        let len = (end - start + 1) as usize;
        let mut buf = Vec::new();
        if req.method() == Method::GET {
            buf.resize(len, 0);
            if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(&mut buf).is_err() {
                logging::error(
                    "media",
                    &format!("Range read failed for {}", auth_path.display()),
                );
                return empty_resp(StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
        return with_media_cors(
            Response::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_LENGTH, len.to_string())
                .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{total}")),
        )
        .body(buf)
        .unwrap_or_default();
    }

    let mut body = Vec::new();
    if req.method() == Method::GET && file.read_to_end(&mut body).is_err() {
        logging::error(
            "media",
            &format!("Full stream read failed for {}", auth_path.display()),
        );
        return empty_resp(StatusCode::INTERNAL_SERVER_ERROR);
    }

    with_media_cors(
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, total.to_string()),
    )
    .body(body)
    .unwrap_or_default()
}
