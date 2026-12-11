import { foldSmartPunctuation } from './text-normalize';

export type TrackVersionTag =
  | 'instrumental'
  | 'live'
  | 'remix'
  | 'acoustic'
  | 'cover'
  | 'sped_up'
  | 'slowed'
  | 'tv_size';

const VERSION_MATCHERS: ReadonlyArray<{ tag: TrackVersionTag; regex: RegExp }> = [
  { tag: 'instrumental', regex: /\b(?:instrumental|inst\.?|off\s*vocal|karaoke)\b/i },
  { tag: 'live', regex: /\b(?:live|concert)\b/i },
  { tag: 'remix', regex: /\b(?:remix|mix|edit|vip|bootleg)\b/i },
  { tag: 'acoustic', regex: /\b(?:acoustic|unplugged)\b/i },
  { tag: 'cover', regex: /\b(?:cover)\b/i },
  { tag: 'sped_up', regex: /\b(?:sped\s*up|nightcore)\b/i },
  { tag: 'slowed', regex: /\b(?:slowed(?:\s*(?:&|\+|and)\s*reverb)?)\b/i },
  { tag: 'tv_size', regex: /\b(?:tv\s*size|tv\s*edit|short\s*ver\.?)\b/i },
];

const BRACKET_SEGMENT_REGEX = /[([【]([^)\]】]+)[)\]】]/g;
const SEPARATOR_SUFFIX_REGEX = /[-/:]\s*([^/:-]+)$/;
const PART_NUMBER_REGEX =
  /\b(?:part|pt\.?|ver\.?|version|vol\.?|#)\s*([0-9]+|[ivxlcdm]+)\b/gi;

const ROMAN_MAP: Record<string, number> = {
  I: 1,
  V: 5,
  X: 10,
  L: 50,
  C: 100,
  D: 500,
  M: 1000,
};

function parsePartToken(raw: string): number | null {
  if (/^\d+$/.test(raw)) {
    const n = Number.parseInt(raw, 10);
    return n > 0 && n <= 100 ? n : null;
  }

  const upper = raw.toUpperCase();
  let total = 0;
  let prev = 0;
  for (let i = upper.length - 1; i >= 0; i -= 1) {
    const val = ROMAN_MAP[upper[i]!];
    if (!val) {
      return null;
    }
    if (val < prev) {
      total -= val;
    } else {
      total += val;
      prev = val;
    }
  }
  return total > 0 && total <= 50 ? total : null;
}

function extractModifierSegments(input: string): string[] {
  const folded = foldSmartPunctuation(input).normalize('NFKC');
  const segments: string[] = [];

  const bracketMatcher = new RegExp(BRACKET_SEGMENT_REGEX.source, 'g');
  let bm: RegExpExecArray | null;
  while ((bm = bracketMatcher.exec(folded)) !== null) {
    if (bm[1]) {
      segments.push(bm[1]);
    }
  }

  const sepMatch = SEPARATOR_SUFFIX_REGEX.exec(folded);
  if (sepMatch && sepMatch[1]) {
    segments.push(sepMatch[1]);
  }

  return segments;
}

/** Extracts normalized version tags from bracketed or dashed modifiers. */
export function extractVersionTags(titleAndAlbum: string): Set<TrackVersionTag> {
  const found = new Set<TrackVersionTag>();
  for (const segment of extractModifierSegments(titleAndAlbum)) {
    for (const matcher of VERSION_MATCHERS) {
      if (matcher.regex.test(segment)) {
        found.add(matcher.tag);
      }
    }
  }
  return found;
}

/** Returns a human-readable version mismatch when query and candidate tags differ symmetrically. */
export function detectVersionMismatch(
  queryTitleAndAlbum: string,
  candidateTitleAndAlbum: string,
): string | null {
  const qTags = extractVersionTags(queryTitleAndAlbum);
  const cTags = extractVersionTags(candidateTitleAndAlbum);

  const differing: string[] = [];
  for (const tag of cTags) {
    if (!qTags.has(tag)) {
      differing.push(tag.replace(/_/g, ' '));
    }
  }
  for (const tag of qTags) {
    if (!cTags.has(tag)) {
      differing.push(`missing ${tag.replace(/_/g, ' ')}`);
    }
  }

  return differing.length > 0 ? differing.join(', ') : null;
}

/** Extracts part/version numbers (`Part 2`, `Pt. II`, `Ver. 3`) normalized to Arabic integers. */
export function extractPartNumbers(text: string): Set<number> {
  const out = new Set<number>();
  const matcher = new RegExp(PART_NUMBER_REGEX.source, 'gi');
  let m: RegExpExecArray | null;
  while ((m = matcher.exec(text)) !== null) {
    if (m[1]) {
      const parsed = parsePartToken(m[1]);
      if (parsed !== null) {
        out.add(parsed);
      }
    }
  }
  return out;
}

/** Flags mismatch when both query and candidate specify disjoint part numbers. */
export function detectPartNumberMismatch(
  queryTitleAndAlbum: string,
  candidateTitleAndAlbum: string,
): string | null {
  const qParts = extractPartNumbers(queryTitleAndAlbum);
  const cParts = extractPartNumbers(candidateTitleAndAlbum);
  if (qParts.size === 0 || cParts.size === 0) {
    return null;
  }

  for (const q of qParts) {
    if (cParts.has(q)) {
      return null;
    }
  }

  return `part ${Array.from(cParts).join('/')} vs ${Array.from(qParts).join('/')}`;
}
