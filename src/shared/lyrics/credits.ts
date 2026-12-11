import { LEADING_PREFIX_TIMESTAMPS_REGEX } from './timestamp';
import { stripWordTimestamps } from './word-tags';

const CREDIT_LABEL_PATTERNS = [
  '作词',
  '作曲',
  '编曲',
  '制作人',
  '监制',
  '混音',
  '母带',
  '录音',
  '和声',
  '吉他',
  '贝斯',
  '鼓',
  '键盘',
  '弦乐',
  '词',
  '曲',
  '编',
  '唱',
  '演唱',
  '原唱',
  '翻唱',
  'op',
  'sp',
  'lyrics(?:\\s+by)?',
  'written\\s+by',
  'composed\\s+by',
  'composer',
  'lyricist',
  'arranger',
  'arranged\\s+by',
  'producer',
  'produced\\s+by',
  'mixed\\s+by',
  'mastered\\s+by',
  'vocal\\s+by',
  'vocals',
  'music\\s+by',
];

const CREDIT_LINE_REGEX = new RegExp(
  `^(?:${CREDIT_LABEL_PATTERNS.join('|')})\\s*[:：]`,
  'i',
);

const LRC_HEADER_LINE_REGEX = /^\[[a-zA-Z]+:[^\]]*\]$/;

export interface CreditExtractionResult {
  cleanedLyrics: string;
  creditNotes: string[];
}

function stripLeadingLrcPrefixes(line: string): string {
  const match = LEADING_PREFIX_TIMESTAMPS_REGEX.exec(line);
  if (!match) {
    return line;
  }
  return (match[5] ?? '').trim();
}

function isLeadingCreditContent(rawLine: string): boolean {
  const contentOnly = stripWordTimestamps(stripLeadingLrcPrefixes(rawLine.trim()));
  if (contentOnly.length === 0) {
    return false;
  }
  return CREDIT_LINE_REGEX.test(contentOnly);
}

/**
 * Extracts and removes leading provider credit/metadata lines (e.g. `作词 : ...`, `Composer: ...`)
 * from the top of lyric text while preserving normal lyric lines even if they contain credit words.
 */
export function extractCreditNotes(rawLyrics: string): CreditExtractionResult {
  const normalized = rawLyrics.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n');
  const lines = normalized.split('\n');
  const kept: string[] = [];
  const creditNotes: string[] = [];

  let inLeadingSection = true;
  for (const line of lines) {
    const trimmed = line.trim();
    if (!inLeadingSection) {
      kept.push(line);
      continue;
    }

    if (trimmed.length === 0 || LRC_HEADER_LINE_REGEX.test(trimmed)) {
      kept.push(line);
      continue;
    }

    if (isLeadingCreditContent(line)) {
      const note = stripWordTimestamps(stripLeadingLrcPrefixes(trimmed));
      if (note.length > 0) {
        creditNotes.push(note);
      }
      continue;
    }

    inLeadingSection = false;
    kept.push(line);
  }

  return {
    cleanedLyrics: kept.join('\n').replace(/^\n+/, ''),
    creditNotes,
  };
}

/** Strips leading provider credit lines and returns cleaned lyric text. */
export function stripCreditLines(rawLyrics: string): string {
  return extractCreditNotes(rawLyrics).cleanedLyrics;
}
