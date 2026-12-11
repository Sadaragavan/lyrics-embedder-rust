import { describe, expect, it } from 'vitest';
import {
  buildAiTransformInputLines,
  buildExportFileName,
  computeLyricFingerprint,
  exportLyrics,
  extractCreditNotes,
  findFreeTimestamp,
  formatLrcTimestamp,
  formatWordTimestamp,
  getAvailableExportFormats,
  getUsedTimestamps,
  hasWordTimestamps,
  normalizeLyrics,
  parseLrcTimestamp,
  parseLyrics,
  parseWordSegments,
  reorderByRolePriority,
  sanitizeExportFileName,
  serializeLyrics,
  shiftLyrics,
  shiftWordTimestamps,
  stripCreditLines,
  stripWordTimestamps,
} from '../../src/shared/lyrics';

describe('timestamps & word tags', () => {
  it('parses and formats timestamps with centisecond carry', () => {
    expect(parseLrcTimestamp('[01:23.45]')).toBe(83450);
    expect(parseLrcTimestamp('<00:05.5>')).toBe(5500);
    expect(parseLrcTimestamp('[00:61.00]')).toBeNull();
    expect(formatLrcTimestamp(59999)).toBe('[01:00.00]');
    expect(formatWordTimestamp(-500)).toBe('<00:00.00>');
  });

  it('finds free 10ms collision-free timestamps', () => {
    const doc = parseLyrics('[00:10.00]A\n[00:10.01]B');
    const used = getUsedTimestamps(doc);
    expect(findFreeTimestamp(used, 10000)).toBe(10020);
  });

  it('parses enhanced word segments including untimed prefixes and closing end tags', () => {
    const raw = 'Intro <00:01.00>Hel<00:01.25>lo <00:01.60>world<00:02.10>';
    expect(hasWordTimestamps(raw)).toBe(true);
    expect(stripWordTimestamps(raw)).toBe('Intro Hello world');

    const segs = parseWordSegments(raw);
    expect(segs).toEqual([
      { text: 'Intro ', startMs: null, endMs: 1000 },
      { text: 'Hel', startMs: 1000, endMs: 1250 },
      { text: 'lo ', startMs: 1250, endMs: 1600 },
      { text: 'world', startMs: 1600, endMs: 2100 },
    ]);

    expect(shiftWordTimestamps('<00:01.00>A <00:02.00>B', -1500)).toBe('<00:00.00>A <00:00.50>B');
  });
});

describe('parser, normalizer, serializer & roles', () => {
  it('strips BOM, normalizes CRLF, expands multi-timestamp prefixes, and bakes offset tags', () => {
    const raw = '\uFEFF[ti:Song]\r\n[ar:Artist]\r\n[offset:500]\r\n[length:03:00]\r\n[00:02.00][00:10.00]Chorus';
    const doc = parseLyrics(raw);
    expect(doc.type).toBe('synced');
    expect(doc.offsetAppliedMs).toBe(500);
    expect(doc.metadata).toEqual([
      { key: 'ti', value: 'Song' },
      { key: 'ar', value: 'Artist' },
    ]);
    expect(doc.lines.map((l) => l.timeMs)).toEqual([1500, 9500]);
  });

  it('orders multi-layer lines as primary -> translation -> romanization -> extra', () => {
    const ordered = reorderByRolePriority(
      ['extra', 'roma', 'trans', 'orig'],
      ['extra', 'romanization', 'translation', 'primary'],
    );
    expect(ordered.roles).toEqual(['primary', 'translation', 'romanization', 'extra']);
    expect(ordered.texts).toEqual(['orig', 'trans', 'roma', 'extra']);

    const doc = normalizeLyrics({
      lines: [
        {
          timeMs: 10000,
          texts: ['roma', 'trans', 'orig'],
          roles: ['romanization', 'translation', 'primary'],
        },
      ],
    });
    expect(serializeLyrics(doc)).toBe('[00:10.00]orig\n[00:10.00]trans\n[00:10.00]roma');
  });

  it('strips word timestamps in plain documents when keepWordTimestamps is false and preserves unconfirmed', () => {
    const doc = normalizeLyrics(
      {
        lines: [
          {
            timeMs: null,
            texts: ['<00:01.00>Line one\n<00:02.00>Line two'],
            roles: ['primary'],
            unconfirmed: true,
          },
        ],
      },
      { keepWordTimestamps: false },
    );
    expect(doc.type).toBe('plain');
    expect(doc.lines).toHaveLength(2);
    expect(doc.lines[0]!.texts[0]).toBe('Line one');
    expect(doc.lines[1]!.texts[0]).toBe('Line two');
    expect(doc.lines[1]!.unconfirmed).toBe(true);
  });

  it('shifts lyrics and extracts clean AI input lines from primary role only', () => {
    const doc = normalizeLyrics({
      lines: [
        {
          timeMs: 1000,
          texts: ['Trans', '<00:01.00>Word'],
          roles: ['translation', 'primary'],
        },
      ],
    });
    const shifted = shiftLyrics(doc, 1000, { keepWordTimestamps: true });
    expect(shifted.lines[0]!.timeMs).toBe(2000);
    expect(shifted.lines[0]!.texts[0]).toBe('<00:02.00>Word');
    expect(buildAiTransformInputLines(shifted)).toEqual([{ index: 0, text: 'Word' }]);
  });
});

describe('credit stripping, exports & fingerprints', () => {
  it('strips leading credit lines while preserving lyrics containing the word composer', () => {
    const raw = [
      '[00:00.00]作词 : Lyricist',
      '[00:00.50]Composer: Someone',
      '[00:10.00]She was a quiet composer in the rain',
      '[00:14.00]Second lyric line',
    ].join('\n');

    const { cleanedLyrics, creditNotes } = extractCreditNotes(raw);
    expect(creditNotes).toEqual(['作词 : Lyricist', 'Composer: Someone']);
    expect(cleanedLyrics).toBe(
      '[00:10.00]She was a quiet composer in the rain\n[00:14.00]Second lyric line',
    );
    expect(stripCreditLines(raw)).toBe(cleanedLyrics);
  });

  it('exports lrc, lrc-word, txt, srt, and vtt and sanitizes Windows reserved filenames', () => {
    const doc = parseLyrics('[00:01.00]<00:01.00>Hello <00:01.50>world\n[00:05.00]<00:05.00>Bye');
    expect(getAvailableExportFormats(doc)).toEqual(['lrc', 'lrc-word', 'txt', 'srt', 'vtt']);
    expect(exportLyrics(doc, 'lrc')).toBe('[00:01.00]Hello world\n[00:05.00]Bye');
    expect(exportLyrics(doc, 'lrc-word')).toBe('[00:01.00]<00:01.00>Hello <00:01.50>world\n[00:05.00]<00:05.00>Bye');
    expect(exportLyrics(doc, 'txt')).toBe('Hello world\nBye');
    expect(exportLyrics(doc, 'srt', 10000)).toContain('00:00:01,000 --> 00:00:05,000');
    expect(exportLyrics(doc, 'vtt', 10000)).toContain('WEBVTT\n\n00:00:01.000 --> 00:00:05.000');

    expect(sanitizeExportFileName('CON')).toBe('_CON');
    expect(sanitizeExportFileName('A:B*C?')).toBe('A_B_C_');
    expect(buildExportFileName('Artist', 'Title', 'lrc-word')).toBe('Artist - Title.lrc');
  });

  it('produces identical canonical fingerprints across BOM/CRLF variants', () => {
    const f1 = computeLyricFingerprint('\uFEFF[00:01.00]Line\r\n');
    const f2 = computeLyricFingerprint('[00:01.00]Line');
    expect(f1).toMatch(/^[0-9a-f]{28}$/);
    expect(f1).toBe(f2);
  });
});
