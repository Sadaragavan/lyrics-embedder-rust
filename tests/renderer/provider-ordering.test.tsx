import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DiscoveryWorkspace } from '../../src/renderer/src/features/discover/DiscoveryWorkspace';
import { setTestElectronApi } from '../../src/renderer/src/services/electronBridge';
import { libraryStore } from '../../src/renderer/src/stores/libraryStore';
import { searchStore } from '../../src/renderer/src/stores/searchStore';
import { setSettingsSnapshot, uiStore } from '../../src/renderer/src/stores/uiStore';
import type {
  ProviderConfig,
  ProviderId,
  ProviderSearchCandidate,
  ProviderSearchResult,
  TrackInfo,
  ElectronApi,
} from '../../src/shared/types';
import { createMockElectronApi, makeRendererDefaultSettings } from './mockElectronApi';

const track = {
  id: 't1',
  filePath: 'C:/music/song.flac',
  fileName: 'song.flac',
  directory: 'C:/music',
  format: 'flac',
  metadata: { title: 'Song', artist: 'Artist', album: '', durationSec: 200 },
} as unknown as TrackInfo;

function useProviders(...list: [ProviderId, boolean][]): void {
  const providers: ProviderConfig[] = list.map(([id, enabled], i) => ({
    id,
    enabled,
    priority: i + 1,
  }));
  setSettingsSnapshot({ ...makeRendererDefaultSettings(), providers });
}

function hit(provider: ProviderId): ProviderSearchResult {
  const candidate: ProviderSearchCandidate = {
    id: `${provider}-1`,
    provider,
    title: 'Song',
    artist: 'Artist',
    album: '',
    durationSec: 200,
    lyricType: 'synced',
    rawLyrics: '[00:01.00]Line',
    document: { lines: [], type: 'synced' } as unknown as ProviderSearchCandidate['document'],
    hasTranslation: false,
    hasRomanization: false,
    instrumental: false,
    likelyMatch: true,
    checkReasons: [],
    sources: [provider],
    durationDiffSec: 0,
    titleSimilarity: 1,
    artistSimilarity: 1,
  };
  return { provider, ok: true, candidates: [candidate], elapsedMs: 40 };
}

function searchReturning(results: ProviderSearchResult[]) {
  return vi.fn(async (req: Parameters<ElectronApi['searchLyrics']>[0]) => ({
    trackId: req.trackId,
    requestId: req.requestId,
    results,
    mergedCandidates: [],
    localSidecar: null,
  }));
}

const chipOrder = (): string[] =>
  screen
    .getAllByTestId(/^provider-chip-/)
    .map((el) => el.getAttribute('data-testid')!.replace('provider-chip-', ''));

const videoMatch = vi.fn(async () => ({
  candidates: [{ ...hit('ytmusic-search').candidates[0]!, videoId: 'dQw4w9WgXcQ' }],
}));

describe('Discover source order, YouTube Music match and region handling', () => {
  afterEach(() => {
    cleanup();
    window.localStorage.clear();
    searchStore.setState({ byTrackId: {}, notOnYtMusic: {} });
    libraryStore.setState((s) => ({ ...s, tracks: [], selectedTrackId: null }));
    uiStore.setState((s) => ({ ...s, toasts: [] }));
    setTestElectronApi(null);
    vi.clearAllMocks();
  });

  it('lists switched-on sources first, then puts sources with lyrics ahead after a search', async () => {
    useProviders(['kugou', false], ['netease', true], ['lrclib', true], ['musixmatch', true]);
    setTestElectronApi(createMockElectronApi({ searchLyrics: searchReturning([hit('lrclib')]) }));
    const user = userEvent.setup();
    render(<DiscoveryWorkspace track={track} />);
    // Switched-off sources start folded away, and Musixmatch is not listed at all.
    expect(chipOrder()).toEqual(['netease', 'lrclib']);
    await user.click(screen.getByRole('button', { name: /^Disabled/ }));
    expect(chipOrder()).toEqual(['netease', 'lrclib', 'kugou']);

    await user.click(screen.getByTestId('search-lyrics-btn'));
    await waitFor(() => expect(chipOrder()).toEqual(['lrclib', 'netease', 'kugou']));
  });

  it('asks for a YouTube Music match before searching; Skip asks again, Isn’t listed does not', async () => {
    useProviders(['limusic', true], ['lrclib', true]);
    const searchLyrics = searchReturning([hit('lrclib')]);
    setTestElectronApi(createMockElectronApi({ searchLyrics, searchYtMusicVideoId: videoMatch }));
    const user = userEvent.setup();
    render(<DiscoveryWorkspace track={track} />);
    expect(screen.getByRole('button', { name: 'Disable limusic' })).toBeTruthy();

    await user.click(screen.getByTestId('search-lyrics-btn'));
    await screen.findByRole('button', { name: 'Use Match' });
    expect(searchLyrics).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Skip' }));
    await waitFor(() => expect(searchLyrics).toHaveBeenCalledTimes(1));

    await user.click(screen.getByTestId('search-lyrics-btn'));
    await user.click(await screen.findByRole('button', { name: 'Isn’t listed' }));
    await waitFor(() => expect(searchLyrics).toHaveBeenCalledTimes(2));

    await user.click(screen.getByTestId('search-lyrics-btn'));
    await waitFor(() => expect(searchLyrics).toHaveBeenCalledTimes(3));
    expect(videoMatch).toHaveBeenCalledTimes(2);
  });

  it('searches with the chosen video ID', async () => {
    useProviders(['limusic', true]);
    const searchLyrics = searchReturning([]);
    setTestElectronApi(createMockElectronApi({ searchLyrics, searchYtMusicVideoId: videoMatch }));
    const user = userEvent.setup();
    render(<DiscoveryWorkspace track={track} />);

    await user.click(screen.getByTestId('search-lyrics-btn'));
    await user.click(await screen.findByRole('button', { name: 'Use Match' }));
    await waitFor(() => expect(searchLyrics).toHaveBeenCalledTimes(1));
    expect(searchLyrics.mock.calls[0]![0].query.youtubeVideoId).toBe('dQw4w9WgXcQ');
  });

  it('stops asking for a match once Limusic is switched off', async () => {
    useProviders(['limusic', true], ['lrclib', true]);
    const searchLyrics = searchReturning([]);
    setTestElectronApi(createMockElectronApi({ searchLyrics, searchYtMusicVideoId: videoMatch }));
    const user = userEvent.setup();
    render(<DiscoveryWorkspace track={track} />);

    await user.click(screen.getByRole('button', { name: 'Disable limusic' }));
    await waitFor(() =>
      expect(
        uiStore.getState().settings.providers.find((p) => p.id === 'limusic')?.enabled,
      ).toBe(false),
    );
    await user.click(screen.getByTestId('search-lyrics-btn'));
    await waitFor(() => expect(searchLyrics).toHaveBeenCalledTimes(1));
    expect(videoMatch).not.toHaveBeenCalled();
  });

  it('says which identical results a card stands for', async () => {
    useProviders(['kugou', true], ['lrclib', true]);
    const card = { ...hit('kugou').candidates[0]!, sources: ['kugou', 'lrclib'] as ProviderId[] };
    const copy = { ...card, id: 'kugou-2' };
    card.mergedIds = ['kugou-1', 'kugou-2', 'lrclib-1'];
    const results: ProviderSearchResult[] = [
      { ...hit('kugou'), candidates: [card, copy] },
      hit('lrclib'),
    ];
    setTestElectronApi(
      createMockElectronApi({
        searchLyrics: vi.fn(async (req: Parameters<ElectronApi['searchLyrics']>[0]) => ({
          trackId: req.trackId,
          requestId: req.requestId,
          results,
          mergedCandidates: [card],
          localSidecar: null,
        })),
      }),
    );
    render(<DiscoveryWorkspace track={track} />);

    await userEvent.setup().click(screen.getByTestId('search-lyrics-btn'));
    expect((await screen.findByTestId('candidate-card-kugou-1')).textContent).toContain(
      'Identical results: Kugou ×2, LRCLIB',
    );
  });

  const blocked: ProviderSearchResult = {
    provider: 'netease',
    ok: false,
    candidates: [],
    elapsedMs: 40,
    errorCode: 'region_blocked',
  };

  it('switches off a region-blocked source and says why', async () => {
    useProviders(['netease', true], ['lrclib', true]);
    setTestElectronApi(
      createMockElectronApi({ searchLyrics: searchReturning([blocked, hit('lrclib')]) }),
    );
    render(<DiscoveryWorkspace track={track} />);

    await userEvent.setup().click(screen.getByTestId('search-lyrics-btn'));
    await waitFor(() => {
      expect(
        uiStore.getState().settings.providers.find((p) => p.id === 'netease')?.enabled,
      ).toBe(false);
    });
    expect(uiStore.getState().toasts.some((t) => t.message.includes('switched off'))).toBe(true);
  });

  it('keeps sources on when nothing else could be reached either', async () => {
    useProviders(['netease', true], ['lrclib', true]);
    const api = createMockElectronApi({
      searchLyrics: searchReturning([
        blocked,
        { provider: 'lrclib', ok: false, candidates: [], elapsedMs: 40, errorCode: 'network' },
      ]),
    });
    setTestElectronApi(api);
    render(<DiscoveryWorkspace track={track} />);

    await userEvent.setup().click(screen.getByTestId('search-lyrics-btn'));
    await screen.findByRole('button', { name: 'Retry netease' });
    expect(api.updateSettings).not.toHaveBeenCalled();
  });
});
