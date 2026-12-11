/** Lyric timing precision classification (preference: word > synced > plain > empty). */
export type LyricType = 'word' | 'synced' | 'plain' | 'empty';

/** Disk origin of a track's active lyrics. */
export type LyricSourceKind = 'embedded' | 'sidecar' | 'both' | 'none';

/** Role assigned to an individual layer inside a lyric line. */
export type LyricLayerRole = 'primary' | 'translation' | 'romanization' | 'extra';

/** Role selection when mapping candidate columns into an editor document. */
export type CandidateColumnTargetRole =
  | 'primary'
  | 'translation'
  | 'romanization'
  | 'extra'
  | 'none';

/** Verification status of saved multi-layer role records against disk contents. */
export type LayerRoleResolutionStatus =
  | 'ok'
  | 'unconfirmed'
  | 'changed_externally'
  | 'ambiguous_move';

/** Single parsed timing slice inside an enhanced word-timed lyric text. */
export interface WordSegment {
  text: string;
  startMs: number | null;
  endMs: number | null;
}

/** One line entry along the lyric timeline. */
export interface LyricLine {
  timeMs: number | null;
  texts: string[];
  roles?: LyricLayerRole[];
  unconfirmed?: boolean;
}

/** LRC header tag pair (`[key:value]`), excluding transient directives like `[offset:]`. */
export interface LrcMetadataTag {
  key: string;
  value: string;
}

/** Canonical normalized lyrics document representation. */
export interface LyricDocument {
  type: LyricType;
  lines: LyricLine[];
  metadata: LrcMetadataTag[];
  offsetAppliedMs: number;
}

/** Flexible document shape accepted by parsing, shifting, and serialization helpers. */
export interface LyricDocumentLike {
  type?: LyricType;
  lines: ReadonlyArray<{
    timeMs: number | null;
    texts: readonly string[];
    roles?: readonly LyricLayerRole[];
    unconfirmed?: boolean;
  }>;
  metadata?: readonly LrcMetadataTag[];
  offsetAppliedMs?: number;
}

/** Options controlling LRC serialization output. */
export interface LyricSerializeOptions {
  keepWordTimestamps?: boolean;
}

/** Extracted layer column belonging to a search candidate or sidecar. */
export interface CandidateLayerColumn {
  id: string;
  label: string;
  suggestedRole: CandidateColumnTargetRole;
  rawLyrics: string;
  document: LyricDocument;
}

/** Supported file export targets for lyric text. */
export type LyricExportFormat = 'lrc' | 'lrc-word' | 'txt' | 'srt' | 'vtt';
