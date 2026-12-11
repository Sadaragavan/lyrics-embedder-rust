import {
  getEffectiveLineRoles,
  hasWordTimestamps,
  parseWordSegments,
  stripWordTimestamps,
} from '../lyrics';
import type { LyricDocument, LyricLayerRole } from '../types';
import {
  DEFAULT_ALIGN_TOLERANCE_MS,
  type AlignOptions,
  type AlignRow,
  type AlignStatus,
  type AlignToken,
  type IncomingLine,
  type PrimaryLine,
} from './types';

const COST_CAP_MS = 4000;
const MERGE_PENALTY = 1500;
const SKIP_PENALTY = 1500;

/** Splits an incoming line's raw text into word tokens. */
export function tokenizeIncoming(line: IncomingLine): AlignToken[] {
  if (hasWordTimestamps(line.text)) {
    const tokens: AlignToken[] = [];
    for (const seg of parseWordSegments(line.text)) {
      const parts = seg.text.split(/\s+/).filter(Boolean);
      parts.forEach((part, idx) => {
        // Only the first part of a segment carries the timestamp.
        tokens.push({ text: part, startMs: idx === 0 ? seg.startMs : null });
      });
    }
    return tokens;
  }
  return stripWordTimestamps(line.text)
    .split(/\s+/)
    .filter(Boolean)
    .map((text) => ({ text, startMs: null }));
}

/** Collects the lines of a document that can receive secondary text. */
export function getPrimaryLines(doc: LyricDocument): PrimaryLine[] {
  const result: PrimaryLine[] = [];
  doc.lines.forEach((line, docIndex) => {
    if (line.timeMs === null) return;
    const roles = getEffectiveLineRoles(line);
    const idx = roles.indexOf('primary');
    const raw = idx >= 0 ? (line.texts[idx] ?? '') : '';
    const text = stripWordTimestamps(raw);
    if (text.length === 0) return;
    result.push({ docIndex, timeMs: line.timeMs, text });
  });
  return result;
}

/** Extracts incoming lines from one text layer of a parsed document. */
export function getIncomingLines(doc: LyricDocument, role: LyricLayerRole = 'primary'): IncomingLine[] {
  const result: IncomingLine[] = [];
  for (const line of doc.lines) {
    const roles = getEffectiveLineRoles(line);
    const idx = roles.indexOf(role);
    const raw = idx >= 0 ? (line.texts[idx] ?? '') : '';
    if (stripWordTimestamps(raw).length === 0) continue;
    result.push({ timeMs: line.timeMs, text: raw });
  }
  return result;
}

function firstTokenTime(tokens: AlignToken[], fallback: number | null): number | null {
  for (const t of tokens) {
    if (t.startMs !== null) return t.startMs;
  }
  return fallback;
}

function rowStatus(row: Pick<AlignRow, 'tokens' | 'sourceLines' | 'deltaMs'>, toleranceMs: number): AlignStatus {
  if (row.tokens.length === 0) return 'empty';
  if (row.sourceLines.length > 1) return 'merged';
  if (row.deltaMs !== null && Math.abs(row.deltaMs) > toleranceMs) return 'drift';
  return 'match';
}

/**
 * Assigns each incoming line to a primary line, keeping order (monotonic), allowing several
 * incoming lines per primary line (a split) and primary lines without text (a gap).
 */
function assignLines(primary: PrimaryLine[], incoming: IncomingLine[], offsetMs: number): number[] {
  const m = primary.length;
  const n = incoming.length;
  if (m === 0 || n === 0) return [];

  const hasAllTimes = incoming.every((l) => l.timeMs !== null);
  if (!hasAllTimes) {
    // No usable timing: spread by order.
    return incoming.map((_, i) => (n === 1 ? 0 : Math.round((i * (m - 1)) / (n - 1))));
  }

  const INF = Number.POSITIVE_INFINITY;
  const cost: number[][] = [];
  const from: number[][] = [];
  for (let i = 0; i < n; i += 1) {
    cost.push(new Array<number>(m).fill(INF));
    from.push(new Array<number>(m).fill(-1));
    const t = (incoming[i]!.timeMs as number) + offsetMs;
    for (let j = 0; j < m; j += 1) {
      const own = Math.min(Math.abs(t - primary[j]!.timeMs), COST_CAP_MS);
      if (i === 0) {
        cost[i]![j] = own + SKIP_PENALTY * j * 0.25;
        continue;
      }
      let best = INF;
      let bestFrom = -1;
      for (let k = 0; k <= j; k += 1) {
        const prev = cost[i - 1]![k]!;
        if (prev === INF) continue;
        const step = k === j ? MERGE_PENALTY : SKIP_PENALTY * (j - k - 1) * 0.5;
        const total = prev + step;
        if (total < best) {
          best = total;
          bestFrom = k;
        }
      }
      if (best !== INF) {
        cost[i]![j] = best + own;
        from[i]![j] = bestFrom;
      }
    }
  }

  let endJ = 0;
  let endCost = INF;
  for (let j = 0; j < m; j += 1) {
    const c = cost[n - 1]![j]!;
    if (c < endCost) {
      endCost = c;
      endJ = j;
    }
  }
  const out = new Array<number>(n).fill(0);
  let j = endJ;
  for (let i = n - 1; i >= 0; i -= 1) {
    out[i] = j;
    j = from[i]![j]!;
    if (j < 0 && i > 0) j = 0;
  }
  return out;
}

function finalizeRow(row: AlignRow, lineTime: number | null, toleranceMs: number): AlignRow {
  const start = firstTokenTime(row.tokens, lineTime);
  const deltaMs = start === null || row.tokens.length === 0 ? null : start - row.primaryTimeMs;
  const next: AlignRow = { ...row, lineTimeMs: lineTime, deltaMs };
  next.status = rowStatus(next, toleranceMs);
  return next;
}

/** Builds the starting rows: one per primary line, filled with the best-matching incoming words. */
export function alignIncoming(
  primary: PrimaryLine[],
  incoming: IncomingLine[],
  options: AlignOptions = {},
): AlignRow[] {
  const toleranceMs = options.toleranceMs ?? DEFAULT_ALIGN_TOLERANCE_MS;
  const offsetMs = options.offsetMs ?? 0;
  const assignment = assignLines(primary, incoming, offsetMs);

  const rows: AlignRow[] = primary.map((p) => ({
    docIndex: p.docIndex,
    primaryTimeMs: p.timeMs,
    primaryText: p.text,
    tokens: [],
    sourceLines: [],
    lineTimeMs: null,
    deltaMs: null,
    status: 'empty' as AlignStatus,
  }));
  const firstLineTime = new Map<number, number | null>();

  incoming.forEach((line, i) => {
    const rowIdx = assignment[i];
    if (rowIdx === undefined) return;
    const row = rows[rowIdx]!;
    const tokens = tokenizeIncoming(line).map((t) => ({
      text: t.text,
      startMs: t.startMs === null ? null : t.startMs + offsetMs,
    }));
    row.tokens.push(...tokens);
    row.sourceLines.push(i);
    if (!firstLineTime.has(rowIdx)) {
      firstLineTime.set(rowIdx, line.timeMs === null ? null : line.timeMs + offsetMs);
    }
  });

  return rows.map((row, idx) => finalizeRow(row, firstLineTime.get(idx) ?? null, toleranceMs));
}

/** Recomputes delta and status for every row (after edits). */
export function refreshRows(rows: readonly AlignRow[], toleranceMs = DEFAULT_ALIGN_TOLERANCE_MS): AlignRow[] {
  return rows.map((row) => {
    const start = firstTokenTime(row.tokens, row.lineTimeMs);
    const deltaMs = start === null || row.tokens.length === 0 ? null : start - row.primaryTimeMs;
    const next: AlignRow = { ...row, deltaMs };
    next.status = rowStatus(next, toleranceMs);
    return next;
  });
}
