import {
  formatWordTimestamp,
  getEffectiveLineRoles,
  hasWordTimestamps,
  reorderByRolePriority,
} from '../lyrics';
import type { LyricDocument, LyricLayerRole, LyricLine } from '../types';
import { refreshRows } from './dp-aligner';
import type { AlignRole, AlignRow } from './types';

function replaceRows(rows: readonly AlignRow[], changes: Map<number, AlignRow>): AlignRow[] {
  return rows.map((row, idx) => changes.get(idx) ?? row);
}

/** Moves the last `count` tokens of a row to the start of the next row. */
export function moveTrailingToNext(rows: readonly AlignRow[], rowIndex: number, count = 1): AlignRow[] {
  const row = rows[rowIndex];
  const next = rows[rowIndex + 1];
  if (!row || !next || count <= 0 || row.tokens.length === 0) return [...rows];
  const n = Math.min(count, row.tokens.length);
  const moved = row.tokens.slice(row.tokens.length - n);
  const changes = new Map<number, AlignRow>();
  changes.set(rowIndex, { ...row, tokens: row.tokens.slice(0, row.tokens.length - n) });
  changes.set(rowIndex + 1, { ...next, tokens: [...moved, ...next.tokens] });
  return refreshRows(replaceRows(rows, changes));
}

/** Moves the first `count` tokens of a row to the end of the previous row. */
export function moveLeadingToPrev(rows: readonly AlignRow[], rowIndex: number, count = 1): AlignRow[] {
  const row = rows[rowIndex];
  const prev = rows[rowIndex - 1];
  if (!row || !prev || count <= 0 || row.tokens.length === 0) return [...rows];
  const n = Math.min(count, row.tokens.length);
  const moved = row.tokens.slice(0, n);
  const changes = new Map<number, AlignRow>();
  changes.set(rowIndex, { ...row, tokens: row.tokens.slice(n) });
  changes.set(rowIndex - 1, { ...prev, tokens: [...prev.tokens, ...moved] });
  return refreshRows(replaceRows(rows, changes));
}

/** Moves every token at or after `tokenIndex` to the next row, or every token before it to the previous one. */
export function splitRowAt(
  rows: readonly AlignRow[],
  rowIndex: number,
  tokenIndex: number,
  direction: 'next' | 'prev',
): AlignRow[] {
  const row = rows[rowIndex];
  if (!row) return [...rows];
  if (direction === 'next') {
    return moveTrailingToNext(rows, rowIndex, row.tokens.length - tokenIndex);
  }
  return moveLeadingToPrev(rows, rowIndex, tokenIndex);
}

/** Pulls the next row's tokens up into this row (and empties the next). */
export function mergeNextIntoRow(rows: readonly AlignRow[], rowIndex: number): AlignRow[] {
  const row = rows[rowIndex];
  const next = rows[rowIndex + 1];
  if (!row || !next) return [...rows];
  const changes = new Map<number, AlignRow>();
  changes.set(rowIndex, {
    ...row,
    tokens: [...row.tokens, ...next.tokens],
    sourceLines: [...row.sourceLines, ...next.sourceLines],
  });
  changes.set(rowIndex + 1, { ...next, tokens: [], sourceLines: [] });
  return refreshRows(replaceRows(rows, changes));
}

/** Empties a row (the primary line will have no text in this layer). */
export function clearRow(rows: readonly AlignRow[], rowIndex: number): AlignRow[] {
  const row = rows[rowIndex];
  if (!row) return [...rows];
  return refreshRows(replaceRows(rows, new Map([[rowIndex, { ...row, tokens: [], sourceLines: [] }]])));
}

/** Replaces a row's text with free-typed words (timing is dropped). */
export function setRowText(rows: readonly AlignRow[], rowIndex: number, text: string): AlignRow[] {
  const row = rows[rowIndex];
  if (!row) return [...rows];
  const tokens = text
    .split(/\s+/)
    .filter(Boolean)
    .map((t) => ({ text: t, startMs: null }));
  return refreshRows(replaceRows(rows, new Map([[rowIndex, { ...row, tokens }]])));
}

/** Shifts every word time by `deltaMs`. */
export function shiftAllRows(rows: readonly AlignRow[], deltaMs: number): AlignRow[] {
  return refreshRows(
    rows.map((row) => ({
      ...row,
      lineTimeMs: row.lineTimeMs === null ? null : Math.max(0, row.lineTimeMs + deltaMs),
      tokens: row.tokens.map((t) => (t.startMs === null ? t : { ...t, startMs: Math.max(0, t.startMs + deltaMs) })),
    })),
  );
}

/** Text for one row, with inline `<mm:ss.xx>` tags where words are timed. */
export function rowToText(row: Pick<AlignRow, 'tokens'>): string {
  return row.tokens
    .map((t) => (t.startMs === null ? t.text : `${formatWordTimestamp(t.startMs)}${t.text}`))
    .join(' ');
}

export function rowPlainText(row: Pick<AlignRow, 'tokens'>): string {
  return row.tokens.map((t) => t.text).join(' ');
}

/** Writes the rows into the document as the given layer, replacing any previous layer of that role. */
export function buildAlignedDocument(
  doc: LyricDocument,
  rows: readonly AlignRow[],
  role: AlignRole,
): LyricDocument {
  const byDocIndex = new Map<number, AlignRow>();
  rows.forEach((row) => byDocIndex.set(row.docIndex, row));

  const lines: LyricLine[] = doc.lines.map((line, docIndex) => {
    const oldRoles = getEffectiveLineRoles(line);
    const texts: string[] = [];
    const roles: LyricLayerRole[] = [];
    line.texts.forEach((text, i) => {
      if (oldRoles[i] === role) return;
      texts.push(text);
      roles.push(oldRoles[i]!);
    });
    const row = byDocIndex.get(docIndex);
    if (row && row.tokens.length > 0) {
      texts.push(rowToText(row));
      roles.push(role);
    }
    const ordered = reorderByRolePriority(texts, roles);
    return { ...line, texts: ordered.texts, roles: ordered.roles };
  });

  const hasWord = lines.some((l) => l.texts.some((t) => hasWordTimestamps(t)));
  const type = hasWord ? 'word' : doc.type === 'plain' || doc.type === 'empty' ? 'synced' : doc.type;
  return { ...doc, type, lines };
}
