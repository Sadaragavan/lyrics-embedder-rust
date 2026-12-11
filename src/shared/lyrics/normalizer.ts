import type { LrcMetadataTag, LyricDocument, LyricDocumentLike, LyricLayerRole, LyricLine, LyricSerializeOptions, LyricType } from '../types';
import { defaultRoleForIndex, getEffectiveLineRoles, reorderByRolePriority } from './roles';
import { formatLrcTimestamp, roundTimeMs } from './timestamp';
import { hasAnyTimestampToken, shiftWordTimestamps, stripWordTimestamps } from './word-tags';

export const KNOWN_LRC_METADATA_KEYS = new Set([
  'ti',
  'ar',
  'al',
  'au',
  'lr',
  'by',
  're',
  've',
  'tool',
  'la',
  'id',
  'sign',
  'total',
  'aa',
  'yr',
  'tn',
  'ds',
  'ge',
  'co',
  'isrc',
  'cp',
  'cm',
  'offset',
  'length',
]);

export const STRIPPED_METADATA_KEYS = new Set(['offset', 'length']);

/** Strips UTF-8 BOM and normalizes CRLF/CR line endings to LF. */
export function normalizeLineEndings(raw: string): string {
  return raw.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n');
}

/** Cleans metadata tags, dropping transient `[offset:]` and `[length:]` entries. */
export function cleanMetadata(metadata?: readonly LrcMetadataTag[]): LrcMetadataTag[] {
  if (!metadata || metadata.length === 0) {
    return [];
  }
  const out: LrcMetadataTag[] = [];
  for (const tag of metadata) {
    const key = tag.key.trim().toLowerCase();
    const value = tag.value.trim();
    if (!key || STRIPPED_METADATA_KEYS.has(key)) {
      continue;
    }
    out.push({ key, value });
  }
  return out;
}

/** Classifies a document into `'word' | 'synced' | 'plain' | 'empty'`. */
export function detectLyricType(doc: Pick<LyricDocumentLike, 'lines'>): LyricType {
  let hasSynced = false;
  let hasWord = false;
  let hasPlainContent = false;

  for (const line of doc.lines) {
    if (line.timeMs !== null && Number.isFinite(line.timeMs)) {
      hasSynced = true;
      for (const text of line.texts) {
        if (hasAnyTimestampToken(text)) {
          hasWord = true;
          break;
        }
      }
    } else {
      for (const text of line.texts) {
        if (stripWordTimestamps(text).length > 0) {
          hasPlainContent = true;
          break;
        }
      }
    }
  }

  if (hasWord) return 'word';
  if (hasSynced) return 'synced';
  if (hasPlainContent) return 'plain';
  return 'empty';
}

function splitTextAndRoles(
  texts: readonly string[],
  roles: readonly LyricLayerRole[] | undefined,
  keepWordTimestamps: boolean,
): Array<{ text: string; role: LyricLayerRole | undefined }> {
  const entries: Array<{ text: string; role: LyricLayerRole | undefined }> = [];
  for (let i = 0; i < texts.length; i += 1) {
    const raw = texts[i] ?? '';
    const hasExplicitRole = roles !== undefined && roles.length === texts.length;
    const role = hasExplicitRole ? roles[i] : undefined;
    const normalized = raw.replace(/\r\n?/g, '\n');
    const parts = normalized.split('\n');
    for (const part of parts) {
      const cleaned = keepWordTimestamps ? part.trim() : stripWordTimestamps(part);
      entries.push({ text: cleaned, role });
    }
  }
  return entries;
}

function normalizePlainLines(
  lines: LyricDocumentLike['lines'],
  metadata: LrcMetadataTag[],
  offsetAppliedMs: number,
  keepWordTimestamps: boolean,
): LyricDocument {
  const expanded: LyricLine[] = [];

  for (const line of lines) {
    const hasEmbeddedNewline = line.texts.some((t) => /[\r\n]/.test(t));
    if (!hasEmbeddedNewline && (line.texts.length > 1 || line.roles !== undefined)) {
      const cleanedTexts = line.texts.map((t) =>
        keepWordTimestamps ? t.trim() : stripWordTimestamps(t),
      );
      const roles = line.roles ? [...line.roles] : cleanedTexts.map((_, idx) => defaultRoleForIndex(idx));
      const ordered = reorderByRolePriority(cleanedTexts, roles);
      expanded.push({
        timeMs: null,
        texts: ordered.texts,
        roles: ordered.roles,
        unconfirmed: line.unconfirmed,
      });
      continue;
    }

    const entries = splitTextAndRoles(line.texts, line.roles, keepWordTimestamps);
    for (const entry of entries) {
      expanded.push({
        timeMs: null,
        texts: [entry.text],
        roles: entry.role ? [entry.role] : ['primary'],
        unconfirmed: line.unconfirmed,
      });
    }
  }

  // Trim leading and trailing blank lines while keeping internal stanza separators.
  let start = 0;
  while (start < expanded.length && expanded[start]!.texts.every((t) => t.trim() === '')) {
    start += 1;
  }
  let end = expanded.length;
  while (end > start && expanded[end - 1]!.texts.every((t) => t.trim() === '')) {
    end -= 1;
  }

  const trimmedLines = expanded.slice(start, end);
  const doc: LyricDocument = {
    type: 'plain',
    lines: trimmedLines,
    metadata,
    offsetAppliedMs,
  };
  doc.type = detectLyricType(doc);
  return doc;
}

/**
 * Normalizes a lyrics document: sorts chronological timestamps, merges same-timestamp layers,
 * enforces `primary -> translation -> romanization -> extra` role ordering, and classifies `type`.
 */
export function normalizeLyrics(
  doc: LyricDocumentLike,
  options?: LyricSerializeOptions,
): LyricDocument {
  const keepWordTimestamps = options?.keepWordTimestamps !== false;
  const metadata = cleanMetadata(doc.metadata);
  const offsetAppliedMs = doc.offsetAppliedMs ?? 0;

  const hasAnySyncedLine = doc.lines.some(
    (line) => line.timeMs !== null && Number.isFinite(line.timeMs),
  );

  if (!hasAnySyncedLine) {
    return normalizePlainLines(doc.lines, metadata, offsetAppliedMs, keepWordTimestamps);
  }

  interface GroupedBucket {
    timeMs: number;
    entries: Array<{ text: string; role: LyricLayerRole | undefined; unconfirmed?: boolean }>;
  }

  const bucketByTime = new Map<number, GroupedBucket>();

  for (const line of doc.lines) {
    if (line.timeMs === null || !Number.isFinite(line.timeMs)) {
      continue;
    }
    const clampedMs = Math.max(0, Math.round(line.timeMs));
    let bucket = bucketByTime.get(clampedMs);
    if (!bucket) {
      bucket = { timeMs: clampedMs, entries: [] };
      bucketByTime.set(clampedMs, bucket);
    }

    const parts = splitTextAndRoles(line.texts, line.roles, keepWordTimestamps);
    for (const part of parts) {
      bucket.entries.push({
        text: part.text,
        role: part.role,
        unconfirmed: line.unconfirmed,
      });
    }
  }

  const sortedBuckets = Array.from(bucketByTime.values()).sort((a, b) => a.timeMs - b.timeMs);
  const lines: LyricLine[] = [];

  for (const bucket of sortedBuckets) {
    const nonEmpty = bucket.entries.filter((e) => e.text.length > 0);
    if (nonEmpty.length === 0) {
      lines.push({
        timeMs: bucket.timeMs,
        texts: [''],
        roles: ['primary'],
      });
      continue;
    }

    const hasAnyExplicitRole = nonEmpty.some((e) => e.role !== undefined);
    const texts = nonEmpty.map((e) => e.text);
    const roles: LyricLayerRole[] = hasAnyExplicitRole
      ? nonEmpty.map((e, idx) => e.role ?? defaultRoleForIndex(idx))
      : nonEmpty.map((_, idx) => defaultRoleForIndex(idx));

    const ordered = reorderByRolePriority(texts, roles);
    const unconfirmed = hasAnyExplicitRole
      ? nonEmpty.some((e) => e.unconfirmed === true)
      : nonEmpty.length > 1;

    lines.push({
      timeMs: bucket.timeMs,
      texts: ordered.texts,
      roles: ordered.roles,
      ...(unconfirmed ? { unconfirmed: true } : {}),
    });
  }

  const result: LyricDocument = {
    type: 'synced',
    lines,
    metadata,
    offsetAppliedMs,
  };
  result.type = detectLyricType(result);
  return result;
}

/** Shifts all synced timestamps (and inline word tags when kept) by `deltaMs`, clamped `>= 0`. */
export function shiftLyrics(
  doc: LyricDocumentLike,
  deltaMs: number,
  options?: LyricSerializeOptions,
): LyricDocument {
  const keepWordTimestamps = options?.keepWordTimestamps !== false;
  const shiftedLines = doc.lines.map((line) => {
    if (line.timeMs === null || !Number.isFinite(line.timeMs)) {
      return {
        timeMs: null,
        texts: [...line.texts],
        roles: line.roles ? [...line.roles] : undefined,
        unconfirmed: line.unconfirmed,
      };
    }

    const newTimeMs = Math.max(0, roundTimeMs(line.timeMs + deltaMs));
    const newTexts = line.texts.map((text) =>
      keepWordTimestamps ? shiftWordTimestamps(text, deltaMs) : stripWordTimestamps(text),
    );
    return {
      timeMs: newTimeMs,
      texts: newTexts,
      roles: line.roles ? [...line.roles] : undefined,
      unconfirmed: line.unconfirmed,
    };
  });

  return normalizeLyrics(
    {
      lines: shiftedLines,
      metadata: doc.metadata,
      offsetAppliedMs: doc.offsetAppliedMs,
    },
    { keepWordTimestamps },
  );
}

/** Serializes a lyric document into standard Poweramp-compatible LRC or plain text. */
export function serializeLyrics(
  doc: LyricDocumentLike,
  options?: LyricSerializeOptions,
): string {
  const normalized = normalizeLyrics(doc, options);
  if (normalized.type === 'empty') {
    return '';
  }

  if (normalized.type === 'plain') {
    const outLines: string[] = [];
    for (const line of normalized.lines) {
      const roles = getEffectiveLineRoles(line);
      const ordered = reorderByRolePriority(line.texts, roles);
      for (const text of ordered.texts) {
        outLines.push(text);
      }
    }
    return outLines.join('\n');
  }

  const out: string[] = [];
  for (const tag of normalized.metadata) {
    out.push(`[${tag.key}:${tag.value}]`);
  }

  for (const line of normalized.lines) {
    if (line.timeMs === null) {
      continue;
    }
    const prefix = formatLrcTimestamp(line.timeMs);
    const roles = getEffectiveLineRoles(line);
    const ordered = reorderByRolePriority(line.texts, roles);

    if (ordered.texts.length === 1 && ordered.texts[0] === '') {
      out.push(prefix);
      continue;
    }

    for (const text of ordered.texts) {
      out.push(`${prefix}${text}`);
    }
  }

  return out.join('\n');
}

/** Extracts clean primary line text per document line (stripped of word timing) for AI inputs. */
export function buildAiTransformInputLines(
  doc: Pick<LyricDocument, 'lines'>,
): Array<{ index: number; text: string }> {
  const items: Array<{ index: number; text: string }> = [];
  doc.lines.forEach((line, index) => {
    const roles = getEffectiveLineRoles(line);
    const primaryIdx = roles.indexOf('primary');
    const resolvedIdx = primaryIdx >= 0 ? primaryIdx : 0;
    const raw = line.texts[resolvedIdx] ?? '';
    const text = stripWordTimestamps(raw);
    if (text.length > 0) {
      items.push({ index, text });
    }
  });
  return items;
}
