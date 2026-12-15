import type { LyricLayerRole, LyricType } from './lyrics';
import type { ProviderId } from './provider';
import type { SaveMode } from './settings';
import type { TrackInfo } from './audio';

export type TrackStatusFilter =
  | 'all'
  | 'missing'
  | 'word'
  | 'synced'
  | 'plain'
  | 'sidecar'
  | 'draft'
  | 'role_alert';

export interface DraftEntry {
  trackId: string;
  filePath: string;
  rawText: string;
  keepWordTimestamps: boolean;
  updatedAtMs: number;
}

export interface BatchProgressUpdate {
  total: number;
  completed: number;
  succeeded: number;
  failed: number;
  currentTrackId: string | null;
  currentFileName: string | null;
}

export type BatchFetchStatus = 'matched' | 'needs_review' | 'no_match' | 'error' | 'canceled';

/** One track's step in a batch fetch. `status` is null while it is being searched. */
export interface BatchTrackUpdate {
  trackId: string;
  status: BatchFetchStatus | null;
  provider?: ProviderId;
  lyricType?: LyricType;
  /** How long the track took, once finished. */
  elapsedMs?: number;
  message?: string;
}

export interface MachineProfile {
  /** Threads the program may run on at once. */
  logicalCores: number;
  totalMemoryMb: number | null;
  freeMemoryMb: number | null;
}

export interface BatchSpeedOption {
  id: string;
  label: string;
  /** How many songs are searched at once. */
  parallelTracks: number;
  description: string;
}

/** What this computer can offer a batch run, and the option that suits it. */
export interface BatchPlan {
  machine: MachineProfile;
  options: BatchSpeedOption[];
  /** The most songs a batch may work on at once; the slider's upper end. */
  maxParallelTracks: number;
  recommendedId: string;
  reason: string;
}

export interface BatchRunOptions {
  parallelTracks: number;
}

export interface BatchFetchItemResult {
  trackId: string;
  fileName: string;
  status: BatchFetchStatus;
  provider?: ProviderId;
  lyricType?: LyricType;
  rawLyrics?: string;
  errorMessage?: string;
  reviewReasons?: string[];
  lineRoles?: LyricLayerRole[][];
  /** Sources first found to be unreachable while searching this track. */
  regionBlocked?: ProviderId[];
  /** The YouTube Music video this run chose for a track that had none. */
  youtubeMatch?: BatchVideoMatch;
}

export interface BatchVideoMatch {
  videoId: string;
  title: string;
  artist: string;
  /** Sure picks are saved to the track; unsure ones are used for this run only. */
  sure: boolean;
}

export interface BatchSaveTrackInput {
  trackId: string;
  filePath: string;
  rawLyrics: string;
  mode?: SaveMode;
  lineRoles?: LyricLayerRole[][];
}

export interface SaveLyricsRequest {
  filePath: string;
  rawLyrics: string;
  mode: SaveMode;
  removeExtraLyricTags?: boolean;
  createBackup?: boolean;
}

export interface SaveResult {
  ok: boolean;
  filePath: string;
  sidecarLrcPath: string | null;
  wroteEmbedded: boolean;
  wroteSidecar: boolean;
  verifiedType: LyricType;
  errorMessage?: string;
  backupPath?: string;
  warningMessage?: string;
}

export interface BatchSaveItemResult {
  trackId: string;
  fileName: string;
  filePath: string;
  result: SaveResult;
  updatedTrack?: TrackInfo;
}

export type MenuActionId =
  | 'add-folder'
  | 'import-lrc'
  | 'save-track'
  | 'batch-save'
  | 'normalize'
  | 'revert'
  | 'open-settings'
  | 'mode-stage'
  | 'mode-timeline'
  | 'mode-source'
  | 'mode-discover'
  | 'toggle-checkboxes'
  | 'command-palette'
  | 'play-pause'
  | 'seek-back'
  | 'seek-forward'
  | 'undo'
  | 'redo';

export interface ImportLrcDialogResult {
  canceled: boolean;
  filePath?: string;
  rawText?: string;
}

export interface ConfirmLayerRolesRequest {
  trackId: string;
  lineRoles: LyricLayerRole[][];
  rawLyrics: string;
}
