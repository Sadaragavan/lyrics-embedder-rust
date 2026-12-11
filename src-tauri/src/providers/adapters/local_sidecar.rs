use std::fs;
use std::path::Path;

use crate::audio::path_auth::derive_sidecar_lrc_path;
use crate::lyrics::{extract_line_roles, parse_lyrics};
use crate::types::LocalSidecarCandidate;

pub fn read_local_sidecar(audio_file_path: &Path) -> Option<LocalSidecarCandidate> {
    let sidecar_path = derive_sidecar_lrc_path(audio_file_path);
    if !sidecar_path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(&sidecar_path).ok()?;
    if raw.trim().is_empty() {
        return None;
    }
    let doc = parse_lyrics(&raw);
    let roles = extract_line_roles(&doc);
    Some(LocalSidecarCandidate {
        file_path: sidecar_path.to_string_lossy().to_string(),
        raw_lyrics: raw,
        document: doc,
        layers: None,
        line_roles: Some(roles),
    })
}
