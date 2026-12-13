import type { LyricType, ProviderId, ProviderSearchCandidate } from '../../../../shared/types';

export interface CandidateFilters {
  likelyOnly: boolean;
  minLyricType: 'any' | 'synced' | 'word';
  layers: 'any' | 'translation' | 'romanization';
  providers: ReadonlySet<ProviderId> | null;
}

export const DEFAULT_CANDIDATE_FILTERS: CandidateFilters = {
  likelyOnly: false,
  minLyricType: 'any',
  layers: 'any',
  providers: null,
};

const LYRIC_TYPE_RANK: Record<LyricType, number> = { empty: 0, plain: 1, synced: 2, word: 3 };

/** Returns the candidates passing every active filter, in their original order. */
export function applyCandidateFilters(
  candidates: readonly ProviderSearchCandidate[],
  filters: CandidateFilters,
): ProviderSearchCandidate[] {
  const minRank = filters.minLyricType === 'any' ? 0 : LYRIC_TYPE_RANK[filters.minLyricType];
  const { providers } = filters;

  return candidates.filter(
    (c) =>
      (!filters.likelyOnly || c.likelyMatch) &&
      LYRIC_TYPE_RANK[c.lyricType] >= minRank &&
      (filters.layers !== 'translation' || c.hasTranslation) &&
      (filters.layers !== 'romanization' || c.hasRomanization) &&
      // A deduplicated candidate belongs to every provider listed in `sources`.
      (providers === null || c.sources.some((id) => providers.has(id))),
  );
}
