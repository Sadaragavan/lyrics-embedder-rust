import type { CandidateLayerColumn, LyricDocument, LyricLayerRole, LyricType } from './lyrics';

/** Built-in lyric and video-matching provider identifiers. */
export type ProviderId =
  | 'limusic'
  | 'lrclib'
  | 'boidu'
  | 'unison'
  | 'lyricsplus'
  | 'netease'
  | 'qqmusic'
  | 'kugou'
  | 'musixmatch'
  | 'ytmusic-lyrics'
  | 'ytmusic-search';

/** User-configured provider toggle and priority rank. */
export interface ProviderConfig {
  id: ProviderId;
  enabled: boolean;
  priority: number;
}

/** Query parameters passed into provider adapters. */
export interface ProviderSearchQuery {
  title: string;
  artist: string;
  album?: string;
  durationSec?: number;
  queryText?: string;
  /** Search-keyword override for the artist; scoring always uses `artist`. */
  artistText?: string;
  youtubeVideoId?: string;
  youtubeMatchConfidence?: 'sure' | 'unsure' | null;
}

/** Display attribution metadata for a fetched lyric candidate. */
export interface ProviderAttribution {
  displayName: string;
  url?: string;
}

/** Scored, normalized lyric or video match candidate returned by providers. */
export interface ProviderSearchCandidate {
  id: string;
  provider: ProviderId;
  title: string;
  artist: string;
  album: string;
  durationSec: number | null;
  lyricType: LyricType;
  rawLyrics: string;
  document: LyricDocument;
  hasTranslation: boolean;
  hasRomanization: boolean;
  instrumental: boolean;
  likelyMatch: boolean;
  checkReasons: string[];
  sources: ProviderId[];
  /** Ids of every result shown as this card because it is identical, itself included. */
  mergedIds?: string[];
  layers?: CandidateLayerColumn[];
  durationDiffSec: number | null;
  titleSimilarity: number;
  artistSimilarity: number;
  versionMismatch?: string | null;
  partNumberMismatch?: string | null;
  timestampSanityIssues?: string[];
  attribution?: ProviderAttribution;
  sourceUrl?: string;
  /** Optional external video identifier (used by ytmusic-search / limusic). */
  videoId?: string;
  /** Optional stripped leading credit note lines kept for reference. */
  creditNotes?: string[];
}

export type ProviderErrorCode =
  | 'network'
  | 'timeout'
  | 'rate_limited'
  | 'auth_required'
  | 'captcha_blocked'
  | 'region_blocked'
  | 'not_supported'
  | 'parse_error'
  | 'unknown'
  | 'canceled';

/** Result returned by a single provider run. */
export interface ProviderSearchResult {
  provider: ProviderId;
  ok: boolean;
  candidates: ProviderSearchCandidate[];
  elapsedMs: number;
  errorMessage?: string;
  errorCode?: ProviderErrorCode;
  instrumentalDetected?: boolean;
  /** Set when a provider was intentionally not dispatched (for example no Musixmatch token). */
  skippedReason?: 'token_required' | 'missing_ytm_video' | string;
}

/** Streaming search progress notification pushed to the renderer. */
export interface ProviderSearchProgressEvent {
  trackId: string;
  requestId: string;
  providerResult: ProviderSearchResult;
}

/** Sibling `.lrc` candidate discovered next to an audio file. */
export interface LocalSidecarCandidate {
  filePath: string;
  rawLyrics: string;
  document: LyricDocument;
  layers?: CandidateLayerColumn[];
  lineRoles?: LyricLayerRole[][];
}
