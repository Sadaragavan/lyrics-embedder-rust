import type { LrcMetadataTag, LyricDocument, LyricLine } from '../types';
import {
  KNOWN_LRC_METADATA_KEYS,
  normalizeLineEndings,
  normalizeLyrics,
  STRIPPED_METADATA_KEYS,
} from './normalizer';
import { LEADING_PREFIX_TIMESTAMPS_REGEX, parseTimestampParts, TIMESTAMP_BODY_SOURCE } from './timestamp';
import { shiftWordTimestamps } from './word-tags';

const METADATA_TAG_LINE_REGEX = /^\[([a-zA-Z]+):([^\]]*)\]$/;
const INDIVIDUAL_BRACKET_REGEX = new RegExp(`\\[${TIMESTAMP_BODY_SOURCE}\\]`, 'g');

/**
 * Parses raw LRC or plain text into a normalized `LyricDocument`.
 * Strips UTF-8 BOM, expands multi-timestamp prefixes, bakes `[offset:±ms]` into timestamps,
 * strips `[length:]`, and retains known header metadata tags.
 */
export function parseLyrics(raw: string): LyricDocument {
  const normalized = normalizeLineEndings(raw);
  if (normalized.trim().length === 0) {
    return {
      type: 'empty',
      lines: [],
      metadata: [],
      offsetAppliedMs: 0,
    };
  }

  const rawLines = normalized.split('\n');
  const metadata: LrcMetadataTag[] = [];
  const syncedEntries: LyricLine[] = [];
  const plainCandidateLines: string[] = [];
  let offsetAppliedMs = 0;

  for (const rawLine of rawLines) {
    const trimmed = rawLine.trim();
    const prefixMatch = LEADING_PREFIX_TIMESTAMPS_REGEX.exec(trimmed);

    if (prefixMatch && prefixMatch[1]) {
      const prefixBlock = prefixMatch[1];
      const remainder = (prefixMatch[5] ?? '').trim();
      const seenInPrefix = new Set<number>();
      const tagMatcher = new RegExp(INDIVIDUAL_BRACKET_REGEX.source, 'g');
      let tagMatch: RegExpExecArray | null;

      while ((tagMatch = tagMatcher.exec(prefixBlock)) !== null) {
        const minutes = tagMatch[1];
        const seconds = tagMatch[2];
        const fraction = tagMatch[3];
        if (minutes === undefined || seconds === undefined) {
          continue;
        }
        const timeMs = parseTimestampParts(minutes, seconds, fraction);
        if (timeMs === null || seenInPrefix.has(timeMs)) {
          continue;
        }
        seenInPrefix.add(timeMs);
        syncedEntries.push({
          timeMs,
          texts: [remainder],
        });
      }
      continue;
    }

    const metaMatch = METADATA_TAG_LINE_REGEX.exec(trimmed);
    if (metaMatch && metaMatch[1] !== undefined && metaMatch[2] !== undefined) {
      const key = metaMatch[1].trim().toLowerCase();
      const value = metaMatch[2].trim();
      if (KNOWN_LRC_METADATA_KEYS.has(key)) {
        if (key === 'offset') {
          const parsedOffset = Number.parseFloat(value);
          if (Number.isFinite(parsedOffset)) {
            offsetAppliedMs = Math.round(parsedOffset);
          }
          continue;
        }
        if (STRIPPED_METADATA_KEYS.has(key)) {
          continue;
        }
        metadata.push({ key, value });
        continue;
      }
    }

    plainCandidateLines.push(rawLine);
  }

  if (syncedEntries.length === 0) {
    return normalizeLyrics(
      {
        lines: plainCandidateLines.map((line) => ({
          timeMs: null,
          texts: [line],
        })),
        metadata,
        offsetAppliedMs: 0,
      },
      { keepWordTimestamps: true },
    );
  }

  const bakeDeltaMs = -offsetAppliedMs;
  const bakedEntries =
    bakeDeltaMs === 0
      ? syncedEntries
      : syncedEntries.map((entry) => ({
          timeMs: entry.timeMs === null ? null : Math.max(0, entry.timeMs + bakeDeltaMs),
          texts: entry.texts.map((text) => shiftWordTimestamps(text, bakeDeltaMs)),
        }));

  return normalizeLyrics(
    {
      lines: bakedEntries,
      metadata,
      offsetAppliedMs,
    },
    { keepWordTimestamps: true },
  );
}
