import type { LyricDocumentLike } from '../types';

export const TIMESTAMP_BODY_SOURCE = '(\\d+):([0-5]\\d)(?:[.:](\\d{1,3}))?';

export const LEADING_PREFIX_TIMESTAMPS_REGEX = new RegExp(
  `^((?:\\[${TIMESTAMP_BODY_SOURCE}\\])+)(.*)$`,
);

export const SINGLE_BRACKET_TIMESTAMP_REGEX = new RegExp(
  `^\\[${TIMESTAMP_BODY_SOURCE}\\]$`,
);

export const LEADING_BRACKET_TIMESTAMPS_ONLY_REGEX = new RegExp(
  `^(?:\\[${TIMESTAMP_BODY_SOURCE}\\])+`,
);

export const WORD_ANGLE_TIMESTAMP_REGEX = new RegExp(
  `<${TIMESTAMP_BODY_SOURCE}>`,
  'g',
);

export const WORD_ANY_TIMESTAMP_REGEX = new RegExp(
  `(?:<${TIMESTAMP_BODY_SOURCE}>|\\[${TIMESTAMP_BODY_SOURCE}\\])`,
  'g',
);

/**
 * Converts parsed `(minutes, seconds, fraction)` capture groups to whole milliseconds.
 * Returns `null` when values are malformed or `seconds > 59`.
 */
export function parseTimestampParts(
  minutesStr: string,
  secondsStr: string,
  fractionStr?: string,
): number | null {
  const minutes = Number.parseInt(minutesStr, 10);
  const seconds = Number.parseInt(secondsStr, 10);
  if (!Number.isFinite(minutes) || !Number.isFinite(seconds) || minutes < 0 || seconds < 0 || seconds > 59) {
    return null;
  }

  let ms = 0;
  if (fractionStr && fractionStr.length > 0) {
    const rawFrac = Number.parseInt(fractionStr, 10);
    if (!Number.isFinite(rawFrac) || rawFrac < 0) {
      return null;
    }
    if (fractionStr.length === 1) {
      ms = rawFrac * 100;
    } else if (fractionStr.length === 2) {
      ms = rawFrac * 10;
    } else {
      ms = rawFrac;
    }
  }

  return minutes * 60_000 + seconds * 1_000 + ms;
}

/** Parses `[mm:ss.xx]` or `<mm:ss.xx>` into milliseconds, or `null` if invalid. */
export function parseLrcTimestamp(tag: string): number | null {
  const trimmed = tag.trim();
  const isBracket = trimmed.startsWith('[') && trimmed.endsWith(']');
  const isAngle = trimmed.startsWith('<') && trimmed.endsWith('>');
  if (!isBracket && !isAngle) {
    return null;
  }

  const inner = trimmed.slice(1, -1);
  const match = new RegExp(`^${TIMESTAMP_BODY_SOURCE}$`).exec(inner);
  if (!match || match[1] === undefined || match[2] === undefined) {
    return null;
  }

  return parseTimestampParts(match[1], match[2], match[3]);
}

/** Rounds milliseconds to 10 ms centisecond precision, clamped at 0. */
export function roundTimeMs(timeMs: number): number {
  if (!Number.isFinite(timeMs) || timeMs <= 0) {
    return 0;
  }
  return Math.round(timeMs / 10) * 10;
}

/** Formats milliseconds into `mm:ss.xx` with centisecond carry (e.g. 59999 -> `01:00.00`). */
export function formatTimestampBody(timeMs: number): string {
  const totalCentis = !Number.isFinite(timeMs) || timeMs <= 0 ? 0 : Math.round(timeMs / 10);
  const minutes = Math.floor(totalCentis / 6000);
  const remCentis = totalCentis % 6000;
  const seconds = Math.floor(remCentis / 100);
  const centis = remCentis % 100;
  return `${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}.${String(centis).padStart(2, '0')}`;
}

/** Formats milliseconds as a line-level `[mm:ss.xx]` LRC tag. */
export function formatLrcTimestamp(timeMs: number): string {
  return `[${formatTimestampBody(timeMs)}]`;
}

/** Formats milliseconds as an inline word-level `<mm:ss.xx>` LRC tag. */
export function formatWordTimestamp(timeMs: number): string {
  return `<${formatTimestampBody(timeMs)}>`;
}

/** Collects all rounded centisecond timestamps present in a document. */
export function getUsedTimestamps(doc: LyricDocumentLike): Set<number> {
  const used = new Set<number>();
  for (const line of doc.lines) {
    if (line.timeMs !== null && Number.isFinite(line.timeMs)) {
      used.add(roundTimeMs(line.timeMs));
    }
  }
  return used;
}

/** Returns true if `candidateMs` collides with an existing rounded timestamp. */
export function hasTimestampCollision(used: ReadonlySet<number>, candidateMs: number): boolean {
  return used.has(roundTimeMs(candidateMs));
}

/** Finds the nearest non-colliding timestamp at or after `desiredMs` in `stepMs` (default 10 ms) increments. */
export function findFreeTimestamp(
  used: ReadonlySet<number>,
  desiredMs: number,
  stepMs = 10,
): number {
  const safeStep = Math.max(10, roundTimeMs(stepMs));
  let candidate = roundTimeMs(desiredMs);
  while (used.has(candidate)) {
    candidate += safeStep;
  }
  return candidate;
}
