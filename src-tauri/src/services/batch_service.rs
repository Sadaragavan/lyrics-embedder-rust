use std::collections::{HashMap, HashSet};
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
    BatchSaveTrackInput, LyricType, ProviderErrorCode, ProviderId, ProviderSearchQuery,
    ProviderSearchResult, SaveResult, TrackInfo,
};

/// Connection failures in a row after which a source is left out of the rest of a batch.
const GIVE_UP_AFTER: u32 = 3;

/// Tracks which sources cannot be reached, so a batch does not wait on them for every song.
#[derive(Default)]
struct SourceHealth {
    misses: HashMap<ProviderId, u32>,
    blocked: HashSet<ProviderId>,
}

/// An answer that came over the network, not from the cache or a skip.
fn answered(result: &ProviderSearchResult) -> bool {
    result.ok && result.skipped_reason.is_none() && result.elapsed_ms > 5
}

impl SourceHealth {
    fn gave_up(&self, id: ProviderId) -> bool {
        self.misses.get(&id).is_some_and(|n| *n >= GIVE_UP_AFTER)
    }

    /// Records one track's results and returns the sources newly found to be region blocked.
    fn record(&mut self, results: &[ProviderSearchResult]) -> Vec<ProviderId> {
        let mut newly_blocked = Vec::new();
        // With no source answering at all, the computer may simply be offline.
        if !results.iter().any(answered) {
            return newly_blocked;
        }
        for r in results.iter().filter(|r| r.skipped_reason.is_none()) {
            let misses = self.misses.entry(r.provider).or_default();
            match r.error_code {
                Some(ProviderErrorCode::RegionBlocked) => {
                    *misses = GIVE_UP_AFTER;
                    if self.blocked.insert(r.provider) {
                        newly_blocked.push(r.provider);
                    }
                }
                Some(ProviderErrorCode::Timeout | ProviderErrorCode::Network) => *misses += 1,
                _ => *misses = 0,
            }
        }
        newly_blocked
    }
}

fn unmatched(track_id: &str, file_name: &str, status: BatchFetchStatus) -> BatchFetchItemResult {
    BatchFetchItemResult {
        track_id: track_id.to_string(),
        file_name: file_name.to_string(),
        status,
        provider: None,
        lyric_type: None,
        raw_lyrics: None,
        error_message: None,
        review_reasons: None,
        line_roles: None,
        region_blocked: None,
    }
}

fn canceled(track_id: &str, file_name: &str) -> BatchFetchItemResult {
    BatchFetchItemResult {
        error_message: Some("Canceled by user.".to_string()),
        ..unmatched(track_id, file_name, BatchFetchStatus::Canceled)
    }
}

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
        let mut health = SourceHealth::default();

        for (idx, tid) in track_ids.iter().enumerate() {
            if self.cancel_flag.load(Ordering::SeqCst) {
                for rem_id in &track_ids[idx..] {
                    let fname = tracks
                        .iter()
                        .find(|t| &t.id == rem_id)
                        .map(|t| t.file_name.clone())
                        .unwrap_or_else(|| rem_id.clone());
                    results.push(canceled(rem_id, &fname));
                    failed += 1;
                }
                break;
            }

            let Some(track) = tracks.iter().find(|t| &t.id == tid) else {
                failed += 1;
                results.push(BatchFetchItemResult {
                    error_message: Some("Track missing from library.".to_string()),
                    ..unmatched(tid, tid, BatchFetchStatus::Error)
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

            let mut track_settings = settings.clone();
            for p in &mut track_settings.providers {
                p.enabled &= !health.gave_up(p.id);
            }

            let summary = search_track_with_priority(
                OrchestratorConfig {
                    track_id: track.id.clone(),
                    file_path: Some(track.file_path.clone()),
                    query,
                    settings: track_settings,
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
                results.push(canceled(&track.id, &track.file_name));
                continue;
            }

            let region_blocked = Some(health.record(&summary.results)).filter(|b| !b.is_empty());
            let unreachable = !summary.results.iter().any(|r| r.ok && r.skipped_reason.is_none())
                && summary.results.iter().any(|r| !r.ok);

            if let Some(best) = summary
                .merged_candidates
                .into_iter()
                .find(|c| c.lyric_type != LyricType::Empty && !c.raw_lyrics.trim().is_empty())
            {
                let serialized = serialize_lyrics(&best.document, settings.keep_word_timestamps);
                let line_roles = Some(extract_line_roles(&best.document));
                let found = BatchFetchItemResult {
                    provider: Some(best.provider),
                    lyric_type: Some(best.lyric_type),
                    raw_lyrics: Some(serialized),
                    line_roles,
                    region_blocked,
                    ..unmatched(&track.id, &track.file_name, BatchFetchStatus::Matched)
                };
                if best.likely_match && best.lyric_type != LyricType::Plain {
                    succeeded += 1;
                    results.push(found);
                } else {
                    let mut reasons = best.check_reasons;
                    if best.lyric_type == LyricType::Plain && reasons.is_empty() {
                        reasons.push("Unsynced plain lyrics".to_string());
                    }
                    failed += 1;
                    results.push(BatchFetchItemResult {
                        status: BatchFetchStatus::NeedsReview,
                        review_reasons: Some(reasons),
                        ..found
                    });
                }
            } else {
                failed += 1;
                let mut missed = BatchFetchItemResult {
                    region_blocked,
                    ..unmatched(&track.id, &track.file_name, BatchFetchStatus::NoMatch)
                };
                if unreachable {
                    missed.status = BatchFetchStatus::Error;
                    missed.error_message = Some("No lyric source could be reached.".to_string());
                }
                results.push(missed);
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
    pub async fn save_batch<F>(
        &self,
        items: Vec<BatchSaveTrackInput>,
        tracks: &[TrackInfo],
        allowed_folders: &[String],
        settings: &AppSettings,
        drafts_store: &DraftsStore,
        layer_records: &LayerRecordStore,
        unload_for_save: &UnloadForSaveFn,
        on_progress: F,
    ) -> anyhow::Result<Vec<BatchSaveItemResult>>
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

        let total = items.len();
        let mut out: Vec<BatchSaveItemResult> = Vec::with_capacity(total);
        let progress = |out: &[BatchSaveItemResult], current: Option<(&str, &str)>| {
            let succeeded = out.iter().filter(|r| r.result.ok).count();
            on_progress(BatchProgressUpdate {
                total,
                completed: out.len(),
                succeeded,
                failed: out.len() - succeeded,
                current_track_id: current.map(|c| c.0.to_string()),
                current_file_name: current.map(|c| c.1.to_string()),
            });
        };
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
            progress(&out, Some((&item.track_id, &file_name)));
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

        progress(&out, None);
        let mut lock = self.running.lock().await;
        *lock = false;
        Ok(out)
    }
}
