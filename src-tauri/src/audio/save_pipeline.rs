use std::fs::{self, FileTimes};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use crate::lyrics::{detect_line_roles, parse_lyrics};
use crate::persistence::{atomic_fs::atomic_write_bytes, DraftsStore, LayerRecordStore};
use crate::types::{AppSettings, AudioFormat, LyricLayerRole, LyricType, SaveMode, SaveResult};

use super::path_auth::{authorize_audio_path, derive_sidecar_lrc_path, detect_audio_format, is_file_writable};
use super::taglib_handler::{verify_written_audio_lyrics, write_audio_lyrics_to_file};

pub type UnloadForSaveFn =
    Arc<dyn Fn(&str) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

pub struct SavePipelineInput {
    pub track_id: String,
    pub file_path: String,
    pub raw_lyrics: String,
    pub mode: SaveMode,
    pub remove_extra_lyric_tags: bool,
    pub create_backup: bool,
    pub line_roles: Option<Vec<Vec<LyricLayerRole>>>,
}

fn create_non_clobbering_backup(src: &Path) -> std::io::Result<String> {
    let base_bak = PathBuf::from(format!("{}.bak", src.display()));
    let dest = if !base_bak.exists() {
        base_bak
    } else {
        let mut idx = 1usize;
        loop {
            let candidate = PathBuf::from(format!("{}.bak.{idx}", src.display()));
            if !candidate.exists() {
                break candidate;
            }
            idx += 1;
        }
    };
    fs::copy(src, &dest)?;
    Ok(dest.to_string_lossy().to_string())
}

pub async fn run_save_pipeline(
    input: SavePipelineInput,
    allowed_folders: &[String],
    settings: &AppSettings,
    drafts_store: &DraftsStore,
    layer_records: &LayerRecordStore,
    unload_for_save: &UnloadForSaveFn,
) -> SaveResult {
    let fail = |msg: String| {
        crate::logging::error("save", &msg);
        SaveResult {
            ok: false,
            file_path: input.file_path.clone(),
            sidecar_lrc_path: None,
            wrote_embedded: false,
            wrote_sidecar: false,
            verified_type: LyricType::Empty,
            error_message: Some(msg),
            backup_path: None,
            warning_message: None,
        }
    };

    let auth_path = match authorize_audio_path(Path::new(&input.file_path), allowed_folders) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };

    let format = match detect_audio_format(&auth_path) {
        Some(f) => f,
        None => return fail("Unsupported audio file format.".to_string()),
    };

    let effective_mode = if format == AudioFormat::Wav {
        SaveMode::Sidecar
    } else {
        input.mode
    };
    let want_embedded = effective_mode == SaveMode::Embedded || effective_mode == SaveMode::Both;
    let want_sidecar = effective_mode == SaveMode::Sidecar || effective_mode == SaveMode::Both;

    if want_embedded && !is_file_writable(&auth_path) {
        return fail("Audio file is read-only or locked.".to_string());
    }

    let sidecar_path = derive_sidecar_lrc_path(&auth_path);
    if want_sidecar && sidecar_path.exists() && !is_file_writable(&sidecar_path) {
        return fail("Existing .lrc sidecar file is read-only.".to_string());
    }

    // 1. Signal UI player to release file handles before writing
    unload_for_save(&input.file_path).await;

    let mut backup_path: Option<String> = None;
    let mut wrote_embedded = false;
    let mut wrote_sidecar = false;

    if want_embedded {
        let Ok(meta) = fs::metadata(&auth_path) else {
            return fail("Unable to read audio file metadata before save.".to_string());
        };
        let atime = meta.accessed().ok();
        let mtime = meta.modified().ok();

        let ext = auth_path.extension().and_then(|e| e.to_str()).unwrap_or("tmp");
        let stem = auth_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("audio");
        let temp_path = auth_path.with_file_name(format!(
            ".{stem}.{}.tmp.{ext}",
            uuid::Uuid::new_v4()
        ));

        if let Err(e) = fs::copy(&auth_path, &temp_path) {
            return fail(format!("Failed copying audio to temp file: {e}"));
        }

        if let Err(e) = write_audio_lyrics_to_file(
            &temp_path,
            &input.raw_lyrics,
            input.remove_extra_lyric_tags,
        ) {
            let _ = fs::remove_file(&temp_path);
            return fail(format!("Failed writing audio lyric tags: {e}"));
        }

        match verify_written_audio_lyrics(
            &temp_path,
            &input.raw_lyrics,
            input.remove_extra_lyric_tags,
        ) {
            Ok(true) => {}
            Ok(false) => {
                let _ = fs::remove_file(&temp_path);
                return fail("Tag verification mismatch after writing temp audio file.".to_string());
            }
            Err(e) => {
                let _ = fs::remove_file(&temp_path);
                return fail(format!("Tag verification read-back failed: {e}"));
            }
        }

        if input.create_backup || settings.create_backup_on_write {
            match create_non_clobbering_backup(&auth_path) {
                Ok(b) => backup_path = Some(b),
                Err(e) => {
                    let _ = fs::remove_file(&temp_path);
                    return fail(format!("Failed creating backup before replace: {e}"));
                }
            }
        }

        if let Err(e) = fs::rename(&temp_path, &auth_path) {
            let _ = fs::remove_file(&temp_path);
            return fail(format!("Atomic replace failed: {e}"));
        }
        if let Ok(f) = fs::OpenOptions::new().write(true).open(&auth_path) {
            let mut times = FileTimes::new();
            if let Some(at) = atime {
                times = times.set_accessed(at);
            }
            if let Some(mt) = mtime {
                times = times.set_modified(mt);
            }
            let _ = f.set_times(times);
        }
        wrote_embedded = true;
    }

    if want_sidecar {
        if (input.create_backup || settings.create_backup_on_write) && sidecar_path.exists() {
            if let Ok(sbak) = create_non_clobbering_backup(&sidecar_path) {
                if backup_path.is_none() {
                    backup_path = Some(sbak);
                }
            }
        }
        if let Err(e) = atomic_write_bytes(&sidecar_path, input.raw_lyrics.as_bytes()) {
            return fail(format!("Failed writing UTF-8 .lrc sidecar: {e}"));
        }
        wrote_sidecar = true;
    }

    let doc = parse_lyrics(&input.raw_lyrics);
    let roles = input.line_roles.unwrap_or_else(|| {
        doc.lines
            .iter()
            .map(|l| l.roles.clone().unwrap_or_else(|| detect_line_roles(&l.texts)))
            .collect()
    });
    let _ = drafts_store.delete_draft(&input.track_id);
    let _ = layer_records.save_record(&auth_path.to_string_lossy(), &input.raw_lyrics, roles);

    SaveResult {
        ok: true,
        file_path: auth_path.to_string_lossy().to_string(),
        sidecar_lrc_path: if want_sidecar || sidecar_path.exists() {
            Some(sidecar_path.to_string_lossy().to_string())
        } else {
            None
        },
        wrote_embedded,
        wrote_sidecar,
        verified_type: doc.lyric_type,
        error_message: None,
        backup_path,
        warning_message: if format == AudioFormat::Wav && input.mode != SaveMode::Sidecar {
            Some("WAV saved as UTF-8 .lrc sidecar for Poweramp compatibility.".to_string())
        } else {
            None
        },
    }
}
