import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  AddFolderDialogResult,
  AiTransformResult,
  AppSettings,
  BatchFetchItemResult,
  BatchPlan,
  BatchProgressUpdate,
  BatchTrackUpdate,
  BatchSaveItemResult,
  DraftEntry,
  ElectronApi,
  ExportLyricsResult,
  GetBlockedNetworkRequestsResponse,
  ImportLrcDialogResult,
  LayerRecordsWarningPayload,
  LibraryScanPayload,
  LibraryStatePayload,
  MenuActionId,
  MxmTokenFetchResult,
  ProviderSearchCandidate,
  ProviderSearchProgressEvent,
  RetryProviderSearchResponse,
  RemovedLyricRecord,
  SaveTrackOutcome,
  SearchLyricsResponse,
  SecretsStatus,
  TrackInfo,
  YtmAuthStatus,
} from '../../../shared/types';

let overrideApi: ElectronApi | null = null;
let cachedTauriBridge: ElectronApi | null = null;

function subscribeTauriEvent<T>(eventName: string, cb: (payload: T) => void): () => void {
  let active = true;
  let unlistenFn: (() => void) | null = null;
  void listen<T>(eventName, (evt) => {
    if (active) {
      cb(evt.payload);
    }
  }).then((fn) => {
    if (!active) {
      fn();
    } else {
      unlistenFn = fn;
    }
  });

  return () => {
    active = false;
    unlistenFn?.();
    unlistenFn = null;
  };
}

function createTauriBridge(): ElectronApi {
  return {
    getLibraryState: () => invoke<LibraryStatePayload>('get_library_state'),
    addFolderDialog: () => invoke<AddFolderDialogResult>('add_folder_dialog'),
    addFolder: (folderPath) => invoke<LibraryScanPayload>('add_folder', { folderPath }),
    removeFolder: (folderPath) => invoke<LibraryScanPayload>('remove_folder', { folderPath }),
    rescanLibrary: () => invoke<LibraryScanPayload>('rescan_library', { full: false }),
    fullRescanLibrary: () => invoke<LibraryScanPayload>('rescan_library', { full: true }),
    saveTrackLyrics: (req) => invoke<SaveTrackOutcome>('save_track_lyrics', { req }),
    confirmLayerRoles: (req) => invoke<TrackInfo>('confirm_layer_roles', { req }),
    importLrcDialog: () => invoke<ImportLrcDialogResult>('import_lrc_dialog'),
    exportLyrics: (input) => invoke<ExportLyricsResult>('export_lyrics', { input }),
    aiTransformLyrics: (req) => invoke<AiTransformResult>('ai_transform_lyrics', { req }),
    loadDrafts: () => invoke<Record<string, DraftEntry>>('load_drafts'),
    saveDraft: (entry) => invoke<void>('save_draft', { entry }),
    deleteDraft: (trackId) => invoke<void>('delete_draft', { trackId }),
    getBatchPlan: () => invoke<BatchPlan>('get_batch_plan'),
    batchFetchLyrics: (trackIds, options) =>
      invoke<BatchFetchItemResult[]>('batch_fetch_lyrics', {
        trackIds,
        parallelTracks: options?.parallelTracks,
      }),
    batchCancelFetch: () => invoke<void>('batch_cancel_fetch'),
    batchSaveLyrics: (items) => invoke<BatchSaveItemResult[]>('batch_save_lyrics', { items }),
    onBatchProgress: (cb) => subscribeTauriEvent<BatchProgressUpdate>('batch:progress', cb),
    onBatchTrack: (cb) => subscribeTauriEvent<BatchTrackUpdate>('batch:track', cb),
    onMenuAction: (cb) => subscribeTauriEvent<MenuActionId>('app:menu-action', cb),
    searchLyrics: (req) => invoke<SearchLyricsResponse>('search_lyrics', { req }),
    cancelSearch: (req) => invoke<boolean>('cancel_search', { req }),
    retryProviderSearch: (req) => invoke<RetryProviderSearchResponse>('retry_provider_search', { req }),
    onSearchProviderResult: (cb) =>
      subscribeTauriEvent<ProviderSearchProgressEvent>('lyrics:search-provider-result', cb),
    updateSettings: (patch) => invoke<AppSettings>('update_settings', { patch }),
    resetSettings: () => invoke<AppSettings>('reset_settings'),
    getSecretsStatus: () => invoke<SecretsStatus>('get_secrets_status'),
    setSecret: (req) => invoke<AppSettings>('set_secret', { req }),
    deleteSecret: (key) => invoke<AppSettings>('delete_secret', { key }),
    onBeforeSaveUnload: (cb) => subscribeTauriEvent<string>('player:before-save-unload', cb),
    ackSaveUnload: (filePath) => invoke<void>('ack_save_unload', { filePath }),
    getTrackMediaUrl: (trackId) => convertFileSrc(trackId, 'media'),
    getBlockedNetworkRequests: () =>
      invoke<GetBlockedNetworkRequestsResponse>('get_blocked_network_requests'),
    onLayerRecordsWarning: (cb) =>
      subscribeTauriEvent<LayerRecordsWarningPayload>('layer-records:warning', cb),
    isE2ETestMode: () => false,
    searchYtMusicVideoId: (trackId, query) =>
      invoke<{ candidates: ProviderSearchCandidate[] }>('search_ytm_video_id', { trackId, query }),
    confirmYtMusicVideoId: (trackId, videoId, method) =>
      invoke<void>('confirm_ytm_video_id', { trackId, videoId, method }),
    clearYtMusicVideoId: (trackId) => invoke<void>('clear_ytm_video_id', { trackId }),
    getYtMusicVideoId: (trackId) => invoke<string | null>('get_ytm_video_id', { trackId }),
    ytMusicSignIn: () =>
      invoke<{ signedIn: boolean; settings: AppSettings }>('ytm_sign_in'),
    ytMusicSignOut: () => invoke<AppSettings>('ytm_sign_out'),
    ytMusicGetAuthStatus: () => invoke<YtmAuthStatus>('ytm_get_auth_status'),
    ytMusicSetShowPrompt: (enabled) => invoke<void>('ytm_set_show_prompt', { enabled }),
    ytMusicCancelSignIn: () => invoke<void>('ytm_cancel_sign_in'),
    fetchMusixmatchToken: () => invoke<MxmTokenFetchResult>('fetch_musixmatch_token'),
    musixmatchSignIn: () =>
      invoke<{ signedIn: boolean; settings: AppSettings }>('musixmatch_sign_in'),
    musixmatchCancelSignIn: () => invoke<void>('musixmatch_cancel_sign_in'),
    neteaseSignIn: () => invoke<{ signedIn: boolean; settings: AppSettings }>('netease_sign_in'),
    neteaseCancelSignIn: () => invoke<void>('netease_cancel_sign_in'),
    neteaseSignOut: () => invoke<AppSettings>('netease_sign_out'),
    listRemovedLyrics: () => invoke<RemovedLyricRecord[]>('list_removed_lyrics'),
    removeLyric: (input) => invoke<RemovedLyricRecord[]>('remove_lyric', { input }),
    restoreRemovedLyrics: (fingerprints) =>
      invoke<RemovedLyricRecord[]>('restore_removed_lyrics', { fingerprints }),
    restoreAllRemovedLyrics: () => invoke<RemovedLyricRecord[]>('restore_all_removed_lyrics'),
  };
}

/** Injects a mock `ElectronApi` implementation (used in renderer jsdom unit tests). */
export function setTestElectronApi(api: ElectronApi | null): void {
  overrideApi = api;
}

/** Resolves the typed backend bridge (Tauri v2 runtime or test override). */
export function getElectronApi(): ElectronApi {
  if (overrideApi) {
    return overrideApi;
  }
  if (typeof window !== 'undefined' && window.electronApi) {
    return window.electronApi;
  }
  if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
    if (!cachedTauriBridge) {
      cachedTauriBridge = createTauriBridge();
    }
    return cachedTauriBridge;
  }
  throw new Error('Desktop backend bridge is unavailable outside Tauri runtime.');
}

/** Sends a non-secret diagnostic entry to the Rust backend log file when running inside Tauri. */
export function reportClientLog(
  level: 'info' | 'warn' | 'error',
  scope: string,
  message: string,
): void {
  if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
    return;
  }
  void invoke<void>('log_client_event', { level, scope, message }).catch(() => undefined);
}
