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
import { isRegional, PROVIDER_LABELS } from '../features/providers/providerInfo';
import { addToast, toggleProvider, uiStore } from './uiStore';

export interface TrackSearchState {
  trackId: string;
  requestId: string | null;
  searching: boolean;
  results: ProviderSearchResult[];
  mergedCandidates: ProviderSearchCandidate[];
  localSidecar: LocalSidecarCandidate | null;
  selectedCandidateId: string | null;
  canceled: boolean;
  /** Set while a single-provider retry is in flight. */
  retryingProvider?: ProviderId | null;
}

export interface SearchStoreState {
  byTrackId: Record<string, TrackSearchState>;
  /** Tracks the user marked as missing from YouTube Music; kept until the app restarts. */
  notOnYtMusic?: Record<string, true>;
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

export function markNotOnYtMusic(trackId: string): void {
  searchStore.setState((s) => ({
    ...s,
    notOnYtMusic: { ...s.notOnYtMusic, [trackId]: true },
  }));
}

/**
 * Switches off a region-limited source that could not be reached. Another source must have
 * answered over the network in the same search, so that being offline disables nothing.
 */
async function disableRegionBlocked(results: readonly ProviderSearchResult[]): Promise<void> {
  const blocked = results.filter(
    (r) => !r.ok && r.errorCode === 'region_blocked' && isRegional(r.provider),
  );
  // A cached answer returns instantly and says nothing about the connection.
  const online = results.some((r) => r.ok && !r.skippedReason && r.elapsedMs > 5);
  if (online) await switchOffUnreachable(blocked.map((r) => r.provider));
}

/** Switches off sources that cannot be reached from here, saying so. */
export async function switchOffUnreachable(providers: readonly ProviderId[]): Promise<void> {
  for (const provider of providers) {
    const config = uiStore.getState().settings.providers.find((p) => p.id === provider);
    if (!config?.enabled) continue;
    await toggleProvider(provider);
    addToast(
      'info',
      `${PROVIDER_LABELS[provider]} switched off`,
      'It could not be reached from your network or region. You can turn it back on in Settings.',
    );
  }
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
    if (!res.canceled) await disableRegionBlocked(res.results);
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

function patchTrackSearch(
  trackId: string,
  patch: (cur: TrackSearchState) => TrackSearchState,
): void {
  searchStore.setState((s) => {
    const cur = s.byTrackId[trackId];
    if (!cur) return s;
    return { ...s, byTrackId: { ...s.byTrackId, [trackId]: patch(cur) } };
  });
}

/** Keeps the current pick when it survived, otherwise falls back to the top candidate. */
function repairSelection(
  selectedId: string | null,
  candidates: readonly ProviderSearchCandidate[],
): string | null {
  return candidates.some((c) => c.id === selectedId) ? selectedId : candidates[0]?.id ?? null;
}

export async function retrySingleProviderSearch(
  track: TrackInfo,
  provider: ProviderId,
  queryText?: string,
): Promise<void> {
  const baseline = searchStore.getState().byTrackId[track.id];
  // One request at a time: two merges built on the same baseline would overwrite each other.
  if (!baseline || baseline.searching) return;
  const baselineRequestId = baseline.requestId;
  patchTrackSearch(track.id, (cur) => ({ ...cur, searching: true, retryingProvider: provider }));

  // Stale once the entry is gone, a newer search replaced it, or the user canceled.
  const isStale = (): boolean => {
    const cur = searchStore.getState().byTrackId[track.id];
    return !cur || cur.requestId !== baselineRequestId || !cur.searching;
  };

  try {
    const res = await getElectronApi().retryProviderSearch({
      trackId: track.id,
      requestId: `retry-${Date.now()}`,
      provider,
      query: buildTrackSearchQuery(track, queryText),
      filePath: track.filePath,
      existingCandidates: baseline.mergedCandidates,
    });
    if (isStale()) return;
    patchTrackSearch(track.id, (cur) => ({
      ...cur,
      searching: false,
      retryingProvider: null,
      results: [...cur.results.filter((r) => r.provider !== provider), res.result],
      mergedCandidates: res.mergedCandidates,
      selectedCandidateId: repairSelection(cur.selectedCandidateId, res.mergedCandidates),
    }));
    await disableRegionBlocked(searchStore.getState().byTrackId[track.id]?.results ?? []);
  } catch (err) {
    if (isStale()) return;
    patchTrackSearch(track.id, (cur) => ({ ...cur, searching: false, retryingProvider: null }));
    addToast('error', 'Retry failed', err instanceof Error ? err.message : String(err));
  }
}

/** Removes a disabled provider's result and every candidate that only it supplied. */
export function pruneProviderFromSearch(trackId: string, providerId: ProviderId): void {
  patchTrackSearch(trackId, (cur) => {
    const mergedCandidates = cur.mergedCandidates.flatMap((c) => {
      if (!c.sources.includes(providerId)) return [c];
      const sources = c.sources.filter((id) => id !== providerId);
      return sources.length > 0 ? [{ ...c, sources }] : [];
    });
    return {
      ...cur,
      results: cur.results.filter((r) => r.provider !== providerId),
      mergedCandidates,
      selectedCandidateId: repairSelection(cur.selectedCandidateId, mergedCandidates),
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
