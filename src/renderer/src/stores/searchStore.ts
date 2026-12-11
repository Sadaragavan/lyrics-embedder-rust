import { computeLyricFingerprint } from '../../../shared/lyrics';
import type {
  LocalSidecarCandidate,
  ProviderId,
  ProviderSearchCandidate,
  ProviderSearchQuery,
  ProviderSearchResult,
  TrackInfo,
} from '../../../shared/types';
import { getElectronApi } from '../services/electronBridge';
import { createStore } from './createStore';
import { addToast } from './uiStore';

export interface TrackSearchState {
  trackId: string;
  requestId: string | null;
  searching: boolean;
  results: ProviderSearchResult[];
  mergedCandidates: ProviderSearchCandidate[];
  localSidecar: LocalSidecarCandidate | null;
  selectedCandidateId: string | null;
  canceled: boolean;
}

export interface SearchStoreState {
  byTrackId: Record<string, TrackSearchState>;
}

export const searchStore = createStore<SearchStoreState>({
  byTrackId: {},
});

let searchUnsubscribe: (() => void) | null = null;

export function ensureSearchProgressSubscription(): void {
  if (searchUnsubscribe) return;
  searchUnsubscribe = getElectronApi().onSearchProviderResult((evt) => {
    searchStore.setState((s) => {
      const cur = s.byTrackId[evt.trackId];
      if (!cur || cur.requestId !== evt.requestId) {
        return s;
      }
      const nextResults = [
        ...cur.results.filter((r) => r.provider !== evt.providerResult.provider),
        evt.providerResult,
      ];
      return {
        ...s,
        byTrackId: {
          ...s.byTrackId,
          [evt.trackId]: {
            ...cur,
            results: nextResults,
          },
        },
      };
    });
  });
}

export function buildTrackSearchQuery(track: TrackInfo, queryText?: string): ProviderSearchQuery {
  return {
    title: track.metadata.title || track.fileName,
    artist: track.metadata.artist,
    album: track.metadata.album || undefined,
    durationSec: track.metadata.durationSec > 0 ? Math.round(track.metadata.durationSec) : undefined,
    ...(queryText ? { queryText } : {}),
    ...(track.youtubeVideoId ? { youtubeVideoId: track.youtubeVideoId } : {}),
    ...(track.youtubeMatchConfidence ? { youtubeMatchConfidence: track.youtubeMatchConfidence } : {}),
  };
}

export function selectCandidateForTrack(trackId: string, candidateId: string | null): void {
  searchStore.setState((s) => {
    const cur = s.byTrackId[trackId];
    if (!cur) return s;
    return {
      ...s,
      byTrackId: {
        ...s.byTrackId,
        [trackId]: { ...cur, selectedCandidateId: candidateId },
      },
    };
  });
}

export async function startTrackSearch(
  track: TrackInfo,
  options?: { queryText?: string; bypassCache?: boolean; providers?: ProviderId[] },
): Promise<void> {
  ensureSearchProgressSubscription();
  const requestId = `req-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;

  searchStore.setState((s) => ({
    ...s,
    byTrackId: {
      ...s.byTrackId,
      [track.id]: {
        trackId: track.id,
        requestId,
        searching: true,
        results: [],
        mergedCandidates: [],
        localSidecar: null,
        selectedCandidateId: null,
        canceled: false,
      },
    },
  }));

  try {
    const res = await getElectronApi().searchLyrics({
      trackId: track.id,
      requestId,
      query: buildTrackSearchQuery(track, options?.queryText),
      filePath: track.filePath,
      bypassCache: options?.bypassCache,
      providers: options?.providers,
    });

    searchStore.setState((s) => {
      const cur = s.byTrackId[track.id];
      if (!cur || cur.requestId !== requestId) {
        return s;
      }
      return {
        ...s,
        byTrackId: {
          ...s.byTrackId,
          [track.id]: {
            ...cur,
            searching: false,
            results: res.results,
            mergedCandidates: res.mergedCandidates,
            localSidecar: res.localSidecar,
            selectedCandidateId: res.mergedCandidates[0]?.id ?? null,
            canceled: Boolean(res.canceled),
          },
        },
      };
    });
  } catch (err) {
    searchStore.setState((s) => {
      const cur = s.byTrackId[track.id];
      if (!cur || cur.requestId !== requestId) return s;
      return {
        ...s,
        byTrackId: {
          ...s.byTrackId,
          [track.id]: { ...cur, searching: false },
        },
      };
    });
    addToast('error', 'Search failed', err instanceof Error ? err.message : String(err));
  }
}

export async function cancelTrackSearch(trackId: string): Promise<void> {
  const cur = searchStore.getState().byTrackId[trackId];
  if (!cur?.requestId) return;
  await getElectronApi().cancelSearch({ trackId, requestId: cur.requestId });
  searchStore.setState((s) => {
    const next = s.byTrackId[trackId];
    if (!next) return s;
    return {
      ...s,
      byTrackId: {
        ...s.byTrackId,
        [trackId]: { ...next, searching: false, canceled: true },
      },
    };
  });
}

export async function retrySingleProviderSearch(
  track: TrackInfo,
  provider: ProviderId,
  queryText?: string,
): Promise<void> {
  const requestId = `retry-${Date.now()}`;
  const res = await getElectronApi().retryProviderSearch({
    trackId: track.id,
    requestId,
    provider,
    query: buildTrackSearchQuery(track, queryText),
    filePath: track.filePath,
  });

  searchStore.setState((s) => {
    const cur = s.byTrackId[track.id];
    if (!cur) return s;
    const nextResults = [...cur.results.filter((r) => r.provider !== provider), res];
    const seenIds = new Set<string>();
    const nextMerged: ProviderSearchCandidate[] = [];
    for (const c of [...res.candidates, ...cur.mergedCandidates]) {
      if (!seenIds.has(c.id)) {
        seenIds.add(c.id);
        nextMerged.push(c);
      }
    }
    return {
      ...s,
      byTrackId: {
        ...s.byTrackId,
        [track.id]: { ...cur, results: nextResults, mergedCandidates: nextMerged },
      },
    };
  });
}

export async function blacklistCandidate(
  trackId: string,
  candidate: ProviderSearchCandidate,
): Promise<void> {
  await getElectronApi().removeLyric({
    rawLyrics: candidate.rawLyrics,
    provider: candidate.provider,
    title: candidate.title,
    artist: candidate.artist,
    album: candidate.album,
    lyricType: candidate.lyricType,
    lineCount: candidate.document.lines.length,
  });

  const targetFp = computeLyricFingerprint(candidate.rawLyrics);
  searchStore.setState((s) => {
    const cur = s.byTrackId[trackId];
    if (!cur) return s;
    const remaining = cur.mergedCandidates.filter(
      (c) => computeLyricFingerprint(c.rawLyrics) !== targetFp,
    );
    return {
      ...s,
      byTrackId: {
        ...s.byTrackId,
        [trackId]: {
          ...cur,
          mergedCandidates: remaining,
          selectedCandidateId:
            cur.selectedCandidateId === candidate.id
              ? remaining[0]?.id ?? null
              : cur.selectedCandidateId,
        },
      },
    };
  });
  addToast('info', 'Candidate removed', 'Added to Removed lyrics blacklist.');
}
