use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::audio::save_pipeline::{run_save_pipeline, SavePipelineInput, UnloadForSaveFn};
use crate::library::scanner::build_track_info;
use crate::lyrics::{extract_line_roles, serialize_lyrics};
use crate::persistence::{
    DraftsStore, LayerRecordStore, RemovedLyricsStore, ResolvedSecrets,
};
use crate::providers::http_client::ProviderHttpClient;
use crate::providers::orchestrator::{search_track_with_priority, OrchestratorConfig};
use crate::providers::search_cache::LyricsSearchCache;
use crate::types::{
    AppSettings, BatchFetchItemResult, BatchFetchStatus, BatchProgressUpdate, BatchSaveItemResult,
    BatchSaveTrackInput, LyricType, ProviderSearchQuery, SaveResult, TrackInfo,
};

pub struct BatchService {
    running: Mutex<bool>,
    cancel_flag: Arc<AtomicBool>,
}

impl Default for BatchService {
    fn default() -> Self {
        Self::new()
    }
}

impl BatchService {
    pub fn new() -> Self {
        Self {
            running: Mutex::new(false),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_batch<F>(
        &self,
        track_ids: &[String],
        tracks: &[TrackInfo],
        settings: &AppSettings,
        secrets: &ResolvedSecrets,
        search_cache: &LyricsSearchCache,
        removed_store: &RemovedLyricsStore,
        http: &ProviderHttpClient,
        on_progress: F,
    ) -> anyhow::Result<Vec<BatchFetchItemResult>>
    where
        F: Fn(BatchProgressUpdate) + Send + Sync,
    {
        {
            let mut lock = self.running.lock().await;
            if *lock {
                anyhow::bail!("A batch operation is already running.");
            }
            *lock = true;
            self.cancel_flag.store(false, Ordering::SeqCst);
        }

        let blocked_fps: HashSet<String> = removed_store.fingerprints();
        let total = track_ids.len();
        let mut results = Vec::with_capacity(total);
        let mut succeeded = 0usize;
        let mut failed = 0usize;

        for (idx, tid) in track_ids.iter().enumerate() {
            if self.cancel_flag.load(Ordering::SeqCst) {
                for rem_id in &track_ids[idx..] {
                    let fname = tracks
                        .iter()
                        .find(|t| &t.id == rem_id)
                        .map(|t| t.file_name.clone())
                        .unwrap_or_else(|| rem_id.clone());
                    results.push(BatchFetchItemResult {
                        track_id: rem_id.clone(),
                        file_name: fname,
                        status: BatchFetchStatus::Canceled,
                        provider: None,
                        lyric_type: None,
                        raw_lyrics: None,
                        error_message: Some("Canceled by user.".to_string()),
                        review_reasons: None,
                        line_roles: None,
                    });
                    failed += 1;
                }
                break;
            }

            let Some(track) = tracks.iter().find(|t| &t.id == tid) else {
                failed += 1;
                results.push(BatchFetchItemResult {
                    track_id: tid.clone(),
                    file_name: tid.clone(),
                    status: BatchFetchStatus::Error,
                    provider: None,
                    lyric_type: None,
                    raw_lyrics: None,
                    error_message: Some("Track missing from library.".to_string()),
                    review_reasons: None,
                    line_roles: None,
                });
                continue;
            };

            on_progress(BatchProgressUpdate {
                total,
                completed: idx,
                succeeded,
                failed,
                current_track_id: Some(track.id.clone()),
                current_file_name: Some(track.file_name.clone()),
            });

            let query = ProviderSearchQuery {
                title: if track.metadata.title.trim().is_empty() {
                    track.file_name.clone()
                } else {
                    track.metadata.title.clone()
                },
                artist: track.metadata.artist.clone(),
                album: if track.metadata.album.trim().is_empty() {
                    None
                } else {
                    Some(track.metadata.album.clone())
                },
                duration_sec: if track.metadata.duration_sec > 0.0 {
                    Some(track.metadata.duration_sec.round())
                } else {
                    None
                },
                query_text: None,
                artist_text: None,
                youtube_video_id: track.youtube_video_id.clone(),
                youtube_match_confidence: track.youtube_match_confidence.clone(),
            };

            let summary = search_track_with_priority(
                OrchestratorConfig {
                    track_id: track.id.clone(),
                    file_path: Some(track.file_path.clone()),
                    query,
                    settings: settings.clone(),
                    secrets: secrets.clone(),
                    bypass_cache: false,
                    cancel_flag: self.cancel_flag.clone(),
                    hold_synced_for_word: true,
                    blocked_fingerprints: blocked_fps.clone(),
                    only_providers: None,
                },
                search_cache,
                http,
                |_| {},
            )
            .await;

            if self.cancel_flag.load(Ordering::SeqCst) {
                failed += 1;
                results.push(BatchFetchItemResult {
                    track_id: track.id.clone(),
                    file_name: track.file_name.clone(),
                    status: BatchFetchStatus::Canceled,
                    provider: None,
                    lyric_type: None,
                    raw_lyrics: None,
                    error_message: Some("Canceled by user.".to_string()),
                    review_reasons: None,
                    line_roles: None,
                });
                continue;
            }

            if let Some(best) = summary
                .merged_candidates
                .into_iter()
                .find(|c| c.lyric_type != LyricType::Empty && !c.raw_lyrics.trim().is_empty())
            {
                let serialized = serialize_lyrics(&best.document, settings.keep_word_timestamps);
                let line_roles = Some(extract_line_roles(&best.document));
                if best.likely_match && best.lyric_type != LyricType::Plain {
                    succeeded += 1;
                    results.push(BatchFetchItemResult {
                        track_id: track.id.clone(),
                        file_name: track.file_name.clone(),
                        status: BatchFetchStatus::Matched,
                        provider: Some(best.provider),
                        lyric_type: Some(best.lyric_type),
                        raw_lyrics: Some(serialized),
                        error_message: None,
                        review_reasons: None,
                        line_roles,
                    });
                } else {
                    let mut reasons = best.check_reasons;
                    if best.lyric_type == LyricType::Plain && reasons.is_empty() {
                        reasons.push("Unsynced plain lyrics".to_string());
                    }
                    failed += 1;
                    results.push(BatchFetchItemResult {
                        track_id: track.id.clone(),
                        file_name: track.file_name.clone(),
                        status: BatchFetchStatus::NeedsReview,
                        provider: Some(best.provider),
                        lyric_type: Some(best.lyric_type),
                        raw_lyrics: Some(serialized),
                        error_message: None,
                        review_reasons: Some(reasons),
                        line_roles,
                    });
                }
            } else {
                failed += 1;
                results.push(BatchFetchItemResult {
                    track_id: track.id.clone(),
                    file_name: track.file_name.clone(),
                    status: BatchFetchStatus::NoMatch,
                    provider: None,
                    lyric_type: None,
                    raw_lyrics: None,
                    error_message: None,
                    review_reasons: None,
                    line_roles: None,
                });
            }
        }

        on_progress(BatchProgressUpdate {
            total,
            completed: results.len(),
            succeeded,
            failed,
            current_track_id: None,
            current_file_name: None,
        });

        let mut lock = self.running.lock().await;
        *lock = false;
        Ok(results)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn save_batch(
        &self,
        items: Vec<BatchSaveTrackInput>,
        tracks: &[TrackInfo],
        allowed_folders: &[String],
        settings: &AppSettings,
        drafts_store: &DraftsStore,
        layer_records: &LayerRecordStore,
        unload_for_save: &UnloadForSaveFn,
    ) -> anyhow::Result<Vec<BatchSaveItemResult>> {
        {
            let mut lock = self.running.lock().await;
            if *lock {
                anyhow::bail!("A batch operation is already running.");
            }
            *lock = true;
            self.cancel_flag.store(false, Ordering::SeqCst);
        }

        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let file_name = std::path::Path::new(&item.file_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("track")
                .to_string();
            // Cancellation is honored between files; a write already in progress completes.
            if self.cancel_flag.load(Ordering::SeqCst) {
                out.push(BatchSaveItemResult {
                    track_id: item.track_id,
                    file_name,
                    file_path: item.file_path.clone(),
                    result: SaveResult {
                        ok: false,
                        file_path: item.file_path,
                        sidecar_lrc_path: None,
                        wrote_embedded: false,
                        wrote_sidecar: false,
                        verified_type: LyricType::Empty,
                        error_message: Some("Canceled by user.".to_string()),
                        backup_path: None,
                        warning_message: None,
                    },
                    updated_track: None,
                });
                continue;
            }
            let folder_path = tracks
                .iter()
                .find(|t| t.id == item.track_id)
                .map(|t| t.folder_path.clone())
                .or_else(|| allowed_folders.first().cloned())
                .unwrap_or_default();
            let existing = tracks.iter().find(|t| t.id == item.track_id);

            let res = run_save_pipeline(
                SavePipelineInput {
                    track_id: item.track_id.clone(),
                    file_path: item.file_path.clone(),
                    raw_lyrics: item.raw_lyrics,
                    mode: item.mode.unwrap_or(settings.save_mode),
                    remove_extra_lyric_tags: settings.remove_extra_lyric_tags,
                    create_backup: settings.create_backup_on_write,
                    line_roles: item.line_roles,
                },
                allowed_folders,
                settings,
                drafts_store,
                layer_records,
                unload_for_save,
            )
            .await;

            let updated_track = if res.ok {
                build_track_info(
                    std::path::Path::new(&res.file_path),
                    std::path::Path::new(&folder_path),
                    layer_records,
                    existing,
                )
                .ok()
            } else {
                None
            };

            out.push(BatchSaveItemResult {
                track_id: item.track_id,
                file_name,
                file_path: item.file_path,
                result: res,
                updated_track,
            });
        }

        let mut lock = self.running.lock().await;
        *lock = false;
        Ok(out)
    }
}
