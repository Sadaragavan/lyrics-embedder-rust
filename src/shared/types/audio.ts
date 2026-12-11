import type {
  LayerRoleResolutionStatus,
  LyricDocument,
  LyricLayerRole,
  LyricSourceKind,
  LyricType,
} from './lyrics';

/** Audio container formats supported by scanner, TagLib worker, and player. */
export type AudioFormat = 'flac' | 'opus' | 'm4a' | 'mp3' | 'wav';

export const SUPPORTED_AUDIO_FORMATS: readonly AudioFormat[] = [
  'flac',
  'opus',
  'm4a',
  'mp3',
  'wav',
] as const;

/** Additional lyric tag frames or subkeys found in audio metadata. */
export interface ExtraLyricTag {
  key: string;
  value: string;
}

/** Normalized audio track metadata parsed via TagLib. */
export interface TrackMetadata {
  title: string;
  artist: string;
  album: string;
  albumArtist: string;
  durationSec: number;
  trackNumber: number | null;
  year: number | null;
}

/** Derived status summary for quick track filtering and badge rendering. */
export interface LyricStatusBadge {
  lyricType: LyricType;
  source: LyricSourceKind;
  hasEmbedded: boolean;
  hasSidecar: boolean;
  extraTagCount: number;
}

/** Canonical scanned track descriptor managed across main and renderer. */
export interface TrackInfo {
  id: string;
  filePath: string;
  fileName: string;
  folderPath: string;
  format: AudioFormat;
  fileSizeBytes: number;
  modifiedAtMs: number;
  sidecarModifiedAtMs?: number | null;
  metadata: TrackMetadata;
  embeddedLyricsRaw: string | null;
  extraLyricTags: ExtraLyricTag[];
  sidecarLrcPath: string | null;
  sidecarLyricsRaw: string | null;
  activeLyrics: LyricDocument;
  status: LyricStatusBadge;
  isReadOnly?: boolean;
  savedLineRoles?: LyricLayerRole[][];
  layerRoleStatus?: LayerRoleResolutionStatus;
  ambiguousRoleOptions?: Array<{ label: string; lineRoles: LyricLayerRole[][] }>;
  youtubeVideoId?: string;
  youtubeMatchConfidence?: 'sure' | 'unsure' | null;
  youtubeMatchConfirmed?: 'auto' | 'user' | null;
}
