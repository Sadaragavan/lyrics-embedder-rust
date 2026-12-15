import type { TrackInfo } from './audio';
import type {
  BatchFetchItemResult,
  BatchPlan,
  BatchProgressUpdate,
  BatchRunOptions,
  BatchTrackUpdate,
  BatchSaveItemResult,
  BatchSaveTrackInput,
  ConfirmLayerRolesRequest,
  DraftEntry,
  ImportLrcDialogResult,
  MenuActionId,
  SaveResult,
} from './batch';
import type { LyricExportFormat, LyricLayerRole, LyricType } from './lyrics';
import type {
  LocalSidecarCandidate,
  ProviderId,
  ProviderSearchCandidate,
  ProviderSearchProgressEvent,
  ProviderSearchQuery,
  ProviderSearchResult,
} from './provider';
import type { AiTransformRequest, AiTransformResult, AppSettings, SaveMode, SecretKeyName, SecretsStatus } from './settings';

export const MEDIA_PROTOCOL_SCHEME = 'media';
export const MEDIA_TRACK_HOST = 'track';

/** Builds the canonical custom-protocol URL for streaming an authorized library track. */
export function getTrackMediaUrl(trackId: string): string {
  return `${MEDIA_PROTOCOL_SCHEME}://${MEDIA_TRACK_HOST}/${encodeURIComponent(trackId)}`;
}

export const IPC_CHANNELS = {
  GET_LIBRARY_STATE: 'library:get-state',
  ADD_FOLDER_DIALOG: 'library:add-folder-dialog',
  ADD_FOLDER: 'library:add-folder',
  REMOVE_FOLDER: 'library:remove-folder',
  RESCAN_LIBRARY: 'library:rescan',
  FULL_RESCAN_LIBRARY: 'library:full-rescan',
  SAVE_TRACK_LYRICS: 'lyrics:save-track',
  CONFIRM_LAYER_ROLES: 'lyrics:confirm-layer-roles',
  IMPORT_LRC_DIALOG: 'lyrics:import-lrc-dialog',
  EXPORT_LYRICS: 'lyrics:export',
  AI_TRANSFORM_LYRICS: 'ai:transform-lyrics',
  SEARCH_LYRICS: 'lyrics:search',
  CANCEL_SEARCH: 'lyrics:cancel-search',
  RETRY_PROVIDER_SEARCH: 'lyrics:retry-provider',
  SEARCH_PROVIDER_RESULT: 'lyrics:search-provider-result',
  LOAD_DRAFTS: 'drafts:load',
  SAVE_DRAFT: 'drafts:save',
  DELETE_DRAFT: 'drafts:delete',
  BATCH_FETCH_LYRICS: 'batch:fetch-lyrics',
  BATCH_CANCEL_FETCH: 'batch:cancel-fetch',
  BATCH_SAVE_LYRICS: 'batch:save-lyrics',
  BATCH_PROGRESS: 'batch:progress',
  BATCH_TRACK: 'batch:track',
  GET_BATCH_PLAN: 'batch:get-plan',
  UPDATE_SETTINGS: 'settings:update',
  RESET_SETTINGS: 'settings:reset',
  GET_SECRETS_STATUS: 'secrets:get-status',
  SET_SECRET: 'secrets:set',
  DELETE_SECRET: 'secrets:delete',
  MENU_ACTION: 'app:menu-action',
  BEFORE_SAVE_UNLOAD: 'player:before-save-unload',
  ACK_SAVE_UNLOAD: 'player:ack-save-unload',
  GET_BLOCKED_NETWORK_REQUESTS: 'test:get-blocked-network-requests',
  LAYER_RECORDS_WARNING: 'layer-records:warning',
  SEARCH_YTM_VIDEO_ID: 'ytmusic:search-video-id',
  CONFIRM_YTM_VIDEO_ID: 'ytmusic:confirm-video-id',
  CLEAR_YTM_VIDEO_ID: 'ytmusic:clear-video-id',
  GET_YTM_VIDEO_ID: 'ytmusic:get-video-id',
  YTM_SIGN_IN: 'ytmusic:sign-in',
  YTM_SIGN_OUT: 'ytmusic:sign-out',
  YTM_GET_AUTH_STATUS: 'ytmusic:get-auth-status',
  YTM_SET_SHOW_PROMPT: 'ytmusic:set-show-prompt',
  YTM_CANCEL_SIGN_IN: 'ytmusic:cancel-sign-in',
  REMOVED_LYRICS_LIST: 'removed-lyrics:list',
  REMOVED_LYRICS_ADD: 'removed-lyrics:add',
  REMOVED_LYRICS_RESTORE: 'removed-lyrics:restore',
  REMOVED_LYRICS_RESTORE_ALL: 'removed-lyrics:restore-all',
} as const;

export type IpcChannel = (typeof IPC_CHANNELS)[keyof typeof IPC_CHANNELS];

export interface RemovedLyricRecord {
  fingerprint: string;
  provider: ProviderId;
  title: string;
  artist: string;
  album: string;
  lyricType: LyricType;
  lineCount: number;
  snippetLines: string[];
  removedAt: number;
}

export interface RemoveLyricInput {
  rawLyrics: string;
  provider: ProviderId;
  title: string;
  artist: string;
  album: string;
  lyricType: LyricType;
  lineCount: number;
}

export interface LibraryStatePayload {
  folders: string[];
  tracks: TrackInfo[];
  settings: AppSettings;
  drafts: Record<string, DraftEntry>;
  draftRoles?: Record<string, LyricLayerRole[][]>;
}

export interface LibraryScanStats {
  scanned: number;
  updated: number;
  added: number;
  removed: number;
  reRead: number;
}

export interface LibraryScanPayload {
  folders: string[];
  tracks: TrackInfo[];
  stats?: LibraryScanStats;
}

export interface AddFolderDialogResult extends LibraryScanPayload {
  canceled: boolean;
}

export interface SaveTrackLyricsInput {
  filePath: string;
  rawLyrics: string;
  mode?: SaveMode;
  removeExtraLyricTags?: boolean;
  createBackup?: boolean;
  lineRoles?: LyricLayerRole[][];
}

export interface SaveTrackOutcome {
  result: SaveResult;
  updatedTrack?: TrackInfo;
}

export interface SearchLyricsInput {
  trackId: string;
  requestId: string;
  query: ProviderSearchQuery;
  filePath?: string;
  providers?: ProviderId[];
  bypassCache?: boolean;
}

export interface CancelSearchInput {
  trackId: string;
  requestId?: string;
}

export interface RetryProviderSearchInput {
  trackId: string;
  requestId: string;
  provider: ProviderId;
  query: ProviderSearchQuery;
  filePath?: string;
  /** Candidates already on screen, re-ranked by the backend together with the retried ones. */
  existingCandidates?: ProviderSearchCandidate[];
}

export interface RetryProviderSearchResponse {
  result: ProviderSearchResult;
  mergedCandidates: ProviderSearchCandidate[];
}

export interface SearchLyricsResponse {
  trackId: string;
  requestId: string;
  results: ProviderSearchResult[];
  mergedCandidates: ProviderSearchCandidate[];
  localSidecar: LocalSidecarCandidate | null;
  canceled?: boolean;
}

export interface ExportLyricsInput {
  rawLyrics: string;
  format: LyricExportFormat;
  artist: string;
  title: string;
  durationMs?: number | null;
}

export interface ExportLyricsResult {
  canceled: boolean;
  filePath?: string;
}

export interface SetSecretInput {
  key: SecretKeyName;
  value: string;
}

export interface LayerRecordsWarningPayload {
  message: string;
  detail?: string;
}

export interface BlockedNetworkRequest {
  url: string;
  timestamp: number;
}

export interface GetBlockedNetworkRequestsResponse {
  requests: BlockedNetworkRequest[];
}

export interface YtmAuthStatus {
  signedIn: boolean;
  showPrompt: boolean;
}

export interface MxmTokenFetchResult {
  fetched: boolean;
  settings: AppSettings;
  errorMessage?: string;
}

export interface ElectronApi {
  getLibraryState(): Promise<LibraryStatePayload>;
  addFolderDialog(): Promise<AddFolderDialogResult>;
  addFolder(folderPath: string): Promise<LibraryScanPayload>;
  removeFolder(folderPath: string): Promise<LibraryScanPayload>;
  rescanLibrary(): Promise<LibraryScanPayload>;
  fullRescanLibrary(): Promise<LibraryScanPayload>;
  saveTrackLyrics(req: SaveTrackLyricsInput): Promise<SaveTrackOutcome>;
  confirmLayerRoles(req: ConfirmLayerRolesRequest): Promise<TrackInfo>;
  importLrcDialog(): Promise<ImportLrcDialogResult>;
  exportLyrics(input: ExportLyricsInput): Promise<ExportLyricsResult>;
  aiTransformLyrics(req: AiTransformRequest): Promise<AiTransformResult>;
  loadDrafts(): Promise<Record<string, DraftEntry>>;
  saveDraft(entry: DraftEntry, lineRoles?: LyricLayerRole[][]): Promise<void>;
  deleteDraft(trackId: string): Promise<void>;
  getBatchPlan(): Promise<BatchPlan>;
  batchFetchLyrics(trackIds: string[], options?: BatchRunOptions): Promise<BatchFetchItemResult[]>;
  batchCancelFetch(): Promise<void>;
  batchSaveLyrics(items: BatchSaveTrackInput[]): Promise<BatchSaveItemResult[]>;
  onBatchProgress(cb: (update: BatchProgressUpdate) => void): () => void;
  onBatchTrack(cb: (update: BatchTrackUpdate) => void): () => void;
  onMenuAction(cb: (action: MenuActionId) => void): () => void;
  searchLyrics(req: SearchLyricsInput): Promise<SearchLyricsResponse>;
  cancelSearch(req: CancelSearchInput): Promise<boolean>;
  retryProviderSearch(req: RetryProviderSearchInput): Promise<RetryProviderSearchResponse>;
  onSearchProviderResult(cb: (event: ProviderSearchProgressEvent) => void): () => void;
  updateSettings(patch: Partial<AppSettings>): Promise<AppSettings>;
  resetSettings(): Promise<AppSettings>;
  getSecretsStatus(): Promise<SecretsStatus>;
  setSecret(req: SetSecretInput): Promise<AppSettings>;
  deleteSecret(key: SecretKeyName): Promise<AppSettings>;
  onBeforeSaveUnload(cb: (filePath: string) => void): () => void;
  ackSaveUnload(filePath: string): Promise<void>;
  getTrackMediaUrl(trackId: string): string;
  getBlockedNetworkRequests(): Promise<GetBlockedNetworkRequestsResponse>;
  onLayerRecordsWarning(cb: (payload: LayerRecordsWarningPayload) => void): () => void;
  isE2ETestMode(): boolean;
  searchYtMusicVideoId(
    trackId: string,
    query: ProviderSearchQuery,
  ): Promise<{ candidates: ProviderSearchCandidate[] }>;
  confirmYtMusicVideoId(trackId: string, videoId: string, method: 'auto' | 'user'): Promise<void>;
  clearYtMusicVideoId(trackId: string): Promise<void>;
  getYtMusicVideoId(trackId: string): Promise<string | null>;
  ytMusicSignIn(): Promise<{ signedIn: boolean; settings: AppSettings }>;
  ytMusicSignOut(): Promise<AppSettings>;
  ytMusicGetAuthStatus(): Promise<YtmAuthStatus>;
  ytMusicSetShowPrompt(enabled: boolean): Promise<void>;
  ytMusicCancelSignIn(): Promise<void>;
  fetchMusixmatchToken(): Promise<MxmTokenFetchResult>;
  musixmatchSignIn(): Promise<{ signedIn: boolean; settings: AppSettings }>;
  musixmatchCancelSignIn(): Promise<void>;
  neteaseSignIn(): Promise<{ signedIn: boolean; settings: AppSettings }>;
  neteaseCancelSignIn(): Promise<void>;
  neteaseSignOut(): Promise<AppSettings>;
  listRemovedLyrics(): Promise<RemovedLyricRecord[]>;
  removeLyric(input: RemoveLyricInput): Promise<RemovedLyricRecord[]>;
  restoreRemovedLyrics(fingerprints: string[]): Promise<RemovedLyricRecord[]>;
  restoreAllRemovedLyrics(): Promise<RemovedLyricRecord[]>;
}
