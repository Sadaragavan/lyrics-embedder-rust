import type { LyricLayerRole } from '../types';

export type AlignRole = Extract<LyricLayerRole, 'romanization' | 'translation'>;

export interface AlignToken {
  text: string;
  /** Word start in ms, or null when the incoming layer has no word timing. */
  startMs: number | null;
}

export interface IncomingLine {
  timeMs: number | null;
  text: string;
}

export interface PrimaryLine {
  /** Index of the line in the document. */
  docIndex: number;
  timeMs: number;
  text: string;
}

export type AlignStatus = 'match' | 'drift' | 'merged' | 'empty';

export interface AlignRow {
  docIndex: number;
  primaryTimeMs: number;
  primaryText: string;
  tokens: AlignToken[];
  /** Indexes of incoming lines that contributed (informational). */
  sourceLines: number[];
  /** Start time of the incoming line(s) that fed this row, used when words carry no timing. */
  lineTimeMs: number | null;
  /** Start of the incoming material minus the primary start, or null if unknown. */
  deltaMs: number | null;
  status: AlignStatus;
}

export interface AlignOptions {
  /** Delta at or below which a row counts as a clean match. */
  toleranceMs?: number;
  /** Shift applied to all incoming times before aligning. */
  offsetMs?: number;
}

export interface CrossingSuggestion {
  rowIndex: number;
  direction: 'next' | 'prev';
  /** Number of tokens to move across the boundary. */
  count: number;
}

export interface AlignSummary {
  total: number;
  matched: number;
  drifting: number;
  merged: number;
  empty: number;
  crossings: number;
  /** True when nothing needs attention. */
  perfect: boolean;
}

export const DEFAULT_ALIGN_TOLERANCE_MS = 300;
