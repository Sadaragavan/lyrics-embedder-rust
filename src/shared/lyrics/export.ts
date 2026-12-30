import type { LyricDocument, LyricExportFormat } from '../types';
import { normalizeLyrics, serializeLyrics } from './normalizer';
import { getEffectiveLineRoles, reorderByRolePriority } from './roles';
import { hasWordTimestamps } from './word-tags';

export const MAX_CUE_MS = 8000;
export const LAST_CUE_MS = 4000;
export const MIN_CUE_MS = 1;

const WINDOWS_INVALID_FILENAME_CHARS = /[<>:"/\\|?*]/g;
const WINDOWS_RESERVED_NAMES = /^(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])$/i;

export const LYRIC_EXPORT_FORMATS: ReadonlyArray<{
  format: LyricExportFormat;
  label: string;
  extension: string;
}> = [
  { format: 'lrc', label: 'Synced LRC (.lrc)', extension: 'lrc' },
  { format: 'lrc-word', label: 'Word-Timed LRC (.lrc)', extension: 'lrc' },
  { format: 'txt', label: 'Plain Text (.txt)', extension: 'txt' },
  { format: 'srt', label: 'SubRip (.srt)', extension: 'srt' },
  { format: 'vtt', label: 'WebVTT (.vtt)', extension: 'vtt' },
];

function docHasText(doc: LyricDocument): boolean {
  return doc.lines.some((line) => line.texts.some((t) => t.trim().length > 0));
}

function docHasWordTiming(doc: LyricDocument): boolean {
  return doc.lines.some((line) => line.texts.some((t) => hasWordTimestamps(t)));
}

/** Returns export formats applicable to the current document. */
export function getAvailableExportFormats(doc: LyricDocument): LyricExportFormat[] {
  if (!docHasText(doc)) {
    return [];
  }
  const hasTimed = doc.lines.some((line) => line.timeMs !== null && Number.isFinite(line.timeMs));
  const formats: LyricExportFormat[] = ['txt'];
  if (hasTimed) {
    formats.unshift('lrc');
    if (docHasWordTiming(doc)) {
      formats.splice(1, 0, 'lrc-word');
    }
    formats.push('srt', 'vtt');
  }
  return formats;
}

interface SubtitleCue {
  startMs: number;
  endMs: number;
  text: string;
}

function formatSubtitleTime(ms: number, decimalSeparator: ',' | '.'): string {
  const safeMs = Math.max(0, Math.round(ms));
  const hours = Math.floor(safeMs / 3_600_000);
  const remAfterHours = safeMs % 3_600_000;
  const minutes = Math.floor(remAfterHours / 60_000);
  const remAfterMinutes = remAfterHours % 60_000;
  const seconds = Math.floor(remAfterMinutes / 1000);
  const millis = remAfterMinutes % 1000;
  return `${String(hours).padStart(2, '0')}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}${decimalSeparator}${String(millis).padStart(3, '0')}`;
}

function buildSubtitleCues(doc: LyricDocument, durationMs?: number | null): SubtitleCue[] {
  const stripped = normalizeLyrics(doc, { keepWordTimestamps: false });
  const timedLines = stripped.lines.filter(
    (line): line is typeof line & { timeMs: number } =>
      line.timeMs !== null && Number.isFinite(line.timeMs),
  );

  const cues: SubtitleCue[] = [];
  for (let i = 0; i < timedLines.length; i += 1) {
    const line = timedLines[i]!;
    const roles = getEffectiveLineRoles(line);
    const ordered = reorderByRolePriority(line.texts, roles);
    const text = ordered.texts.filter((t) => t.trim().length > 0).join('\n');
    if (text.length === 0) {
      continue;
    }

    const startMs = Math.max(0, Math.round(line.timeMs));
    const nextLine = timedLines[i + 1];
    let rawEndMs: number;
    if (nextLine) {
      rawEndMs = Math.min(startMs + MAX_CUE_MS, Math.round(nextLine.timeMs));
    } else if (durationMs && Number.isFinite(durationMs) && durationMs > startMs) {
      rawEndMs = Math.min(startMs + MAX_CUE_MS, Math.round(durationMs));
    } else {
      rawEndMs = startMs + LAST_CUE_MS;
    }

    const endMs = Math.max(startMs + MIN_CUE_MS, rawEndMs);
    cues.push({ startMs, endMs, text });
  }
  return cues;
}

/** Exports a lyric document into the requested string format. */
export function exportLyrics(
  doc: LyricDocument,
  format: LyricExportFormat,
  durationMs?: number | null,
): string {
  if (format === 'lrc') {
    return serializeLyrics(doc, { keepWordTimestamps: false });
  }
  if (format === 'lrc-word') {
    return serializeLyrics(doc, { keepWordTimestamps: true });
  }
  if (format === 'txt') {
    const stripped = normalizeLyrics(doc, { keepWordTimestamps: false });
    const lines: string[] = [];
    for (const line of stripped.lines) {
      const roles = getEffectiveLineRoles(line);
      const ordered = reorderByRolePriority(line.texts, roles);
      const nonEmpty = ordered.texts.filter((t) => t.trim().length > 0);
      if (nonEmpty.length === 0) {
        if (stripped.type === 'plain') {
          lines.push('');
        }
        continue;
      }
      lines.push(...nonEmpty);
    }
    return lines.join('\n');
  }

  const cues = buildSubtitleCues(doc, durationMs);
  if (format === 'srt') {
    return cues
      .map(
        (cue, idx) =>
          `${idx + 1}\n${formatSubtitleTime(cue.startMs, ',')} --> ${formatSubtitleTime(cue.endMs, ',')}\n${cue.text}`,
      )
      .join('\n\n');
  }

  const body = cues
    .map(
      (cue) =>
        `${formatSubtitleTime(cue.startMs, '.')} --> ${formatSubtitleTime(cue.endMs, '.')}\n${cue.text}`,
    )
    .join('\n\n');
  return body.length > 0 ? `WEBVTT\n\n${body}` : 'WEBVTT\n';
}

/** Sanitizes a string for filesystem-safe filenames across platforms, including Windows reserved names. */
export function sanitizeExportFileName(rawName: string): string {
  let cleaned = '';
  for (let i = 0; i < rawName.length; i += 1) {
    const code = rawName.charCodeAt(i);
    if (code >= 32) {
      cleaned += rawName[i];
    }
  }

  cleaned = cleaned
    .replace(WINDOWS_INVALID_FILENAME_CHARS, '_')
    .replace(/[. ]+$/g, '')
    .trim();

  if (cleaned.length > 120) {
    cleaned = cleaned.slice(0, 120).replace(/[. ]+$/g, '').trim();
  }

  if (cleaned.length === 0) {
    return 'lyrics';
  }
  if (WINDOWS_RESERVED_NAMES.test(cleaned)) {
    return `_${cleaned}`;
  }
  return cleaned;
}

/** Builds a cross-platform-safe filename for exporting track lyrics. */
export function buildExportFileName(
  artist: string,
  title: string,
  format: LyricExportFormat,
): string {
  const ext = format === 'lrc-word' ? 'lrc' : format;
  const parts = [artist.trim(), title.trim()].filter((part) => part.length > 0);
  const stem = sanitizeExportFileName(parts.length > 0 ? parts.join(' - ') : 'lyrics');
  return `${stem}.${ext}`;
}
