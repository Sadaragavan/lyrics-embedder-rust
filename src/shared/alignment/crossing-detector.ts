import { moveLeadingToPrev, moveTrailingToNext } from './row-ops';
import type { AlignRow, AlignStatus, AlignSummary, CrossingSuggestion } from './types';

/**
 * Typical lead or lag of the incoming layer: the median start offset of rows that came from a
 * single incoming line. Word-timed layers are often a steady few hundred ms behind the primary.
 */
export function estimateLagMs(rows: readonly AlignRow[]): number {
  const deltas = rows
    .filter((r) => r.tokens.length > 0 && r.deltaMs !== null && r.sourceLines.length === 1)
    .map((r) => r.deltaMs as number)
    .sort((a, b) => a - b);
  if (deltas.length < 3) return 0;
  const mid = Math.floor(deltas.length / 2);
  return deltas.length % 2 === 1 ? deltas[mid]! : Math.round((deltas[mid - 1]! + deltas[mid]!) / 2);
}

/**
 * Finds words that sit on the wrong side of a line boundary: trailing words that start at (or
 * just before) the next primary line, or leading words that start well before this line began.
 * Singers often come in slightly ahead of a line stamp, so the leading margin is wide.
 * Only word-timed tokens can be judged.
 */
export function findCrossings(
  rows: readonly AlignRow[],
  trailMarginMs = 150,
  lagMs: number = estimateLagMs(rows),
  leadMarginMs = 500,
): CrossingSuggestion[] {
  const out: CrossingSuggestion[] = [];
  rows.forEach((row, rowIndex) => {
    const next = rows[rowIndex + 1];
    if (next) {
      let count = 0;
      for (let i = row.tokens.length - 1; i >= 0; i -= 1) {
        const t = row.tokens[i]!;
        if (t.startMs !== null && t.startMs - lagMs >= next.primaryTimeMs - trailMarginMs) count += 1;
        else break;
      }
      if (count > 0 && count < row.tokens.length) out.push({ rowIndex, direction: 'next', count });
    }
    const prev = rows[rowIndex - 1];
    if (prev) {
      let count = 0;
      for (const t of row.tokens) {
        if (t.startMs !== null && t.startMs - lagMs < row.primaryTimeMs - leadMarginMs) count += 1;
        else break;
      }
      if (count > 0 && count < row.tokens.length) out.push({ rowIndex, direction: 'prev', count });
    }
  });
  return out;
}

/** Applies every crossing suggestion, working iteratively against a fixed median lag estimate. */
export function applyAllCrossings(rows: readonly AlignRow[]): AlignRow[] {
  let current = [...rows];
  // Judge crossings against one steady lag so it cannot shift as words move.
  const lagMs = estimateLagMs(rows);
  for (let guard = 0; guard < rows.length * 4; guard += 1) {
    const s = findCrossings(current, 150, lagMs)[0];
    if (!s) break;
    current =
      s.direction === 'next'
        ? moveTrailingToNext(current, s.rowIndex, s.count)
        : moveLeadingToPrev(current, s.rowIndex, s.count);
  }
  return current;
}

export function summarizeRows(rows: readonly AlignRow[]): AlignSummary {
  const count = (s: AlignStatus) => rows.filter((r) => r.status === s).length;
  const crossings = findCrossings(rows).length;
  const matched = count('match');
  const drifting = count('drift');
  const merged = count('merged');
  const empty = count('empty');
  return {
    total: rows.length,
    matched,
    drifting,
    merged,
    empty,
    crossings,
    perfect: drifting === 0 && merged === 0 && empty === 0 && crossings === 0,
  };
}
