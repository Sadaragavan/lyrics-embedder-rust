import { afterEach, describe, expect, it, vi } from 'vitest';
import { setTestElectronApi } from '../../src/renderer/src/services/electronBridge';
import {
  pruneProviderFromSearch,
  retrySingleProviderSearch,
  searchStore,
  selectCandidateForTrack,
  startTrackSearch,
} from '../../src/renderer/src/stores/searchStore';
import { uiStore } from '../../src/renderer/src/stores/uiStore';
import { parseLyrics } from '../../src/shared/lyrics';
import type {
  ProviderId,
  ProviderSearchCandidate,
  RetryProviderSearchResponse,
  TrackInfo,
} from '../../src/shared/types';
import { createMockElectronApi } from './mockElectronApi';

const track: TrackInfo = {
  id: 'track-s',
  filePath: 'C:\\Music\\s.flac',
  fileName: 's.flac',
  folderPath: 'C:\\Music',
  format: 'flac',
  fileSizeBytes: 1,
  modifiedAtMs: 1,
  metadata: {
    title: 'Song',
    artist: 'Artist',
    album: '',
    albumArtist: '',
    durationSec: 200,
    trackNumber: 1,
    year: 2025,
  },
  embeddedLyricsRaw: null,
  extraLyricTags: [],
  sidecarLrcPath: null,
  sidecarLyricsRaw: null,
  activeLyrics: parseLyrics(''),
  status: {
    lyricType: 'empty',
    source: 'none',
    hasEmbedded: false,
    hasSidecar: false,
    extraTagCount: 0,
  },
};

function cand(id: string, sources: ProviderId[]): ProviderSearchCandidate {
  return {
    id,
    provider: sources[0]!,
    title: 'Song',
    artist: 'Artist',
    album: '',
    durationSec: 200,
    lyricType: 'synced',
    rawLyrics: `[00:01.00]${id}`,
    document: parseLyrics(`[00:01.00]${id}`),
    hasTranslation: false,
    hasRomanization: false,
    instrumental: false,
    likelyMatch: true,
    checkReasons: [],
    sources,
    durationDiffSec: 0,
    titleSimilarity: 1,
    artistSimilarity: 1,
  };
}

const first = cand('first', ['lrclib']);
const shared = cand('shared', ['lrclib', 'kugou']);
const fresh = cand('fresh', ['kugou']);

function searchResponse() {
  return vi.fn(async (req: { trackId: string; requestId: string }) => ({
    trackId: req.trackId,
    requestId: req.requestId,
    results: [{ provider: 'kugou' as const, ok: false, candidates: [], elapsedMs: 1 }],
    mergedCandidates: [first, shared],
    localSidecar: null,
  }));
}

const entry = () => searchStore.getState().byTrackId[track.id]!;

describe('searchStore retry and pruning', () => {
  afterEach(() => {
    searchStore.setState({ byTrackId: {} });
    uiStore.setState((s) => ({ ...s, toasts: [] }));
    setTestElectronApi(null);
  });

  it('sends the on-screen candidates and stores the server ranking verbatim', async () => {
    const retryProviderSearch = vi.fn(async () => ({
      result: { provider: 'kugou' as const, ok: true, candidates: [fresh], elapsedMs: 1 },
      mergedCandidates: [fresh, shared, first],
    }));
    setTestElectronApi(
      createMockElectronApi({ searchLyrics: searchResponse(), retryProviderSearch }),
    );

    await startTrackSearch(track);
    selectCandidateForTrack(track.id, 'shared');
    await retrySingleProviderSearch(track, 'kugou');

    expect(retryProviderSearch).toHaveBeenCalledWith(
      expect.objectContaining({ existingCandidates: [first, shared] }),
    );
    expect(entry().mergedCandidates.map((c) => c.id)).toEqual(['fresh', 'shared', 'first']);
    expect(entry().selectedCandidateId).toBe('shared');
    expect(entry().searching).toBe(false);
    expect(entry().results).toHaveLength(1);
  });

  it('resets searching and toasts when the retry rejects', async () => {
    setTestElectronApi(
      createMockElectronApi({
        searchLyrics: searchResponse(),
        retryProviderSearch: vi.fn(async () => {
          throw new Error('boom');
        }),
      }),
    );

    await startTrackSearch(track);
    await retrySingleProviderSearch(track, 'kugou');

    expect(entry().searching).toBe(false);
    expect(entry().mergedCandidates).toHaveLength(2);
    expect(uiStore.getState().toasts.at(-1)?.message).toBe('Retry failed');
  });

  it('discards a retry response that a newer search has superseded', async () => {
    let release: (value: RetryProviderSearchResponse) => void = () => undefined;
    setTestElectronApi(
      createMockElectronApi({
        searchLyrics: searchResponse(),
        retryProviderSearch: vi.fn(
          () => new Promise<RetryProviderSearchResponse>((resolve) => (release = resolve)),
        ),
      }),
    );

    await startTrackSearch(track);
    const pending = retrySingleProviderSearch(track, 'kugou');
    await startTrackSearch(track);
    release({
      result: { provider: 'kugou', ok: true, candidates: [fresh], elapsedMs: 1 },
      mergedCandidates: [fresh],
    });
    await pending;

    expect(entry().mergedCandidates.map((c) => c.id)).toEqual(['first', 'shared']);
  });

  it('prunes a disabled provider and repairs the selection', async () => {
    setTestElectronApi(createMockElectronApi({ searchLyrics: searchResponse() }));
    await startTrackSearch(track);

    pruneProviderFromSearch(track.id, 'lrclib');

    expect(entry().mergedCandidates.map((c) => c.id)).toEqual(['shared']);
    expect(entry().mergedCandidates[0]?.sources).toEqual(['kugou']);
    expect(entry().selectedCandidateId).toBe('shared');
  });
});
