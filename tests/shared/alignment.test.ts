import { describe, expect, it } from 'vitest';
import {
  alignIncoming,
  applyAllCrossings,
  buildAlignedDocument,
  clearRow,
  findCrossings,
  getIncomingLines,
  getPrimaryLines,
  mergeNextIntoRow,
  moveLeadingToPrev,
  moveTrailingToNext,
  rowPlainText,
  shiftAllRows,
  splitRowAt,
  summarizeRows,
} from '../../src/shared/alignment';
import { normalizeLyrics, parseLyrics } from '../../src/shared/lyrics';

const PRIMARY = normalizeLyrics(
  parseLyrics('[00:10.00]one\n[00:14.00]two\n[00:18.00]three\n[00:22.00]four'),
  { keepWordTimestamps: true },
);

function run(raw: string, offsetMs = 0) {
  const primary = getPrimaryLines(PRIMARY);
  const incoming = getIncomingLines(parseLyrics(raw));
  return alignIncoming(primary, incoming, { offsetMs });
}

describe('alignment engine', () => {
  it('reports a perfect match', () => {
    const rows = run('[00:10.05]<00:10.05>a <00:10.50>b\n[00:14.02]c\n[00:18.00]d\n[00:22.10]e');
    const s = summarizeRows(rows);
    expect(s.perfect).toBe(true);
    expect(s.matched).toBe(4);
  });

  it('merges a split line into one row', () => {
    const rows = run('[00:10.05]a b\n[00:12.00]c d\n[00:14.02]e\n[00:18.00]f\n[00:22.10]g');
    expect(rowPlainText(rows[0]!)).toBe('a b c d');
    expect(rows[0]!.status).toBe('merged');
    expect(rows[1]!.tokens).toHaveLength(1);
  });

  it('flags drift and fixes it with shift all', () => {
    const raw = '[00:11.50]<00:11.50>a\n[00:15.50]<00:15.50>b\n[00:19.50]<00:19.50>c\n[00:23.50]<00:23.50>d';
    const rows = run(raw);
    expect(summarizeRows(rows).drifting).toBe(4);
    const fixed = shiftAllRows(rows, -1500);
    expect(summarizeRows(fixed).perfect).toBe(true);
  });

  it('shifts line-timed layers without word timing too', () => {
    const rows = run('[00:11.50]a\n[00:15.50]b\n[00:19.50]c\n[00:23.50]d');
    expect(summarizeRows(rows).drifting).toBe(4);
    expect(summarizeRows(shiftAllRows(rows, -1500)).perfect).toBe(true);
  });

  it('detects and fixes words crossing a line boundary', () => {
    const raw =
      '[00:10.00]<00:10.00>a <00:11.00>b <00:14.00>c\n[00:14.20]<00:14.20>d\n[00:18.00]<00:18.00>e\n[00:22.00]<00:22.00>f';
    const rows = run(raw);
    expect(findCrossings(rows)).toEqual([{ rowIndex: 0, direction: 'next', count: 1 }]);
    const fixed = applyAllCrossings(rows);
    expect(rowPlainText(fixed[0]!)).toBe('a b');
    expect(rowPlainText(fixed[1]!)).toBe('c d');
    expect(findCrossings(fixed)).toHaveLength(0);
  });

  it('does not treat a word that starts slightly early as crossing', () => {
    const raw =
      '[00:10.00]<00:10.00>a <00:11.00>b\n[00:13.88]<00:13.88>c <00:14.50>d\n[00:18.00]<00:18.00>e\n[00:22.00]<00:22.00>f';
    expect(findCrossings(run(raw))).toHaveLength(0);
  });

  it('handles an ad-lib repeated more times than the primary', () => {
    const raw = '[00:10.00]a\n[00:14.00]b\n[00:15.00]b\n[00:16.00]b\n[00:18.00]c\n[00:22.00]d';
    const rows = run(raw);
    expect(rowPlainText(rows[1]!)).toBe('b b b');
    expect(rowPlainText(rows[2]!)).toBe('c');
  });

  it('spreads untimed lines by order', () => {
    const rows = run('a\nb\nc\nd');
    expect(rows.map((r) => rowPlainText(r))).toEqual(['a', 'b', 'c', 'd']);
  });

  it('supports manual move, merge and clear', () => {
    let rows = run('[00:10.00]a b\n[00:14.00]c\n[00:18.00]d\n[00:22.00]e');
    rows = moveTrailingToNext(rows, 0, 1);
    expect(rowPlainText(rows[1]!)).toBe('b c');
    rows = mergeNextIntoRow(rows, 0);
    expect(rowPlainText(rows[0]!)).toBe('a b c');
    expect(rows[1]!.status).toBe('empty');
    rows = clearRow(rows, 0);
    expect(rows[0]!.tokens).toHaveLength(0);
  });

  it('writes the aligned layer into the document with word tags kept', () => {
    const rows = run('[00:10.00]<00:10.00>a <00:10.50>b\n[00:14.00]c\n[00:18.00]d\n[00:22.00]e');
    const doc = buildAlignedDocument(PRIMARY, rows, 'romanization');
    expect(doc.type).toBe('word');
    expect(doc.lines[0]!.roles).toEqual(['primary', 'romanization']);
    expect(doc.lines[0]!.texts[1]).toBe('<00:10.00>a <00:10.50>b');
    expect(doc.lines[1]!.texts[1]).toBe('c');
  });

  it('moves leading words up only when more than 500ms early and supports split/moveLeadingToPrev', () => {
    const raw =
      '[00:10.00]<00:10.00>a\n[00:13.40]<00:13.40>early <00:14.00>b\n[00:18.00]<00:18.00>c\n[00:22.00]<00:22.00>d';
    const rows = run(raw);
    expect(findCrossings(rows)).toEqual([{ rowIndex: 1, direction: 'prev', count: 1 }]);
    const fixed = applyAllCrossings(rows);
    expect(rowPlainText(fixed[0]!)).toBe('a early');
    expect(rowPlainText(fixed[1]!)).toBe('b');

    const split = splitRowAt(fixed, 0, 1, 'next');
    expect(rowPlainText(split[0]!)).toBe('a');
    expect(rowPlainText(split[1]!)).toBe('early b');

    const movedBack = moveLeadingToPrev(split, 1, 1);
    expect(rowPlainText(movedBack[0]!)).toBe('a early');
  });
});
