use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::types::AudioFormat;

pub fn is_temp_artifact_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.starts_with('.')
        || lower.starts_with("~$")
        || lower.contains(".tmp.")
        || lower.ends_with(".tmp")
        || lower.ends_with(".bak")
        || lower.ends_with(".part")
        || lower.ends_with(".crdownload")
}

#[cfg(target_os = "windows")]
pub fn normalize_path_for_compare(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped.trim_end_matches('\\').to_ascii_lowercase()
}

#[cfg(not(target_os = "windows"))]
pub fn normalize_path_for_compare(p: &Path) -> String {
    let s = p.to_string_lossy();
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() && s.starts_with('/') {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn compute_track_id(file_path: &Path) -> String {
    let norm = normalize_path_for_compare(file_path);
    let mut h = Sha256::new();
    h.update(norm.as_bytes());
    hex::encode(&h.finalize()[..16])
}

pub fn detect_audio_format(file_path: &Path) -> Option<AudioFormat> {
    file_path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(AudioFormat::from_extension)
}

pub fn deduplicate_folders(folders: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in folders {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let pb = PathBuf::from(trimmed);
        let key = normalize_path_for_compare(&pb);
        if seen.insert(key) {
            out.push(pb.to_string_lossy().to_string());
        }
    }
    out
}

pub fn authorize_audio_path(file_path: &Path, allowed_folders: &[String]) -> Result<PathBuf, String> {
    let Some(name) = file_path.file_name().and_then(|n| n.to_str()) else {
        return Err("Invalid file path.".to_string());
    };
    if is_temp_artifact_name(name) {
        return Err(format!("Temporary or backup file is not allowed: {name}"));
    }
    if detect_audio_format(file_path).is_none() {
        return Err(format!("Unsupported audio extension: {name}"));
    }

    let real_file = fs::canonicalize(file_path)
        .map_err(|_| format!("Audio file is inaccessible: {}", file_path.display()))?;
    if !real_file.is_file() {
        return Err("Target path is not a regular file.".to_string());
    }

    if real_file.file_name().and_then(|name| name.to_str()).is_none_or(is_temp_artifact_name)
        || detect_audio_format(&real_file).is_none()
    {
        return Err("Resolved audio path has an unsupported or temporary file name.".to_string());
    }
    for folder in allowed_folders {
        let Ok(real_folder) = fs::canonicalize(folder) else {
            continue;
        };
        if real_folder.is_dir() && real_file.starts_with(&real_folder) {
            return Ok(real_file);
        }
    }

    Err("Access denied: file is outside authorized library folders.".to_string())
}

pub fn derive_sidecar_lrc_path(audio_path: &Path) -> PathBuf {
    audio_path.with_extension("lrc")
}

pub fn is_file_writable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.permissions().readonly() {
        return false;
    }
    fs::OpenOptions::new().read(true).write(true).open(path).is_ok()
}
