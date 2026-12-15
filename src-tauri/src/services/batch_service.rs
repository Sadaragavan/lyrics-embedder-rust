use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::Mutex;

use crate::audio::save_pipeline::{run_save_pipeline, SavePipelineInput, UnloadForSaveFn};
use crate::library::scanner::build_track_info;
use crate::lyrics::{
    core_title, extract_line_roles, pick_video, serialize_lyrics, split_artist_credits, VideoPick,
    VideoTarget,
};
use crate::persistence::{
    DraftsStore, LayerRecordStore, RemovedLyricsStore, ResolvedSecrets,
};
use crate::providers::adapters::ytmusic_innertube::search_song_hits;
use crate::providers::concurrent::{next_finished, Task};
use crate::providers::http_client::ProviderHttpClient;
use crate::providers::orchestrator::{search_track_with_priority, OrchestratorConfig};
use crate::providers::search_cache::LyricsSearchCache;
use crate::services::machine_profile::clamp_parallel;
use crate::types::{
    AppSettings, BatchFetchItemResult, BatchFetchStatus, BatchProgressUpdate, BatchSaveItemResult,
    BatchSaveTrackInput, BatchTrackUpdate, BatchVideoMatch, LyricType, ProviderErrorCode, ProviderId,
    ProviderSearchQuery, ProviderSearchResult, SaveResult, TrackInfo,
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

    /// Whether a source still in use just failed, or asked to be left alone for a while.
    fn struggling(&self, results: &[ProviderSearchResult]) -> bool {
        results.iter().any(|r| {
            matches!(
                r.error_code,
                Some(
                    ProviderErrorCode::Timeout
                        | ProviderErrorCode::Network
                        | ProviderErrorCode::RateLimited
                )
            ) && !self.gave_up(r.provider)
        })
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
        youtube_match: None,
    }
}

fn canceled(track_id: &str, file_name: &str) -> BatchFetchItemResult {
    BatchFetchItemResult {
        error_message: Some("Canceled by user.".to_string()),
        ..unmatched(track_id, file_name, BatchFetchStatus::Canceled)
    }
}

/// Searches YouTube Music for the track's recording, a second time with a plainer query if
/// the first finds no sure pick. `Err` means the search itself failed.
async fn find_video(
    query: &ProviderSearchQuery,
    tolerance_sec: f64,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> Result<Option<VideoPick>, ()> {
    let target = VideoTarget {
        title: &query.title,
        artist: &query.artist,
        album: query.album.as_deref().unwrap_or(""),
        duration_sec: query.duration_sec,
    };
    let full = format!("{} {}", query.title, query.artist);
    let first_artist = split_artist_credits(&query.artist).into_iter().next();
    let plain = format!(
        "{} {}",
        core_title(&query.title),
        first_artist.unwrap_or_default()
    );

    let mut hits = Vec::new();
    let mut pick = None;
    for (attempt, text) in [full.trim(), plain.trim()].into_iter().enumerate() {
        if attempt > 0 && text == full.trim() {
            break;
        }
        match search_song_hits(text, secrets, http).await {
            Ok(found) => hits.extend(found),
            Err((_, message)) => {
                crate::logging::warn("batch", &format!("Video search failed: {message}"));
                // A doubtful pick from the first search is still worth keeping.
                return if attempt == 0 { Err(()) } else { Ok(pick) };
            }
        }
        pick = pick_video(target, &hits, tolerance_sec);
        if pick.as_ref().is_some_and(|p| p.sure) {
            break;
        }
    }
    Ok(pick)
}

fn finished_update(result: &BatchFetchItemResult, elapsed_ms: u64) -> BatchTrackUpdate {
    BatchTrackUpdate {
        track_id: result.track_id.clone(),
        status: Some(result.status),
        provider: result.provider,
        lyric_type: result.lyric_type,
        elapsed_ms: Some(elapsed_ms),
        message: result
            .error_message
            .clone()
            .or_else(|| result.review_reasons.as_ref().and_then(|r| r.first().cloned())),
    }
}

fn batch_query(track: &TrackInfo) -> ProviderSearchQuery {
    ProviderSearchQuery {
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
    }
}

/// What every track of one run shares.
struct BatchRun<'a> {
    secrets: &'a ResolvedSecrets,
    search_cache: &'a LyricsSearchCache,
    http: &'a ProviderHttpClient,
    blocked_fingerprints: HashSet<String>,
    cancel_flag: Arc<AtomicBool>,
}

struct TrackOutcome {
    result: BatchFetchItemResult,
    /// What each source answered, for judging its health.
    searched: Vec<ProviderSearchResult>,
    /// Whether the video search worked, if one was made.
    video_search_ok: Option<bool>,
    elapsed_ms: u64,
}

impl BatchRun<'_> {
    /// `settings` has the sources this run has given up on switched off.
    async fn fetch_track(
        &self,
        track: &TrackInfo,
        settings: AppSettings,
        may_search_video: bool,
    ) -> TrackOutcome {
        let mut query = batch_query(track);
        let keep_word_timestamps = settings.keep_word_timestamps;

        // Limusic looks lyrics up by video ID, so an unlinked track needs one found first.
        let wants_video = query.youtube_video_id.is_none()
            && may_search_video
            && settings
                .providers
                .iter()
                .any(|p| p.id == ProviderId::Limusic && p.enabled);
        let mut youtube_match = None;
        let mut video_search_ok = None;
        if wants_video {
            let tolerance = settings.duration_tolerance_sec;
            let found = find_video(&query, tolerance, self.secrets, self.http).await;
            video_search_ok = Some(found.is_ok());
            if let Ok(Some(VideoPick { hit, sure })) = found {
                query.youtube_video_id = Some(hit.video_id.clone());
                query.youtube_match_confidence =
                    Some(if sure { "sure" } else { "unsure" }.to_string());
                youtube_match = Some(BatchVideoMatch {
                    video_id: hit.video_id,
                    title: hit.title,
                    artist: hit.artist,
                    sure,
                });
            }
        }

        let summary = search_track_with_priority(
            OrchestratorConfig {
                track_id: track.id.clone(),
                file_path: Some(track.file_path.clone()),
                query,
                settings,
                secrets: self.secrets.clone(),
                bypass_cache: false,
                cancel_flag: self.cancel_flag.clone(),
                hold_synced_for_word: true,
                blocked_fingerprints: self.blocked_fingerprints.clone(),
                only_providers: None,
            },
            self.search_cache,
            self.http,
            |_| {},
        )
        .await;

        if self.cancel_flag.load(Ordering::SeqCst) {
            return TrackOutcome {
                result: canceled(&track.id, &track.file_name),
                searched: Vec::new(),
                video_search_ok: None,
                elapsed_ms: 0,
            };
        }

        let unreachable = !summary.results.iter().any(|r| r.ok && r.skipped_reason.is_none())
            && summary.results.iter().any(|r| !r.ok);
        let best = summary
            .merged_candidates
            .into_iter()
            .find(|c| c.lyric_type != LyricType::Empty && !c.raw_lyrics.trim().is_empty());

        let result = if let Some(best) = best {
            let mut found = BatchFetchItemResult {
                provider: Some(best.provider),
                lyric_type: Some(best.lyric_type),
                raw_lyrics: Some(serialize_lyrics(&best.document, keep_word_timestamps)),
                line_roles: Some(extract_line_roles(&best.document)),
                youtube_match,
                ..unmatched(&track.id, &track.file_name, BatchFetchStatus::Matched)
            };
            if !best.likely_match || best.lyric_type == LyricType::Plain {
                let mut reasons = best.check_reasons;
                if best.lyric_type == LyricType::Plain && reasons.is_empty() {
                    reasons.push("Unsynced plain lyrics".to_string());
                }
                found.status = BatchFetchStatus::NeedsReview;
                found.review_reasons = Some(reasons);
            }
            found
        } else {
            let mut missed = BatchFetchItemResult {
                youtube_match,
                ..unmatched(&track.id, &track.file_name, BatchFetchStatus::NoMatch)
            };
            if unreachable {
                missed.status = BatchFetchStatus::Error;
                missed.error_message = Some("No lyric source could be reached.".to_string());
            }
            missed
        };

        TrackOutcome {
            result,
            searched: summary.results,
            video_search_ok,
            elapsed_ms: 0,
        }
    }
}

/// Writes the sure picks of a run onto tracks that still have no video. Returns whether
/// anything changed. A link chosen while the batch ran is left alone.
pub fn link_sure_videos(tracks: &mut [TrackInfo], results: &[BatchFetchItemResult]) -> bool {
    let mut changed = false;
    for result in results {
        let Some(found) = result.youtube_match.as_ref().filter(|m| m.sure) else {
            continue;
        };
        if let Some(track) = tracks
            .iter_mut()
            .find(|t| t.id == result.track_id && t.youtube_video_id.is_none())
        {
            track.youtube_video_id = Some(found.video_id.clone());
            track.youtube_match_confidence = Some("sure".to_string());
            track.youtube_match_confirmed = Some("auto".to_string());
            changed = true;
        }
    }
    changed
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
    pub async fn fetch_batch<F, G>(
        &self,
        track_ids: &[String],
        tracks: &[TrackInfo],
        settings: &AppSettings,
        secrets: &ResolvedSecrets,
        search_cache: &LyricsSearchCache,
        removed_store: &RemovedLyricsStore,
        http: &ProviderHttpClient,
        parallel_tracks: usize,
        on_progress: F,
        on_track: G,
    ) -> anyhow::Result<Vec<BatchFetchItemResult>>
    where
        F: Fn(BatchProgressUpdate) + Send + Sync,
        G: Fn(BatchTrackUpdate) + Send + Sync,
    {
        let parallel_tracks = clamp_parallel(Some(parallel_tracks));
        {
            let mut lock = self.running.lock().await;
            if *lock {
                anyhow::bail!("A batch operation is already running.");
            }
            *lock = true;
            self.cancel_flag.store(false, Ordering::SeqCst);
        }

        let run = BatchRun {
            secrets,
            search_cache,
            http,
            blocked_fingerprints: removed_store.fingerprints(),
            cancel_flag: self.cancel_flag.clone(),
        };
        let total = track_ids.len();
        let mut results: Vec<Option<BatchFetchItemResult>> = (0..total).map(|_| None).collect();
        let mut running: Vec<(usize, Task<'_, TrackOutcome>)> = Vec::new();
        let mut next = 0usize;
        let mut completed = 0usize;
        let mut succeeded = 0usize;
        let mut health = SourceHealth::default();
        let mut video_search_misses = 0u32;
        // One track goes first, and tracks go one at a time again while something is
        // failing, so that a dead source is found before several songs wait on it.
        let mut cautious = true;

        let find = |id: &str| tracks.iter().find(|t| t.id == id);
        let report = |completed: usize, succeeded: usize, current: Option<&TrackInfo>| {
            on_progress(BatchProgressUpdate {
                total,
                completed,
                succeeded,
                failed: completed - succeeded,
                current_track_id: current.map(|t| t.id.clone()),
                current_file_name: current.map(|t| t.file_name.clone()),
            });
        };

        loop {
            let width = if cautious { 1 } else { parallel_tracks };
            while next < total
                && running.len() < width
                && !self.cancel_flag.load(Ordering::SeqCst)
            {
                let (slot, id) = (next, &track_ids[next]);
                next += 1;
                let Some(track) = find(id) else {
                    completed += 1;
                    let missing = BatchFetchItemResult {
                        error_message: Some("Track missing from library.".to_string()),
                        ..unmatched(id, id, BatchFetchStatus::Error)
                    };
                    on_track(finished_update(&missing, 0));
                    results[slot] = Some(missing);
                    continue;
                };
                report(completed, succeeded, Some(track));
                on_track(BatchTrackUpdate {
                    track_id: track.id.clone(),
                    status: None,
                    provider: None,
                    lyric_type: None,
                    elapsed_ms: None,
                    message: None,
                });

                let mut track_settings = settings.clone();
                for p in &mut track_settings.providers {
                    p.enabled &= !health.gave_up(p.id);
                }
                let may_search_video = video_search_misses < GIVE_UP_AFTER;
                let run = &run;
                running.push((
                    slot,
                    Box::pin(async move {
                        let started = Instant::now();
                        let mut outcome =
                            run.fetch_track(track, track_settings, may_search_video).await;
                        outcome.elapsed_ms = started.elapsed().as_millis() as u64;
                        outcome
                    }),
                ));
            }
            if running.is_empty() {
                break;
            }

            let (slot, mut outcome) = next_finished(&mut running).await;
            let region_blocked = health.record(&outcome.searched);
            outcome.result.region_blocked = Some(region_blocked).filter(|b| !b.is_empty());
            match outcome.video_search_ok {
                Some(true) => video_search_misses = 0,
                Some(false) => video_search_misses += 1,
                None => {}
            }
            cautious = health.struggling(&outcome.searched)
                || (outcome.video_search_ok == Some(false) && video_search_misses < GIVE_UP_AFTER);

            on_track(finished_update(&outcome.result, outcome.elapsed_ms));

            completed += 1;
            succeeded += usize::from(outcome.result.status == BatchFetchStatus::Matched);
            results[slot] = Some(outcome.result);
            if let Some((other, _)) = running.last() {
                report(completed, succeeded, find(&track_ids[*other]));
            }
        }

        // Whatever never started was canceled.
        let results: Vec<BatchFetchItemResult> = results
            .into_iter()
            .zip(track_ids)
            .map(|(result, id)| {
                result.unwrap_or_else(|| {
                    let skipped =
                        canceled(id, find(id).map_or(id.as_str(), |t| t.file_name.as_str()));
                    on_track(finished_update(&skipped, 0));
                    skipped
                })
            })
            .collect();
        report(results.len(), succeeded, None);
        search_cache.flush();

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
