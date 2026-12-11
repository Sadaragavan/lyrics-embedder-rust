import type { LyricType, ProviderId, ProviderSearchCandidate } from '../types';

export const LYRIC_TYPE_PRIORITY: Record<LyricType, number> = {
  word: 3,
  synced: 2,
  plain: 1,
  empty: 0,
};

/**
 * Duration comparison bucket:
 * - `0`: difference `<= 1 s` (treated as exact)
 * - `1`: known difference `> 1 s`
 * - `2`: unknown duration (ranks last among same quality tier, never dropped)
 */
export function getDurationBucket(durationDiffSec: number | null): number {
  if (durationDiffSec === null) {
    return 2;
  }
  return durationDiffSec <= 1 ? 0 : 1;
}

/**
 * Ranks candidates by:
 * 1. `likelyMatch` (`true` first)
 * 2. `lyricType` (`word > synced > plain > empty`)
 * 3. Within `likelyMatch`: duration bucket (`<=1s` -> `>1s` -> `unknown`), duration diff, title/artist similarity
 * 4. Within "Check this": combined similarity (`0.7 * title + 0.3 * artist`), duration bucket, duration diff
 * 5. Tie-breaker: user provider priority ascending
 */
export function compareCandidates(
  a: ProviderSearchCandidate,
  b: ProviderSearchCandidate,
  providerPriorityMap?: ReadonlyMap<ProviderId, number>,
): number {
  if (a.likelyMatch !== b.likelyMatch) {
    return a.likelyMatch ? -1 : 1;
  }

  const typeDiff = LYRIC_TYPE_PRIORITY[b.lyricType] - LYRIC_TYPE_PRIORITY[a.lyricType];
  if (typeDiff !== 0) {
    return typeDiff;
  }

  const aBucket = getDurationBucket(a.durationDiffSec);
  const bBucket = getDurationBucket(b.durationDiffSec);

  if (a.likelyMatch && b.likelyMatch) {
    if (aBucket !== bBucket) {
      return aBucket - bBucket;
    }
    if (a.durationDiffSec !== null && b.durationDiffSec !== null && a.durationDiffSec !== b.durationDiffSec) {
      return a.durationDiffSec - b.durationDiffSec;
    }
    if (b.titleSimilarity !== a.titleSimilarity) {
      return b.titleSimilarity - a.titleSimilarity;
    }
    if (b.artistSimilarity !== a.artistSimilarity) {
      return b.artistSimilarity - a.artistSimilarity;
    }
  } else {
    const aScore = a.titleSimilarity * 0.7 + a.artistSimilarity * 0.3;
    const bScore = b.titleSimilarity * 0.7 + b.artistSimilarity * 0.3;
    if (Math.abs(bScore - aScore) > 1e-6) {
      return bScore - aScore;
    }
    if (aBucket !== bBucket) {
      return aBucket - bBucket;
    }
    if (a.durationDiffSec !== null && b.durationDiffSec !== null && a.durationDiffSec !== b.durationDiffSec) {
      return a.durationDiffSec - b.durationDiffSec;
    }
  }

  if (providerPriorityMap) {
    const aPri = providerPriorityMap.get(a.provider) ?? Number.MAX_SAFE_INTEGER;
    const bPri = providerPriorityMap.get(b.provider) ?? Number.MAX_SAFE_INTEGER;
    if (aPri !== bPri) {
      return aPri - bPri;
    }
  }

  return 0;
}
