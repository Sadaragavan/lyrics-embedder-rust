import type { WordSegment } from '../types';
import {
  formatTimestampBody,
  LEADING_BRACKET_TIMESTAMPS_ONLY_REGEX,
  parseTimestampParts,
  TIMESTAMP_BODY_SOURCE,
} from './timestamp';

const INLINE_ANGLE_REGEX = new RegExp(`<${TIMESTAMP_BODY_SOURCE}>`);
const INLINE_BRACKET_REGEX = new RegExp(`\\[${TIMESTAMP_BODY_SOURCE}\\]`);
const WORD_PARSE_GLOBAL = new RegExp(
  `(?:<${TIMESTAMP_BODY_SOURCE}>|\\[${TIMESTAMP_BODY_SOURCE}\\])`,
  'g',
);

/** Returns true if `text` carries inline `<mm:ss.xx>` word tags or post-prefix `[mm:ss.xx]` word tags. */
export function hasWordTimestamps(text: string): boolean {
  if (INLINE_ANGLE_REGEX.test(text)) {
    return true;
  }
  const withoutLeadingBrackets = text.replace(LEADING_BRACKET_TIMESTAMPS_ONLY_REGEX, '');
  return INLINE_BRACKET_REGEX.test(withoutLeadingBrackets);
}

/** Returns true if `text` contains any `<...>` or `[...]` timestamp token anywhere. */
export function hasAnyTimestampToken(text: string): boolean {
  return INLINE_ANGLE_REGEX.test(text) || INLINE_BRACKET_REGEX.test(text);
}

/**
 * Removes inline word timestamp tags without inserting artificial spaces inside split syllables,
 * collapsing consecutive horizontal whitespace and trimming ends.
 */
export function stripWordTimestamps(text: string): string {
  return text
    .replace(WORD_PARSE_GLOBAL, '')
    .replace(/[ \t]{2,}/g, ' ')
    .trim();
}

/**
 * Parses inline `<mm:ss.xx>` or `[mm:ss.xx]` word timing tokens into contiguous display segments.
 * Preserves untimed leading text and propagates closing empty tags onto the preceding segment's `endMs`.
 */
export function parseWordSegments(text: string): WordSegment[] {
  const matches: Array<{ index: number; length: number; startMs: number }> = [];
  const matcher = new RegExp(WORD_PARSE_GLOBAL.source, 'g');
  let m: RegExpExecArray | null;

  while ((m = matcher.exec(text)) !== null) {
    const minutes = m[1] ?? m[4];
    const seconds = m[2] ?? m[5];
    const fraction = m[3] ?? m[6];
    if (minutes === undefined || seconds === undefined) {
      continue;
    }
    const parsedMs = parseTimestampParts(minutes, seconds, fraction);
    if (parsedMs === null) {
      continue;
    }
    matches.push({ index: m.index, length: m[0].length, startMs: parsedMs });
  }

  if (matches.length === 0) {
    return [{ text, startMs: null, endMs: null }];
  }

  const rawSegments: WordSegment[] = [];
  const firstMatch = matches[0]!;
  if (firstMatch.index > 0) {
    rawSegments.push({
      text: text.slice(0, firstMatch.index),
      startMs: null,
      endMs: firstMatch.startMs,
    });
  }

  for (let i = 0; i < matches.length; i += 1) {
    const current = matches[i]!;
    const next = matches[i + 1];
    const sliceStart = current.index + current.length;
    const sliceEnd = next ? next.index : text.length;
    rawSegments.push({
      text: text.slice(sliceStart, sliceEnd),
      startMs: current.startMs,
      endMs: next ? next.startMs : null,
    });
  }

  // Collapse trailing empty closing tags into the previous segment's endMs.
  const segments: WordSegment[] = [];
  for (let i = 0; i < rawSegments.length; i += 1) {
    const seg = rawSegments[i]!;
    if (seg.startMs !== null && seg.text === '' && segments.length > 0) {
      const prev = segments[segments.length - 1]!;
      prev.endMs = seg.startMs;
      continue;
    }
    segments.push(seg);
  }

  return segments.length > 0 ? segments : [{ text: '', startMs: null, endMs: null }];
}

/** Shifts all valid inline `<mm:ss.xx>` and `[mm:ss.xx]` tokens by `deltaMs`, clamped to `>= 0`. */
export function shiftWordTimestamps(text: string, deltaMs: number): string {
  if (!Number.isFinite(deltaMs) || deltaMs === 0) {
    return text;
  }

  return text.replace(new RegExp(WORD_PARSE_GLOBAL.source, 'g'), (fullMatch, m1, s1, f1, m2, s2, f2) => {
    const isAngle = fullMatch.startsWith('<');
    const minutes = (m1 ?? m2) as string | undefined;
    const seconds = (s1 ?? s2) as string | undefined;
    const fraction = (f1 ?? f2) as string | undefined;
    if (!minutes || !seconds) {
      return fullMatch;
    }
    const parsedMs = parseTimestampParts(minutes, seconds, fraction);
    if (parsedMs === null) {
      return fullMatch;
    }
    const shifted = Math.max(0, parsedMs + deltaMs);
    const body = formatTimestampBody(shifted);
    return isAngle ? `<${body}>` : `[${body}]`;
  });
}
