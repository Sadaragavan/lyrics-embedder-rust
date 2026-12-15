use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::DialogExt;

use crate::audio::path_auth::{compute_track_id, deduplicate_folders};
use crate::audio::save_pipeline::{run_save_pipeline, SavePipelineInput, UnloadForSaveFn};
use crate::auth::musixmatch_auth::{
    clear_musixmatch_webview_profile, fetch_and_save_musixmatch_token,
    parse_musixmatch_manual_input, sign_in_musixmatch_via_webview,
};
use crate::auth::netease_webview::{
    mark_and_clear_netease_webview, normalize_netease_music_u, sign_in_netease_via_webview,
};
use crate::auth::webview_session::cancel_active_session;
use crate::auth::ytmusic_webview::{mark_and_clear_ytm_webview, sign_in_via_webview};
use crate::library::scanner::{build_track_info, scan_library_folders};
use crate::lyrics::{attach_line_roles, parse_lyrics};
use crate::persistence::settings_store::{create_default_settings, sanitize_settings};
use crate::providers::orchestrator::{
    merge_retry_result, run_single_provider, search_track_with_priority, OrchestratorConfig,
};
use crate::services::ai_service::run_ai_transform;
use crate::services::batch_service::link_sure_videos;
use crate::services::machine_profile::{clamp_parallel, detect, plan_for, BatchPlan};
use crate::state::AppState;
use crate::types::{
    AddFolderDialogResult, AiTransformRequest, AiTransformResult, AppSettings,
    BatchFetchItemResult, BatchSaveItemResult, BatchSaveTrackInput, BlockedNetworkRequest,
    DraftEntry, ExportLyricsResult, ImportLrcDialogResult, LyricLayerRole, ProviderId,
    ProviderSearchCandidate, ProviderSearchProgressEvent, ProviderSearchQuery,
    RemoveLyricInput, RemovedLyricRecord, RetryProviderSearchResponse, SaveMode,
    SaveTrackLyricsInput, SaveTrackOutcome, SearchLyricsResponse, SecretKeyName, SecretsStatus, TrackInfo,
    YtmAuthStatus,
};

fn build_unload_handler(app: AppHandle, state: Arc<AppState>) -> UnloadForSaveFn {
    Arc::new(move |file_path: &str| {
        let app_c = app.clone();
        let state_c = state.clone();
        let fp = file_path.to_string();
        Box::pin(async move {
            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
            {
                let mut waiters = state_c.unload_waiters.lock().await;
                waiters.entry(fp.clone()).or_default().push(tx);
            }
            let _ = app_c.emit("player:before-save-unload", &fp);
            let _ = tokio::time::timeout(Duration::from_millis(1500), rx).await;
        })
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmLayerRolesPayload {
    pub track_id: String,
    pub line_roles: Vec<Vec<LyricLayerRole>>,
    pub raw_lyrics: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportLyricsPayload {
    pub raw_lyrics: String,
    pub format: String,
    pub artist: String,
    pub title: String,
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchLyricsPayload {
    pub track_id: String,
    pub request_id: String,
    pub query: ProviderSearchQuery,
    pub file_path: Option<String>,
    pub providers: Option<Vec<ProviderId>>,
    pub bypass_cache: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelSearchPayload {
    pub track_id: String,
    pub request_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryProviderPayload {
    pub track_id: String,
    pub request_id: String,
    pub provider: ProviderId,
    pub query: ProviderSearchQuery,
    #[allow(dead_code)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub existing_candidates: Vec<ProviderSearchCandidate>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSecretPayload {
    pub key: SecretKeyName,
    pub value: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedRequestsResponse {
    pub requests: Vec<BlockedNetworkRequest>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YtmVideoCandidatesResponse {
    pub candidates: Vec<ProviderSearchCandidate>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YtmSignInResponse {
    pub signed_in: bool,
    pub settings: AppSettings,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MxmTokenFetchResponse {
    pub fetched: bool,
    pub settings: AppSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

fn invalidate_cache_for_secret(state: &AppState, key: SecretKeyName) {
    match key {
        SecretKeyName::YtMusicCookies => state.search_cache.invalidate_providers(&[
            ProviderId::YtmusicSearch,
            ProviderId::YtmusicLyrics,
            ProviderId::Limusic,
            ProviderId::Unison,
        ]),
        SecretKeyName::MusixmatchToken => {
            state.search_cache.invalidate_providers(&[ProviderId::Musixmatch])
        }
        SecretKeyName::BoiduApiKey => state.search_cache.invalidate_providers(&[ProviderId::Boidu]),
        SecretKeyName::NeteaseCookie => {
            state.search_cache.invalidate_providers(&[ProviderId::Netease])
        }
        SecretKeyName::AiApiKey => {}
    }
}

#[tauri::command]
pub async fn get_library_state(state: State<'_, Arc<AppState>>) -> Result<crate::types::LibraryStatePayload, String> {
    let (folders, tracks) = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        (g.folders.clone(), g.tracks.clone())
    };
    let settings = state.effective_settings();
    let drafts = state.drafts_store.load();
    Ok(crate::types::LibraryStatePayload {
        folders,
        tracks,
        settings,
        drafts,
        draft_roles: None,
    })
}

#[tauri::command]
pub async fn add_folder_dialog(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<AddFolderDialogResult, String> {
    let picked = app.dialog().file().blocking_pick_folder();
    let (cur_folders, cur_tracks) = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        (g.folders.clone(), g.tracks.clone())
    };

    let Some(fp) = picked else {
        return Ok(AddFolderDialogResult {
            canceled: true,
            folders: cur_folders,
            tracks: cur_tracks,
            stats: None,
        });
    };

    let folder_str = fp.into_path().map_err(|e| format!("{e}"))?.to_string_lossy().to_string();
    let mut combined = cur_folders;
    combined.push(folder_str);
    let folders = deduplicate_folders(combined);

    let (tracks, stats) = scan_library_folders(&folders, &cur_tracks, &state.layer_records, false);
    state
        .update_library(folders.clone(), tracks.clone())
        .map_err(|e| format!("{e}"))?;

    Ok(AddFolderDialogResult {
        canceled: false,
        folders,
        tracks,
        stats: Some(stats),
    })
}

#[tauri::command]
pub async fn add_folder(
    state: State<'_, Arc<AppState>>,
    folder_path: String,
) -> Result<crate::types::LibraryScanPayload, String> {
    let (mut folders, cur_tracks) = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        (g.folders.clone(), g.tracks.clone())
    };
    folders.push(folder_path);
    let deduped = deduplicate_folders(folders);
    let (tracks, stats) = scan_library_folders(&deduped, &cur_tracks, &state.layer_records, false);
    state
        .update_library(deduped.clone(), tracks.clone())
        .map_err(|e| format!("{e}"))?;
    Ok(crate::types::LibraryScanPayload {
        folders: deduped,
        tracks,
        stats: Some(stats),
    })
}

#[tauri::command]
pub async fn remove_folder(
    state: State<'_, Arc<AppState>>,
    folder_path: String,
) -> Result<crate::types::LibraryScanPayload, String> {
    let target = folder_path.replace('/', "\\").to_ascii_lowercase();
    let (cur_folders, cur_tracks) = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        (g.folders.clone(), g.tracks.clone())
    };
    let next_folders: Vec<String> = cur_folders
        .into_iter()
        .filter(|f| f.replace('/', "\\").to_ascii_lowercase() != target)
        .collect();
    let (tracks, stats) = scan_library_folders(&next_folders, &cur_tracks, &state.layer_records, false);
    state
        .update_library(next_folders.clone(), tracks.clone())
        .map_err(|e| format!("{e}"))?;
    Ok(crate::types::LibraryScanPayload {
        folders: next_folders,
        tracks,
        stats: Some(stats),
    })
}

#[tauri::command]
pub async fn rescan_library(
    state: State<'_, Arc<AppState>>,
    full: Option<bool>,
) -> Result<crate::types::LibraryScanPayload, String> {
    let (folders, cur_tracks) = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        (g.folders.clone(), g.tracks.clone())
    };
    let (tracks, stats) = scan_library_folders(
        &folders,
        &cur_tracks,
        &state.layer_records,
        full.unwrap_or(false),
    );
    state
        .update_library(folders.clone(), tracks.clone())
        .map_err(|e| format!("{e}"))?;
    Ok(crate::types::LibraryScanPayload {
        folders,
        tracks,
        stats: Some(stats),
    })
}

#[tauri::command]
pub async fn save_track_lyrics(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    req: SaveTrackLyricsInput,
) -> Result<SaveTrackOutcome, String> {
    let settings = state.effective_settings();
    let (folders, existing_tracks) = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        (g.folders.clone(), g.tracks.clone())
    };
    let existing = existing_tracks.iter().find(|t| t.file_path == req.file_path);
    let track_id = existing
        .map(|t| t.id.clone())
        .unwrap_or_else(|| compute_track_id(Path::new(&req.file_path)));
    let folder_path = existing
        .map(|t| t.folder_path.clone())
        .or_else(|| folders.first().cloned())
        .unwrap_or_default();

    let unload_fn = build_unload_handler(app, state.inner().clone());
    let save_res = run_save_pipeline(
        SavePipelineInput {
            track_id,
            file_path: req.file_path.clone(),
            raw_lyrics: req.raw_lyrics,
            mode: req.mode.unwrap_or(settings.save_mode),
            remove_extra_lyric_tags: req
                .remove_extra_lyric_tags
                .unwrap_or(settings.remove_extra_lyric_tags),
            create_backup: req.create_backup.unwrap_or(settings.create_backup_on_write),
            line_roles: req.line_roles,
        },
        &folders,
        &settings,
        &state.drafts_store,
        &state.layer_records,
        &unload_fn,
    )
    .await;

    let updated_track = if save_res.ok {
        if let Ok(t) = build_track_info(
            Path::new(&save_res.file_path),
            Path::new(&folder_path),
            &state.layer_records,
            existing,
        ) {
            let _ = state.upsert_track(t.clone());
            Some(t)
        } else {
            None
        }
    } else {
        None
    };

    Ok(SaveTrackOutcome {
        result: save_res,
        updated_track,
    })
}

#[tauri::command]
pub async fn confirm_layer_roles(
    state: State<'_, Arc<AppState>>,
    req: ConfirmLayerRolesPayload,
) -> Result<TrackInfo, String> {
    let tracks = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        g.tracks.clone()
    };
    let mut track = tracks
        .into_iter()
        .find(|t| t.id == req.track_id)
        .ok_or_else(|| "Track not found in library.".to_string())?;

    state
        .layer_records
        .save_record(&track.file_path, &req.raw_lyrics, req.line_roles.clone())
        .map_err(|e| format!("{e}"))?;

    let doc = parse_lyrics(&req.raw_lyrics);
    track.active_lyrics = attach_line_roles(&doc, &req.line_roles);
    track.saved_line_roles = Some(req.line_roles);
    track.layer_role_status = Some(crate::types::LayerRoleResolutionStatus::Ok);
    state
        .upsert_track(track.clone())
        .map_err(|e| format!("{e}"))?;
    Ok(track)
}

#[tauri::command]
pub async fn import_lrc_dialog(app: AppHandle) -> Result<ImportLrcDialogResult, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter("Lyrics", &["lrc", "txt"])
        .blocking_pick_file();
    let Some(fp) = picked else {
        return Ok(ImportLrcDialogResult {
            canceled: true,
            file_path: None,
            raw_text: None,
        });
    };
    let path = fp.into_path().map_err(|e| format!("{e}"))?;
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("{e}"))?;
    Ok(ImportLrcDialogResult {
        canceled: false,
        file_path: Some(path.to_string_lossy().to_string()),
        raw_text: Some(raw),
    })
}

#[tauri::command]
pub async fn export_lyrics(
    app: AppHandle,
    input: ExportLyricsPayload,
) -> Result<ExportLyricsResult, String> {
    let ext = match input.format.as_str() {
        "txt" => "txt",
        "srt" => "srt",
        "vtt" => "vtt",
        _ => "lrc",
    };
    let default_name = format!(
        "{} - {}.{}",
        if input.artist.trim().is_empty() {
            "Artist"
        } else {
            input.artist.trim()
        },
        if input.title.trim().is_empty() {
            "Lyrics"
        } else {
            input.title.trim()
        },
        ext
    );
    let picked = app
        .dialog()
        .file()
        .set_file_name(default_name)
        .add_filter("Lyrics Export", &[ext])
        .blocking_save_file();
    let Some(fp) = picked else {
        return Ok(ExportLyricsResult {
            canceled: true,
            file_path: None,
        });
    };
    let path = fp.into_path().map_err(|e| format!("{e}"))?;
    let doc = parse_lyrics(&input.raw_lyrics);
    let content = match input.format.as_str() {
        "lrc-word" => crate::lyrics::serialize_lyrics(&doc, true),
        "lrc" => crate::lyrics::serialize_lyrics(&doc, false),
        "txt" => doc
            .lines
            .iter()
            .filter_map(|l| l.texts.first().map(|t| crate::lyrics::strip_word_timestamps(t)))
            .collect::<Vec<_>>()
            .join("\n"),
        "srt" | "vtt" => format_subtitles(&doc, input.format == "vtt", input.duration_ms),
        _ => input.raw_lyrics,
    };
    std::fs::write(&path, content.as_bytes()).map_err(|e| format!("{e}"))?;
    Ok(ExportLyricsResult {
        canceled: false,
        file_path: Some(path.to_string_lossy().to_string()),
    })
}

fn format_subtitles(
    doc: &crate::types::LyricDocument,
    is_vtt: bool,
    duration_ms: Option<i64>,
) -> String {
    let timed: Vec<(i64, String)> = doc
        .lines
        .iter()
        .filter_map(|l| {
            let ms = l.time_ms?;
            let txt = l
                .texts
                .iter()
                .map(|t| crate::lyrics::strip_word_timestamps(t).trim().to_string())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            if txt.is_empty() {
                None
            } else {
                Some((ms, txt))
            }
        })
        .collect();

    let fmt_time = |ms: i64| -> String {
        let c = ms.max(0);
        let h = c / 3_600_000;
        let m = (c % 3_600_000) / 60_000;
        let s = (c % 60_000) / 1000;
        let rem = c % 1000;
        let sep = if is_vtt { '.' } else { ',' };
        format!("{h:02}:{m:02}:{s:02}{sep}{rem:03}")
    };

    let mut out = if is_vtt {
        vec!["WEBVTT\n".to_string()]
    } else {
        Vec::new()
    };

    for i in 0..timed.len() {
        let (start, ref txt) = timed[i];
        let next_start = timed.get(i + 1).map(|(ms, _)| *ms);
        let raw_end = match next_start {
            Some(ns) => ns.min(start + 8000),
            None => duration_ms
                .filter(|&d| d > start)
                .map(|d| d.min(start + 8000))
                .unwrap_or(start + 4000),
        };
        let end = raw_end.max(start + 1);
        if !is_vtt {
            out.push((i + 1).to_string());
        }
        out.push(format!("{} --> {}\n{}\n", fmt_time(start), fmt_time(end), txt));
    }
    out.join("\n")
}

#[tauri::command]
pub async fn ai_transform_lyrics(
    state: State<'_, Arc<AppState>>,
    req: AiTransformRequest,
) -> Result<AiTransformResult, String> {
    let settings = state.effective_settings();
    let secrets = state.secrets_store.get_resolved();
    run_ai_transform(req, &settings.ai_config, &secrets, &state.http_client)
        .await
        .map_err(|e| format!("{e}"))
}

#[tauri::command]
pub async fn load_drafts(state: State<'_, Arc<AppState>>) -> Result<HashMap<String, DraftEntry>, String> {
    Ok(state.drafts_store.load())
}

#[tauri::command]
pub async fn save_draft(
    state: State<'_, Arc<AppState>>,
    entry: DraftEntry,
) -> Result<(), String> {
    state
        .drafts_store
        .save_draft(entry)
        .map_err(|e| format!("{e}"))
}

#[tauri::command]
pub async fn delete_draft(
    state: State<'_, Arc<AppState>>,
    track_id: String,
) -> Result<(), String> {
    state
        .drafts_store
        .delete_draft(&track_id)
        .map_err(|e| format!("{e}"))
}

#[tauri::command]
pub async fn search_lyrics(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    req: SearchLyricsPayload,
) -> Result<SearchLyricsResponse, String> {
    let search_key = format!("{}:{}", req.track_id, req.request_id);
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let mut active = state.active_searches.lock().await;
        if let Some(prev) = active.insert(search_key.clone(), cancel_flag.clone()) {
            prev.store(true, Ordering::SeqCst);
        }
    }

    let settings = state.effective_settings();
    let secrets = state.secrets_store.get_resolved();
    let blocked = state.removed_store.fingerprints();
    let app_c = app.clone();
    let tid = req.track_id.clone();
    let rid = req.request_id.clone();

    let mut summary = search_track_with_priority(
        OrchestratorConfig {
            track_id: req.track_id.clone(),
            file_path: req.file_path,
            query: req.query,
            settings,
            secrets,
            bypass_cache: req.bypass_cache.unwrap_or(false),
            cancel_flag: cancel_flag.clone(),
            hold_synced_for_word: false,
            blocked_fingerprints: blocked,
            only_providers: req.providers,
        },
        &state.search_cache,
        &state.http_client,
        move |provider_result| {
            if !cancel_flag.load(Ordering::SeqCst) {
                let _ = app_c.emit(
                    "lyrics:search-provider-result",
                    ProviderSearchProgressEvent {
                        track_id: tid.clone(),
                        request_id: rid.clone(),
                        provider_result,
                    },
                );
            }
        },
    )
    .await;
    state.search_cache.flush();

    summary.request_id = req.request_id;
    let mut active = state.active_searches.lock().await;
    active.remove(&search_key);
    Ok(summary)
}

#[tauri::command]
pub async fn cancel_search(
    state: State<'_, Arc<AppState>>,
    req: CancelSearchPayload,
) -> Result<bool, String> {
    let mut active = state.active_searches.lock().await;
    let mut hit = false;
    if let Some(rid) = req.request_id {
        let key = format!("{}:{}", req.track_id, rid);
        if let Some(flag) = active.remove(&key) {
            flag.store(true, Ordering::SeqCst);
            hit = true;
        }
    } else {
        let prefix = format!("{}:", req.track_id);
        let keys: Vec<String> = active
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        for k in keys {
            if let Some(flag) = active.remove(&k) {
                flag.store(true, Ordering::SeqCst);
                hit = true;
            }
        }
    }
    Ok(hit)
}

#[tauri::command]
pub async fn retry_provider_search(
    state: State<'_, Arc<AppState>>,
    req: RetryProviderPayload,
) -> Result<RetryProviderSearchResponse, String> {
    let settings = state.effective_settings();
    let secrets = state.secrets_store.get_resolved();
    let blocked = state.removed_store.fingerprints();
    let res = run_single_provider(
        req.provider,
        &req.query,
        &settings,
        &secrets,
        &state.http_client,
        &state.search_cache,
        true,
    )
    .await;
    state.search_cache.flush();
    let _ = req.track_id;
    let _ = req.request_id;
    Ok(merge_retry_result(
        res,
        req.existing_candidates,
        &settings,
        &blocked,
    ))
}

#[tauri::command]
pub async fn batch_fetch_lyrics(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    track_ids: Vec<String>,
    parallel_tracks: Option<usize>,
) -> Result<Vec<BatchFetchItemResult>, String> {
    let tracks = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        g.tracks.clone()
    };
    let settings = state.effective_settings();
    let secrets = state.secrets_store.get_resolved();
    let app_c = app.clone();
    let app_t = app.clone();

    let results = state
        .batch_service
        .fetch_batch(
            &track_ids,
            &tracks,
            &settings,
            &secrets,
            &state.search_cache,
            &state.removed_store,
            &state.http_client,
            clamp_parallel(parallel_tracks),
            move |progress| {
                let _ = app_c.emit("batch:progress", progress);
            },
            move |update| {
                let _ = app_t.emit("batch:track", update);
            },
        )
        .await
        .map_err(|e| format!("{e}"))?;

    // Read the library again: it may have changed while the batch ran.
    let (folders, mut current) = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        (g.folders.clone(), g.tracks.clone())
    };
    if link_sure_videos(&mut current, &results) {
        if let Err(e) = state.update_library(folders, current) {
            crate::logging::warn("batch", &format!("Could not save video links: {e}"));
        }
    }
    Ok(results)
}

/// What this computer can offer a batch run, for the dialog shown before one starts.
#[tauri::command]
pub fn get_batch_plan() -> BatchPlan {
    plan_for(detect())
}

#[tauri::command]
pub async fn batch_cancel_fetch(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.batch_service.cancel();
    Ok(())
}

#[tauri::command]
pub async fn batch_save_lyrics(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    items: Vec<BatchSaveTrackInput>,
) -> Result<Vec<BatchSaveItemResult>, String> {
    let (folders, tracks) = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        (g.folders.clone(), g.tracks.clone())
    };
    let settings = state.effective_settings();
    let app_c = app.clone();
    let unload_fn = build_unload_handler(app, state.inner().clone());
    let results = state
        .batch_service
        .save_batch(
            items,
            &tracks,
            &folders,
            &settings,
            &state.drafts_store,
            &state.layer_records,
            &unload_fn,
            move |progress| {
                let _ = app_c.emit("batch:progress", progress);
            },
        )
        .await
        .map_err(|e| format!("{e}"))?;

    for r in &results {
        if let Some(ref updated) = r.updated_track {
            let _ = state.upsert_track(updated.clone());
        }
    }
    Ok(results)
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, Arc<AppState>>,
    patch: serde_json::Value,
) -> Result<AppSettings, String> {
    let current = state.effective_settings();
    let old_boidu_url = current.boidu_base_url.clone();
    let mut cur_val = serde_json::to_value(&current).map_err(|e| format!("{e}"))?;
    if let (Some(dst), Some(src)) = (cur_val.as_object_mut(), patch.as_object()) {
        for (k, v) in src {
            if k.starts_with("has") {
                continue;
            }
            dst.insert(k.clone(), v.clone());
        }
    }
    let parsed: AppSettings = serde_json::from_value(cur_val).map_err(|e| format!("{e}"))?;
    let clean = sanitize_settings(parsed);
    let saved = state
        .settings_store
        .save(clean)
        .map_err(|e| format!("{e}"))?;
    if saved.boidu_base_url != old_boidu_url {
        state.search_cache.invalidate_providers(&[ProviderId::Boidu]);
    }
    Ok(state.effective_settings())
}

#[tauri::command]
pub async fn reset_settings(state: State<'_, Arc<AppState>>) -> Result<AppSettings, String> {
    let old_boidu_url = state.effective_settings().boidu_base_url;
    let defaults = create_default_settings();
    let saved = state
        .settings_store
        .save(defaults)
        .map_err(|e| format!("{e}"))?;
    if saved.boidu_base_url != old_boidu_url {
        state.search_cache.invalidate_providers(&[ProviderId::Boidu]);
    }
    Ok(state.effective_settings())
}

#[tauri::command]
pub async fn get_secrets_status(state: State<'_, Arc<AppState>>) -> Result<SecretsStatus, String> {
    Ok(state.secrets_store.get_status())
}

#[tauri::command]
pub async fn set_secret(
    state: State<'_, Arc<AppState>>,
    req: SetSecretPayload,
) -> Result<AppSettings, String> {
    if matches!(req.key, SecretKeyName::MusixmatchToken) {
        let session = parse_musixmatch_manual_input(&req.value)?;
        state
            .secrets_store
            .set_musixmatch_session(&session.token, &session.app_id)
            .map_err(|e| format!("{e}"))?;
        invalidate_cache_for_secret(state.inner(), req.key);
        return Ok(state.effective_settings());
    }

    let value_to_store = match req.key {
        SecretKeyName::NeteaseCookie => normalize_netease_music_u(&req.value)?,
        _ => req.value,
    };

    state
        .secrets_store
        .set_secret(req.key, &value_to_store)
        .map_err(|e| format!("{e}"))?;

    invalidate_cache_for_secret(state.inner(), req.key);
    Ok(state.effective_settings())
}

#[tauri::command]
pub async fn delete_secret(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    key: SecretKeyName,
) -> Result<AppSettings, String> {
    state
        .secrets_store
        .delete_secret(key)
        .map_err(|e| format!("{e}"))?;
    match key {
        SecretKeyName::MusixmatchToken => {
            cancel_active_session(&state.mxm_auth).await;
            clear_musixmatch_webview_profile(&app, &state.user_data_dir).await;
        }
        SecretKeyName::NeteaseCookie => {
            cancel_active_session(&state.netease_auth).await;
            mark_and_clear_netease_webview(&app, &state.user_data_dir).await;
        }
        SecretKeyName::YtMusicCookies => {
            cancel_active_session(&state.ytm_auth).await;
            mark_and_clear_ytm_webview(&app, &state.user_data_dir).await;
        }
        _ => {}
    }
    invalidate_cache_for_secret(state.inner(), key);
    Ok(state.effective_settings())
}

#[tauri::command]
pub async fn ack_save_unload(
    state: State<'_, Arc<AppState>>,
    file_path: String,
) -> Result<(), String> {
    let mut waiters = state.unload_waiters.lock().await;
    if let Some(list) = waiters.remove(&file_path) {
        for tx in list {
            let _ = tx.send(());
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn get_blocked_network_requests(
    state: State<'_, Arc<AppState>>,
) -> Result<BlockedRequestsResponse, String> {
    Ok(BlockedRequestsResponse {
        requests: state.network_blocker.get_blocked_requests(),
    })
}

#[tauri::command]
pub async fn search_ytm_video_id(
    state: State<'_, Arc<AppState>>,
    track_id: String,
    query: ProviderSearchQuery,
) -> Result<YtmVideoCandidatesResponse, String> {
    let _ = track_id;
    let settings = state.effective_settings();
    let secrets = state.secrets_store.get_resolved();
    let (candidates, _) = crate::providers::adapters::ytmusic_innertube::search_videos(
        &query,
        settings.duration_tolerance_sec,
        &secrets,
        &state.http_client,
    )
    .await
    .map_err(|(_, msg)| msg)?;
    Ok(YtmVideoCandidatesResponse { candidates })
}

#[tauri::command]
pub async fn confirm_ytm_video_id(
    state: State<'_, Arc<AppState>>,
    track_id: String,
    video_id: String,
    method: String,
) -> Result<(), String> {
    let tracks = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        g.tracks.clone()
    };
    let mut track = tracks
        .into_iter()
        .find(|t| t.id == track_id)
        .ok_or_else(|| "Track not found in library.".to_string())?;
    track.youtube_video_id = Some(video_id);
    track.youtube_match_confidence = Some(if method == "user" { "sure" } else { "unsure" }.to_string());
    track.youtube_match_confirmed = Some(method);
    state.upsert_track(track).map_err(|e| format!("{e}"))?;
    state.search_cache.invalidate_providers(&[
        ProviderId::Limusic,
        ProviderId::Unison,
        ProviderId::YtmusicLyrics,
    ]);
    Ok(())
}

#[tauri::command]
pub async fn clear_ytm_video_id(
    state: State<'_, Arc<AppState>>,
    track_id: String,
) -> Result<(), String> {
    let tracks = {
        let g = state.library.read().map_err(|_| "Lock error".to_string())?;
        g.tracks.clone()
    };
    let Some(mut track) = tracks.into_iter().find(|t| t.id == track_id) else {
        return Ok(());
    };
    track.youtube_video_id = None;
    track.youtube_match_confidence = None;
    track.youtube_match_confirmed = None;
    state.upsert_track(track).map_err(|e| format!("{e}"))?;
    state.search_cache.invalidate_providers(&[
        ProviderId::Limusic,
        ProviderId::Unison,
        ProviderId::YtmusicLyrics,
    ]);
    Ok(())
}

#[tauri::command]
pub async fn get_ytm_video_id(
    state: State<'_, Arc<AppState>>,
    track_id: String,
) -> Result<Option<String>, String> {
    let g = state.library.read().map_err(|_| "Lock error".to_string())?;
    Ok(g.tracks
        .iter()
        .find(|t| t.id == track_id)
        .and_then(|t| t.youtube_video_id.clone()))
}

#[tauri::command]
pub async fn ytm_sign_in(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<YtmSignInResponse, String> {
    let (signed_in, settings) = sign_in_via_webview(&app, state.inner()).await?;
    Ok(YtmSignInResponse { signed_in, settings })
}

#[tauri::command]
pub async fn ytm_sign_out(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<AppSettings, String> {
    cancel_active_session(&state.ytm_auth).await;
    mark_and_clear_ytm_webview(&app, &state.user_data_dir).await;
    state
        .secrets_store
        .delete_secret(SecretKeyName::YtMusicCookies)
        .map_err(|e| format!("{e}"))?;
    let mut s = state.settings_store.load();
    s.has_yt_music_cookies = false;
    state.settings_store.save(s).map_err(|e| format!("{e}"))?;
    invalidate_cache_for_secret(state.inner(), SecretKeyName::YtMusicCookies);
    Ok(state.effective_settings())
}

#[tauri::command]
pub async fn ytm_get_auth_status(state: State<'_, Arc<AppState>>) -> Result<YtmAuthStatus, String> {
    let eff = state.effective_settings();
    Ok(YtmAuthStatus {
        signed_in: eff.has_yt_music_cookies,
        show_prompt: eff.yt_music_show_sign_in_prompt,
    })
}

#[tauri::command]
pub async fn ytm_set_show_prompt(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<(), String> {
    let mut s = state.settings_store.load();
    s.yt_music_show_sign_in_prompt = enabled;
    state.settings_store.save(s).map_err(|e| format!("{e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn ytm_cancel_sign_in(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    cancel_active_session(&state.ytm_auth).await;
    Ok(())
}

#[tauri::command]
pub async fn fetch_musixmatch_token(
    state: State<'_, Arc<AppState>>,
) -> Result<MxmTokenFetchResponse, String> {
    let (fetched, settings, error_message) = fetch_and_save_musixmatch_token(state.inner()).await;
    Ok(MxmTokenFetchResponse {
        fetched,
        settings,
        error_message,
    })
}

#[tauri::command]
pub async fn musixmatch_sign_in(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<YtmSignInResponse, String> {
    let (signed_in, settings) = sign_in_musixmatch_via_webview(&app, state.inner()).await?;
    Ok(YtmSignInResponse { signed_in, settings })
}

#[tauri::command]
pub async fn musixmatch_cancel_sign_in(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    cancel_active_session(&state.mxm_auth).await;
    Ok(())
}

#[tauri::command]
pub async fn netease_sign_in(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<YtmSignInResponse, String> {
    let (signed_in, settings) = sign_in_netease_via_webview(&app, state.inner()).await?;
    Ok(YtmSignInResponse { signed_in, settings })
}

#[tauri::command]
pub async fn netease_cancel_sign_in(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    cancel_active_session(&state.netease_auth).await;
    Ok(())
}

#[tauri::command]
pub async fn netease_sign_out(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<AppSettings, String> {
    cancel_active_session(&state.netease_auth).await;
    mark_and_clear_netease_webview(&app, &state.user_data_dir).await;
    state
        .secrets_store
        .delete_secret(SecretKeyName::NeteaseCookie)
        .map_err(|e| format!("{e}"))?;
    invalidate_cache_for_secret(state.inner(), SecretKeyName::NeteaseCookie);
    Ok(state.effective_settings())
}

#[tauri::command]
pub async fn list_removed_lyrics(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<RemovedLyricRecord>, String> {
    Ok(state.removed_store.list())
}

#[tauri::command]
pub async fn remove_lyric(
    state: State<'_, Arc<AppState>>,
    input: RemoveLyricInput,
) -> Result<Vec<RemovedLyricRecord>, String> {
    state.removed_store.add(input).map_err(|e| format!("{e}"))
}

#[tauri::command]
pub async fn restore_removed_lyrics(
    state: State<'_, Arc<AppState>>,
    fingerprints: Vec<String>,
) -> Result<Vec<RemovedLyricRecord>, String> {
    state
        .removed_store
        .restore(&fingerprints)
        .map_err(|e| format!("{e}"))
}

#[tauri::command]
pub async fn restore_all_removed_lyrics(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<RemovedLyricRecord>, String> {
    state
        .removed_store
        .restore_all()
        .map_err(|e| format!("{e}"))
}

#[tauri::command]
pub async fn log_client_event(level: String, scope: String, message: String) -> Result<(), String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let clean_scope = if scope.trim().is_empty() {
        "client".to_string()
    } else {
        format!("client:{}", scope.trim())
    };
    match level.trim().to_ascii_lowercase().as_str() {
        "error" => crate::logging::error(&clean_scope, trimmed),
        "warn" | "warning" => crate::logging::warn(&clean_scope, trimmed),
        _ => crate::logging::info(&clean_scope, trimmed),
    }
    Ok(())
}

#[allow(dead_code)]
fn _keep_save_mode_ref(_m: SaveMode) {}
