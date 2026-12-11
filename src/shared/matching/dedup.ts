import type { ProviderConfig, ProviderId, ProviderSearchCandidate } from '../types';
import { compareCandidates } from './ranker';

/** Builds a priority lookup map honoring explicit `priority` order. */
export function buildProviderPriorityMap(
  providers: readonly Pick<ProviderConfig, 'id' | 'enabled' | 'priority'>[],
): Map<ProviderId, number> {
  const sorted = [...providers]
    .filter((p) => p.enabled)
    .sort((a, b) => a.priority - b.priority);
  const map = new Map<ProviderId, number>();
  sorted.forEach((p, idx) => {
    map.set(p.id, idx);
  });
  return map;
}

function normalizeLyricsForDedup(rawLyrics: string): string {
  return rawLyrics.normalize('NFKC').replace(/\r\n?/g, '\n').trim();
}

function buildDedupSignature(candidate: ProviderSearchCandidate): string {
  const normalizedRaw = normalizeLyricsForDedup(candidate.rawLyrics);
  const layerIds = candidate.layers?.map((l) => l.id).join(',') ?? 'primary';

  // Non-lyric candidates (e.g. YouTube Music video search results with empty rawLyrics)
  // must keep distinct identities so multiple matches are never collapsed into one.
  if (normalizedRaw.length === 0 && !candidate.layers?.length) {
    return `empty:${candidate.provider}:${candidate.videoId ?? candidate.id}`;
  }

  return `${normalizedRaw}|${layerIds}`;
}

/**
 * Sorts candidates by ranking rules and merges exact lyric duplicates while preserving
 * distinct non-lyric video search results and keeping the top-ranked attribution.
 */
export function deduplicateAndSortCandidates(
  candidates: readonly ProviderSearchCandidate[],
  providerPriorityMap?: ReadonlyMap<ProviderId, number>,
): ProviderSearchCandidate[] {
  const sorted = [...candidates].sort((a, b) =>
    compareCandidates(a, b, providerPriorityMap),
  );

  const seen = new Map<string, ProviderSearchCandidate>();
  for (const candidate of sorted) {
    const sig = buildDedupSignature(candidate);
    const existing = seen.get(sig);
    if (!existing) {
      seen.set(sig, {
        ...candidate,
        sources: Array.from(new Set(candidate.sources)),
      });
      continue;
    }

    const mergedSources = Array.from(new Set([...existing.sources, ...candidate.sources]));
    existing.sources = mergedSources;
    existing.attribution = existing.attribution ?? candidate.attribution;
    existing.creditNotes = existing.creditNotes ?? candidate.creditNotes;
  }

  return Array.from(seen.values());
}
