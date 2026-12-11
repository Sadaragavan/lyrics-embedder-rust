const SMART_SINGLE_QUOTES = /[\u2018\u2019\u201A\u201B\u2032]/g;
const SMART_DOUBLE_QUOTES = /[\u201C\u201D\u201E\u201F\u2033]/g;
const DASH_CHARS = /[\u2013\u2014\u2212]/g;

const NOISE_BRACKET_REGEX =
  /\s*[([【](?:official\s*(?:music\s*)?(?:video|audio|lyric\s*video|visualizer)|music\s*video|lyric\s*video|lyrics|audio|mv|hd|4k|hq|explicit|clean|remastered?(?:\s*\d{4})?|english(?:\s*ver(?:sion)?)?|japanese(?:\s*ver(?:sion)?)?|korean(?:\s*ver(?:sion)?)?)[)\]】]/gi;

const TRAILING_REMASTER_DASH_REGEX =
  /\s*[-–—]\s*(?:\d{4}\s+)?remaster(?:ed)?(?:\s*\d{4})?(?:\s+version)?\s*$/i;

const TRAILING_FEAT_REGEX =
  /\s+(?:feat\.?|ft\.?|featuring)\s+.+$/i;

const PIPE_SUFFIX_REGEX = /\s*\|.*$/;

const COMBINING_MARK_SINGLE = /^\p{M}$/u;
const LATIN_SCRIPT_SINGLE = /^\p{Script=Latin}$/u;
const NON_WORD_SPACE_REGEX = /[^\p{L}\p{N}\s]+/gu;

export const ARTIST_SPLIT_REGEX =
  /\s*(?:,|\/|&|×|、|;|\bfeat\.?\b|\bft\.?\b|\bfeaturing\b|\bwith\b)\s*/i;

/** Normalizes smart quotes, dashes, and ellipses to ASCII equivalents. */
export function foldSmartPunctuation(input: string): string {
  return input
    .replace(SMART_SINGLE_QUOTES, "'")
    .replace(SMART_DOUBLE_QUOTES, '"')
    .replace(DASH_CHARS, '-')
    .replace(/\u2026/g, '...');
}

/**
 * Strips combining diacritics attached to Latin base letters while preserving
 * non-Latin diacritics (e.g. Japanese dakuten/handakuten, Korean jamo).
 * Handles multi-diacritic Latin characters (e.g. Vietnamese `ệ`, `ấ`) cleanly.
 */
export function stripLatinDiacritics(input: string): string {
  const nfd = input.normalize('NFD');
  let out = '';
  let lastBaseWasLatin = false;

  for (const ch of nfd) {
    if (COMBINING_MARK_SINGLE.test(ch)) {
      if (!lastBaseWasLatin) {
        out += ch;
      }
      continue;
    }
    lastBaseWasLatin = LATIN_SCRIPT_SINGLE.test(ch);
    out += ch;
  }

  return out.normalize('NFKC');
}

/** Removes trailing pipe sections, noise brackets, remaster tags, and featured artist suffixes. */
export function cleanSearchTitle(rawTitle: string): string {
  return foldSmartPunctuation(rawTitle)
    .normalize('NFKC')
    .replace(PIPE_SUFFIX_REGEX, '')
    .replace(NOISE_BRACKET_REGEX, '')
    .replace(TRAILING_REMASTER_DASH_REGEX, '')
    .replace(TRAILING_FEAT_REGEX, '')
    .replace(/\s+/g, ' ')
    .trim();
}

/** Produces a canonical lowercase normalized string for metadata matching. */
export function normalizeMatchText(input: string): string {
  const cleaned = cleanSearchTitle(input);
  return stripLatinDiacritics(cleaned)
    .toLowerCase()
    .replace(NON_WORD_SPACE_REGEX, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

/** Splits a multi-artist credit string into normalized individual artist segments. */
export function splitArtistCredits(artistText: string): string[] {
  const folded = foldSmartPunctuation(artistText).normalize('NFKC').trim();
  if (!folded) {
    return [];
  }
  const parts = folded
    .split(ARTIST_SPLIT_REGEX)
    .map((p) => p.trim())
    .filter((p) => p.length > 0);
  return parts.length > 0 ? parts : [folded];
}

function diceCoefficient(aSet: ReadonlySet<string>, bSet: ReadonlySet<string>): number {
  if (aSet.size === 0 || bSet.size === 0) {
    return 0;
  }
  let intersection = 0;
  for (const item of aSet) {
    if (bSet.has(item)) {
      intersection += 1;
    }
  }
  return (2 * intersection) / (aSet.size + bSet.size);
}

function makeBigrams(text: string): Set<string> {
  const compact = text.replace(/\s+/g, '');
  const set = new Set<string>();
  if (compact.length < 2) {
    if (compact.length === 1) {
      set.add(compact);
    }
    return set;
  }
  for (let i = 0; i < compact.length - 1; i += 1) {
    set.add(compact.slice(i, i + 2));
  }
  return set;
}

/**
 * Computes `[0, 1]` similarity between two strings using normalized token-Dice,
 * character-bigram Dice, and substring containment.
 */
export function computeTextSimilarity(left: string, right: string): number {
  const a = normalizeMatchText(left);
  const b = normalizeMatchText(right);
  if (!a || !b) {
    return 0;
  }
  if (a === b) {
    return 1;
  }

  const aTokens = new Set(a.split(' ').filter(Boolean));
  const bTokens = new Set(b.split(' ').filter(Boolean));
  const tokenDice = diceCoefficient(aTokens, bTokens);
  const bigramDice = diceCoefficient(makeBigrams(a), makeBigrams(b));
  const combined = tokenDice * 0.55 + bigramDice * 0.45;

  const shorter = a.length <= b.length ? a : b;
  const longer = a.length <= b.length ? b : a;
  if (shorter.length >= 2 && longer.includes(shorter)) {
    const containScore = 0.72 + 0.25 * (shorter.length / longer.length);
    return Math.min(1, Math.max(combined, containScore));
  }

  return Math.min(1, combined);
}
