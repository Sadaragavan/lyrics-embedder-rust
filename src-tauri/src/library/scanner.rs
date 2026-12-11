use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::audio::path_auth::{
    compute_track_id, derive_sidecar_lrc_path, detect_audio_format, is_file_writable,
    is_temp_artifact_name, normalize_path_for_compare,
};
use crate::audio::taglib_handler::read_audio_tags;
use crate::lyrics::{attach_line_roles, parse_lyrics};
use crate::persistence::LayerRecordStore;
use crate::types::{
    AudioFormat, LibraryScanStats, LyricDocument, LyricSourceKind, LyricStatusBadge, LyricType,
    TrackInfo,
};

fn modified_ms(path: &Path) -> Option<i64> {
    let meta = fs::metadata(path).ok()?;
    let dur = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(dur.as_millis() as i64)
}

fn collect_audio_files_recursive(dir: &Path, out: &mut Vec<(PathBuf, PathBuf)>, root: &Path, depth: usize) {
    if depth > 16 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if is_temp_artifact_name(&name) {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_audio_files_recursive(&p, out, root, depth + 1);
        } else if ft.is_file() && detect_audio_format(&p).is_some() {
            out.push((p, root.to_path_buf()));
        }
    }
}

pub fn build_track_info(
    file_path: &Path,
    folder_path: &Path,
    layer_records: &LayerRecordStore,
    existing: Option<&TrackInfo>,
) -> anyhow::Result<TrackInfo> {
    let meta = fs::metadata(file_path)?;
    let size_bytes = meta.len();
    let mtime_ms = modified_ms(file_path).unwrap_or(0);
    let sidecar_path = derive_sidecar_lrc_path(file_path);
    let sidecar_exists = sidecar_path.is_file();
    let sidecar_mtime = if sidecar_exists {
        modified_ms(&sidecar_path)
    } else {
        None
    };

    let tag_res = read_audio_tags(file_path)?;
    let sidecar_raw = if sidecar_exists {
        fs::read_to_string(&sidecar_path).ok()
    } else {
        None
    };

    let embedded_nonempty = tag_res
        .embedded_lyrics_raw
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let sidecar_nonempty = sidecar_raw.as_deref().is_some_and(|s| !s.trim().is_empty());

    let embedded_doc = tag_res
        .embedded_lyrics_raw
        .as_deref()
        .map(parse_lyrics)
        .unwrap_or_else(|| parse_lyrics(""));
    let sidecar_doc = sidecar_raw
        .as_deref()
        .map(parse_lyrics)
        .unwrap_or_else(|| parse_lyrics(""));

    let (chosen_raw, base_doc, source) = if tag_res.format == AudioFormat::Wav {
        let src = if sidecar_nonempty {
            LyricSourceKind::Sidecar
        } else {
            LyricSourceKind::None
        };
        (sidecar_raw.clone().unwrap_or_default(), sidecar_doc, src)
    } else if embedded_nonempty && sidecar_nonempty {
        // Choose higher lyric precision (word > synced > plain); prefer embedded on tie.
        if sidecar_doc.lyric_type > embedded_doc.lyric_type {
            (
                sidecar_raw.clone().unwrap_or_default(),
                sidecar_doc,
                LyricSourceKind::Both,
            )
        } else {
            (
                tag_res.embedded_lyrics_raw.clone().unwrap_or_default(),
                embedded_doc,
                LyricSourceKind::Both,
            )
        }
    } else if embedded_nonempty {
        (
            tag_res.embedded_lyrics_raw.clone().unwrap_or_default(),
            embedded_doc,
            LyricSourceKind::Embedded,
        )
    } else if sidecar_nonempty {
        (
            sidecar_raw.clone().unwrap_or_default(),
            sidecar_doc,
            LyricSourceKind::Sidecar,
        )
    } else {
        (
            String::new(),
            LyricDocument {
                lyric_type: LyricType::Empty,
                lines: Vec::new(),
                metadata: Vec::new(),
                offset_applied_ms: 0,
            },
            LyricSourceKind::None,
        )
    };

    let fp_str = file_path.to_string_lossy().to_string();
    let (saved_roles, role_status) = if base_doc.lines.is_empty() {
        (None, None)
    } else {
        let (r, st) = layer_records.resolve_for_track(&fp_str, &chosen_raw, &base_doc);
        (r, Some(st))
    };

    let active_lyrics = if let Some(ref roles) = saved_roles {
        attach_line_roles(&base_doc, roles)
    } else {
        base_doc
    };

    let read_only = !is_file_writable(file_path);

    Ok(TrackInfo {
        id: compute_track_id(file_path),
        file_path: fp_str,
        file_name: file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string(),
        folder_path: folder_path.to_string_lossy().to_string(),
        format: tag_res.format,
        file_size_bytes: size_bytes,
        modified_at_ms: mtime_ms,
        sidecar_modified_at_ms: sidecar_mtime,
        metadata: tag_res.metadata,
        embedded_lyrics_raw: tag_res.embedded_lyrics_raw,
        extra_lyric_tags: tag_res.extra_lyric_tags.clone(),
        sidecar_lrc_path: if sidecar_exists {
            Some(sidecar_path.to_string_lossy().to_string())
        } else {
            None
        },
        sidecar_lyrics_raw: sidecar_raw,
        status: LyricStatusBadge {
            lyric_type: active_lyrics.lyric_type,
            source,
            has_embedded: embedded_nonempty,
            has_sidecar: sidecar_nonempty,
            extra_tag_count: tag_res.extra_lyric_tags.len(),
        },
        active_lyrics,
        is_read_only: Some(read_only),
        saved_line_roles: saved_roles,
        layer_role_status: role_status,
        ambiguous_role_options: None,
        youtube_video_id: existing.and_then(|e| e.youtube_video_id.clone()),
        youtube_match_confidence: existing.and_then(|e| e.youtube_match_confidence.clone()),
        youtube_match_confirmed: existing.and_then(|e| e.youtube_match_confirmed.clone()),
    })
}

pub fn scan_library_folders(
    folders: &[String],
    existing_tracks: &[TrackInfo],
    layer_records: &LayerRecordStore,
    force_full: bool,
) -> (Vec<TrackInfo>, LibraryScanStats) {
    let mut existing_by_path: HashMap<String, &TrackInfo> = HashMap::new();
    for t in existing_tracks {
        existing_by_path.insert(normalize_path_for_compare(Path::new(&t.file_path)), t);
    }

    let mut discovered: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut seen_paths = HashSet::new();

    for folder in folders {
        let fp = PathBuf::from(folder);
        let mut found = Vec::new();
        collect_audio_files_recursive(&fp, &mut found, &fp, 0);
        for (file_p, root_p) in found {
            let key = normalize_path_for_compare(&file_p);
            if seen_paths.insert(key) {
                discovered.push((file_p, root_p));
            }
        }
    }

    let mut tracks = Vec::with_capacity(discovered.len());
    let mut added = 0usize;
    let mut updated = 0usize;
    let mut re_read = 0usize;

    for (file_p, root_p) in &discovered {
        let key = normalize_path_for_compare(file_p);
        let prev = existing_by_path.get(&key).copied();
        let sidecar_p = derive_sidecar_lrc_path(file_p);
        let cur_mtime = modified_ms(file_p).unwrap_or(0);
        let cur_size = fs::metadata(file_p).map(|m| m.len()).unwrap_or(0);
        let cur_sc_mtime = if sidecar_p.is_file() {
            modified_ms(&sidecar_p)
        } else {
            None
        };

        if !force_full {
            if let Some(ex) = prev {
                if ex.modified_at_ms == cur_mtime
                    && ex.file_size_bytes == cur_size
                    && ex.sidecar_modified_at_ms == cur_sc_mtime
                {
                    let mut cached = ex.clone();
                    cached.is_read_only = Some(!is_file_writable(file_p));
                    tracks.push(cached);
                    continue;
                }
            }
        }

        re_read += 1;
        if let Ok(track) = build_track_info(file_p, root_p, layer_records, prev) {
            if prev.is_some() {
                updated += 1;
            } else {
                added += 1;
            }
            tracks.push(track);
        }
    }

    let removed = existing_tracks
        .iter()
        .filter(|t| !seen_paths.contains(&normalize_path_for_compare(Path::new(&t.file_path))))
        .count();

    let stats = LibraryScanStats {
        scanned: tracks.len(),
        updated,
        added,
        removed,
        re_read,
    };
    (tracks, stats)
}
