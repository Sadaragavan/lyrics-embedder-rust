import { normalizeLineEndings, serializeLyrics } from './normalizer';
import { parseLyrics } from './parser';

export const REMOVED_LYRICS_MAX_RECORDS = 5000;
export const REMOVED_LYRIC_SNIPPET_LINES = 4;
export const REMOVED_LYRIC_SNIPPET_LINE_MAX = 120;

/** Canonical text representation for hashing embedded/sidecar lyric bytes. */
export function computeNormalizedLyricsText(rawLyrics: string): string {
  return normalizeLineEndings(rawLyrics).trim();
}

function cyrb53(str: string, seed = 0): number {
  let h1 = 0xdeadbeef ^ seed;
  let h2 = 0x41c6ce57 ^ seed;
  for (let i = 0; i < str.length; i += 1) {
    const ch = str.charCodeAt(i);
    h1 = Math.imul(h1 ^ ch, 2654435761);
    h2 = Math.imul(h2 ^ ch, 1597334677);
  }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507);
  h1 ^= Math.imul(h2 ^ (h2 >>> 13), 3266489909);
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507);
  h2 ^= Math.imul(h1 ^ (h1 >>> 13), 3266489909);
  return 4294967296 * (2097151 & h2) + (h1 >>> 0);
}

/**
 * Produces a stable 28-character lowercase hex fingerprint over canonically serialized lyrics
 * using dual-seed `cyrb53` hashing.
 */
export function computeLyricFingerprint(rawLyrics: string): string {
  const parsed = parseLyrics(rawLyrics);
  const canonical =
    parsed.type === 'empty'
      ? computeNormalizedLyricsText(rawLyrics)
      : serializeLyrics(parsed, { keepWordTimestamps: true });

  const h1 = cyrb53(canonical, 0).toString(16).padStart(14, '0');
  const h2 = cyrb53(canonical, 0x9e3779b9).toString(16).padStart(14, '0');
  return `${h1.slice(-14)}${h2.slice(-14)}`;
}

/** Validates a 28-character lowercase hex lyric fingerprint. */
export function isValidFingerprint(value: unknown): value is string {
  return typeof value === 'string' && /^[0-9a-f]{28}$/.test(value);
}

/** Extracts compact plain-text preview lines for the Removed Lyrics list. */
export function buildSnippetLines(rawLyrics: string): string[] {
  const parsed = parseLyrics(rawLyrics);
  const lines: string[] = [];
  for (const line of parsed.lines) {
    const firstNonEmpty = line.texts.find((t) => t.trim().length > 0);
    if (!firstNonEmpty) {
      continue;
    }
    const clean = firstNonEmpty.replace(/<[^>]+>/g, '').trim();
    if (clean.length === 0) {
      continue;
    }
    lines.push(
      clean.length > REMOVED_LYRIC_SNIPPET_LINE_MAX
        ? `${clean.slice(0, REMOVED_LYRIC_SNIPPET_LINE_MAX - 1)}…`
        : clean,
    );
    if (lines.length >= REMOVED_LYRIC_SNIPPET_LINES) {
      break;
    }
  }
  return lines;
}
