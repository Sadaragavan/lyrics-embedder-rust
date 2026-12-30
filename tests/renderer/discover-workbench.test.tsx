import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { parseLyrics } from '../../src/shared/lyrics';
import type { ProviderSearchCandidate, TrackInfo } from '../../src/shared/types';
import { CandidateInspector } from '../../src/renderer/src/features/discover/CandidateInspector';
import { DiscoveryWorkspace } from '../../src/renderer/src/features/discover/DiscoveryWorkspace';
import { AiAssistantDrawer } from '../../src/renderer/src/features/drawers/AiAssistantDrawer';
import { TagInspectorDrawer } from '../../src/renderer/src/features/drawers/TagInspectorDrawer';
import { TimelineGrid } from '../../src/renderer/src/features/studio/TimelineGrid';
import { AlignmentWorkbench } from '../../src/renderer/src/features/workbench/AlignmentWorkbench';
import { setTestElectronApi } from '../../src/renderer/src/services/electronBridge';
import {
  editorStore,
  ensureTrackEditorSession,
  undoTrackEdit,
} from '../../src/renderer/src/stores/editorStore';
import { libraryStore } from '../../src/renderer/src/stores/libraryStore';
import { searchStore } from '../../src/renderer/src/stores/searchStore';
import { setActiveDrawer, setSettingsSnapshot, uiStore } from '../../src/renderer/src/stores/uiStore';
import { createMockElectronApi, makeRendererDefaultSettings } from './mockElectronApi';

function makeTrack(overrides?: Partial<TrackInfo>): TrackInfo {
  const raw = '[00:01.00]First line here\n[00:05.00]Second line here';
  const doc = parseLyrics(raw);
  return {
    id: 'track-m5b',
    filePath: 'C:\\Music\\Demo.flac',
    fileName: 'Demo.flac',
    folderPath: 'C:\\Music',
    format: 'flac',
    fileSizeBytes: 8192,
    modifiedAtMs: 1_700_000_000_000,
    metadata: {
      title: 'Demo Song',
      artist: 'Demo Artist',
      album: 'Demo Album',
      albumArtist: '',
      durationSec: 200,
      trackNumber: 1,
      year: 2025,
    },
    embeddedLyricsRaw: raw,
    extraLyricTags: [],
    sidecarLrcPath: null,
    sidecarLyricsRaw: null,
    activeLyrics: doc,
    savedLineRoles: doc.lines.map(() => ['primary']),
    status: {
      lyricType: 'synced',
      source: 'embedded',
      hasEmbedded: true,
      hasSidecar: false,
      extraTagCount: 0,
    },
    ...overrides,
  };
}

function makeCandidate(overrides?: Partial<ProviderSearchCandidate>): ProviderSearchCandidate {
  const raw = '[00:01.00]Premiere ligne\n[00:05.00]Deuxieme ligne';
  return {
    id: 'cand-1',
    provider: 'lrclib',
    title: 'Demo Song',
    artist: 'Demo Artist',
    album: 'Demo Album',
    durationSec: 200,
    lyricType: 'synced',
    rawLyrics: raw,
    document: parseLyrics(raw),
    hasTranslation: false,
    hasRomanization: false,
    instrumental: false,
    durationDiffSec: 0,
    titleSimilarity: 1,
    artistSimilarity: 1,
    likelyMatch: true,
    checkReasons: [],
    sources: ['lrclib'],
    attribution: {
      displayName: 'LRCLIB',
    },
    ...overrides,
  };
}

describe('M5b Discover, Alignment Workbench, AI Drawer & Tag Inspector', () => {
  beforeEach(() => {
    setSettingsSnapshot({
      ...makeRendererDefaultSettings(),
      providers: [
        { id: 'lrclib', enabled: true, priority: 1 },
        { id: 'limusic', enabled: false, priority: 2 },
      ],
    });
  });

  afterEach(() => {
    cleanup();
    editorStore.setState({
      sessionsByTrackId: {},
      draftsByTrackId: {},
      savingTrackId: null,
      workbench: null,
    });
    searchStore.setState({ byTrackId: {} });
    libraryStore.setState({
      folders: [],
      tracks: [],
      selectedTrackId: null,
      checkedTrackIds: new Set(),
      searchFilterText: '',
      statusFilter: 'all',
      loading: false,
      scanning: false,
      lastScanStats: null,
    });
    uiStore.setState((s) => ({
      ...s,
      activityTab: 'studio',
      studioMode: 'stage',
      activeDrawer: 'none',
    }));
    setTestElectronApi(null);
    vi.restoreAllMocks();
  });

  it('always opens Alignment Workbench for Translation/Romanization even on perfect match ("Looks right, apply") and commits as 1 undoable step', async () => {
    const cand = makeCandidate();
    const api = createMockElectronApi({
      searchLyrics: vi.fn(async (req) => ({
        trackId: req.trackId,
        requestId: req.requestId,
        results: [{ provider: 'lrclib' as const, ok: true, candidates: [cand], elapsedMs: 12 }],
        mergedCandidates: [cand],
        localSidecar: null,
      })),
    });
    setTestElectronApi(api);

    const track = makeTrack();
    libraryStore.setState((s) => ({ ...s, tracks: [track], selectedTrackId: track.id }));
    ensureTrackEditorSession(track);

    const user = userEvent.setup();
    render(
      <>
        <DiscoveryWorkspace track={track} />
        <AlignmentWorkbench track={track} />
      </>,
    );

    await user.click(screen.getByTestId('search-lyrics-btn'));
    await waitFor(() => {
      expect(screen.getByTestId(`candidate-card-${cand.id}`)).toBeTruthy();
    });

    await user.click(screen.getByTestId('apply-as-translation-btn'));

    // Must open AlignmentWorkbench even for 0ms perfect match, displaying "Looks right, apply".
    const workbench = await screen.findByTestId('alignment-workbench');
    expect(workbench).toBeTruthy();
    const applyBtn = screen.getByTestId('workbench-apply-button');
    expect(applyBtn.textContent).toBe('Looks right, apply');

    const baselineRaw = editorStore.getState().sessionsByTrackId[track.id]!.rawText;
    await user.click(applyBtn);

    await waitFor(() => {
      expect(screen.queryByTestId('alignment-workbench')).toBeNull();
    });

    const afterApply = editorStore.getState().sessionsByTrackId[track.id]!;
    expect(afterApply.rawText).toContain('[00:01.00]Premiere ligne');
    expect(afterApply.rawText).toContain('[00:05.00]Deuxieme ligne');
    expect(afterApply.past.length).toBe(1);

    // Must revert cleanly in a single undo step.
    undoTrackEdit(track.id);
    const afterUndo = editorStore.getState().sessionsByTrackId[track.id]!;
    expect(afterUndo.rawText).toBe(baselineRaw);
    expect(afterUndo.future.length).toBe(1);
  });

  it('allows blacklisting candidates and linking a YouTube Music video from Discover', async () => {
    const cand = makeCandidate({ id: 'cand-rm' });
    const ytmCand = makeCandidate({
      id: 'ytm-vid-1',
      provider: 'ytmusic-search',
      videoId: 'dQw4w9WgXcQ',
      title: 'Demo Song (Official)',
    });
    const removeLyric = vi.fn(async () => []);
    const confirmYtMusicVideoId = vi.fn(async () => undefined);

    const api = createMockElectronApi({
      searchLyrics: vi.fn(async (req) => ({
        trackId: req.trackId,
        requestId: req.requestId,
        results: [{ provider: 'lrclib' as const, ok: true, candidates: [cand], elapsedMs: 10 }],
        mergedCandidates: [cand],
        localSidecar: null,
      })),
      removeLyric,
      searchYtMusicVideoId: vi.fn(async () => ({
        provider: 'ytmusic-search' as const,
        ok: true,
        candidates: [ytmCand],
        elapsedMs: 15,
      })),
      confirmYtMusicVideoId,
    });
    setTestElectronApi(api);

    const track = makeTrack();
    libraryStore.setState((s) => ({ ...s, tracks: [track], selectedTrackId: track.id }));

    const user = userEvent.setup();
    render(<DiscoveryWorkspace track={track} />);

    await user.click(screen.getByTestId('search-lyrics-btn'));
    await waitFor(() => {
      expect(screen.getByTestId('candidate-card-cand-rm')).toBeTruthy();
    });

    await user.click(screen.getByRole('button', { name: 'Remove Demo Song' }));
    await waitFor(() => {
      expect(removeLyric).toHaveBeenCalledTimes(1);
      expect(screen.queryByTestId('candidate-card-cand-rm')).toBeNull();
    });

    await user.click(screen.getByRole('button', { name: 'Link YTM Video' }));
    await waitFor(() => {
      expect(screen.getByText('Select YouTube Music match (improves Limusic & Unison accuracy)')).toBeTruthy();
    });
    await user.click(screen.getByRole('button', { name: 'Use Match' }));
    await waitFor(() => {
      expect(confirmYtMusicVideoId).toHaveBeenCalledWith(track.id, 'dQw4w9WgXcQ', 'user');
    });
  });

  it('opens Alignment Workbench from Timeline column Align button, fixes crossings, and supports scoped Ctrl+Z/Ctrl+Y', async () => {
    const api = createMockElectronApi();
    setTestElectronApi(api);

    // Primary lines + Translation layer with a word crossing into row 2 (-50ms before row 2 start).
    const raw = '[00:01.00]First line\n[00:05.00]Second line';
    const track = makeTrack({
      embeddedLyricsRaw: raw,
      activeLyrics: parseLyrics(raw),
    });
    ensureTrackEditorSession(track);

    // Incoming romanization with crossing trailing token at 4900ms (within 150ms before 5000ms line).
    const crossingIncoming = '[00:01.00]<00:01.00>Alpha <00:04.90>Beta\n[00:05.00]<00:05.00>Gamma';
    const cand = makeCandidate({
      id: 'cand-cross',
      rawLyrics: crossingIncoming,
      document: parseLyrics(crossingIncoming),
    });

    const user = userEvent.setup();
    render(
      <>
        <CandidateInspector track={track} candidate={cand} />
        <AlignmentWorkbench track={track} />
        <TimelineGrid track={track} />
      </>,
    );

    // Apply via Romanization button -> opens workbench with 1 detected crossing.
    await user.click(screen.getByTestId('apply-as-romanization-btn'));
    await screen.findByTestId('alignment-workbench');

    const fixBtn = await screen.findByRole('button', { name: /Fix Crossings \(1\)/ });
    await user.click(fixBtn);

    const row0Input = screen.getByLabelText('Aligned row 1') as HTMLInputElement;
    const row1Input = screen.getByLabelText('Aligned row 2') as HTMLInputElement;
    expect(row0Input.value).toBe('Alpha');
    expect(row1Input.value).toBe('Beta Gamma');

    // Scoped Ctrl+Z undoes locally without closing workbench or touching editorStore.
    fireEvent.keyDown(window, { key: 'z', ctrlKey: true });
    expect((screen.getByLabelText('Aligned row 1') as HTMLInputElement).value).toBe('Alpha Beta');

    // Scoped Ctrl+Y redoes locally.
    fireEvent.keyDown(window, { key: 'y', ctrlKey: true });
    expect((screen.getByLabelText('Aligned row 1') as HTMLInputElement).value).toBe('Alpha');

    await user.click(screen.getByTestId('workbench-apply-button'));
    await waitFor(() => {
      expect(screen.queryByTestId('alignment-workbench')).toBeNull();
    });

    // Reopenable directly from Timeline romanization column header "Align" button.
    const alignColBtn = screen.getByRole('button', { name: 'Align romanization' });
    await user.click(alignColBtn);
    expect(await screen.findByTestId('alignment-workbench')).toBeTruthy();
  });

  it('AI Drawer calls aiTransformLyrics and hands output to Alignment Workbench', async () => {
    setSettingsSnapshot({
      ...makeRendererDefaultSettings(),
      hasAiApiKey: true,
    });
    const aiTransformLyrics = vi.fn(async (req) => ({
      trackId: req.trackId,
      mode: req.mode,
      lines: [
        { index: 0, output: 'Premiere ligne' },
        { index: 1, output: 'Deuxieme ligne' },
      ],
    }));
    const api = createMockElectronApi({ aiTransformLyrics });
    setTestElectronApi(api);

    const track = makeTrack();
    ensureTrackEditorSession(track);
    setActiveDrawer('ai');

    const user = userEvent.setup();
    const { rerender } = render(
      <>
        <AiAssistantDrawer track={track} />
        <AlignmentWorkbench track={track} />
      </>,
    );

    await user.click(screen.getByTestId('ai-generate-btn'));
    await waitFor(() => {
      expect(aiTransformLyrics).toHaveBeenCalledTimes(1);
    });

    await screen.findByTestId('ai-open-workbench-btn');
    const other = { ...track, id: 'different-ai-track' };
    rerender(<><AiAssistantDrawer track={other} /><AlignmentWorkbench track={other} /></>);
    expect(screen.queryByTestId('ai-open-workbench-btn')).toBeNull();
    rerender(<><AiAssistantDrawer track={track} /><AlignmentWorkbench track={track} /></>);
    await user.click(screen.getByRole('button', { name: 'romanize' }));
    await user.click(screen.getByTestId('ai-open-workbench-btn'));

    expect(await screen.findByTestId('alignment-workbench')).toBeTruthy();
    expect(screen.getByTestId('workbench-apply-button').textContent).toBe('Looks right, apply');
    expect(editorStore.getState().workbench?.targetRole).toBe('translation');
  });

  it('renders neutral skipped chips and descriptive tooltips for 0-hit and network/timeout providers', async () => {
    setSettingsSnapshot({
      ...makeRendererDefaultSettings(),
      hasMusixmatchToken: false,
      providers: [
        { id: 'musixmatch', enabled: true, priority: 1 },
        { id: 'limusic', enabled: true, priority: 2 },
        { id: 'kugou', enabled: true, priority: 3 },
        { id: 'qqmusic', enabled: true, priority: 4 },
      ],
    });

    const api = createMockElectronApi({
      searchLyrics: vi.fn(async (req) => ({
        trackId: req.trackId,
        requestId: req.requestId,
        results: [
          {
            provider: 'musixmatch' as const,
            ok: true,
            candidates: [],
            elapsedMs: 0,
            skippedReason: 'token_required',
          },
          {
            provider: 'limusic' as const,
            ok: true,
            candidates: [],
            elapsedMs: 0,
            skippedReason: 'missing_ytm_video',
          },
          { provider: 'kugou' as const, ok: true, candidates: [], elapsedMs: 12 },
          {
            provider: 'qqmusic' as const,
            ok: false,
            candidates: [],
            elapsedMs: 3100,
            errorCode: 'timeout' as const,
            errorMessage: 'Connection timed out after 3000ms.',
          },
        ],
        mergedCandidates: [],
        localSidecar: null,
      })),
    });
    setTestElectronApi(api);

    const track = makeTrack();
    libraryStore.setState((s) => ({ ...s, tracks: [track], selectedTrackId: track.id }));

    const user = userEvent.setup();
    render(<DiscoveryWorkspace track={track} />);

    await user.click(screen.getByTestId('search-lyrics-btn'));

    const mxmChip = await screen.findByTestId('provider-chip-musixmatch');
    expect(mxmChip.getAttribute('title')).toBe('Sign in via Settings to enable Musixmatch');
    expect(screen.queryByRole('button', { name: 'Retry musixmatch' })).toBeNull();

    expect(screen.getByTestId('provider-chip-limusic').getAttribute('title')).toBe(
      'Needs linked YTM video (click Link YTM Video)',
    );
    expect(screen.getByTestId('provider-chip-kugou').getAttribute('title')).toBe(
      'kugou returned no matches for this track',
    );
    expect(screen.getByTestId('provider-chip-qqmusic').getAttribute('title')).toContain(
      'qqmusic timed out',
    );
    expect(screen.getByRole('button', { name: 'Retry qqmusic' })).toBeTruthy();
  });

  it('Tag Inspector Drawer displays metadata, WAV sidecar warning, linked YTM video, and extra lyric tags', () => {
    const wavTrack = makeTrack({
      format: 'wav',
      filePath: 'C:\\Music\\Wave.wav',
      fileName: 'Wave.wav',
      sidecarLrcPath: 'C:\\Music\\Wave.lrc',
      youtubeVideoId: 'abc12345678',
      youtubeMatchConfidence: 'sure',
      extraLyricTags: [{ key: 'USLT:spa', value: 'Letra extra' }],
    });
    setActiveDrawer('tags');

    render(<TagInspectorDrawer track={wavTrack} />);

    const drawer = screen.getByTestId('tag-inspector-drawer');
    expect(drawer.textContent).toContain('Demo Song');
    expect(drawer.textContent).toContain('WAV writes strictly as UTF-8 .lrc sidecars');
    expect(drawer.textContent).toContain('abc12345678 (sure)');
    expect(drawer.textContent).toContain('USLT:spa');
    expect(drawer.textContent).toContain('Letra extra');
    expect(drawer.textContent).toContain('Cleared on save');
  });

  async function searchWith(cands: ProviderSearchCandidate[]) {
    setTestElectronApi(
      createMockElectronApi({
        searchLyrics: vi.fn(async (req) => ({
          trackId: req.trackId,
          requestId: req.requestId,
          results: [{ provider: 'lrclib' as const, ok: true, candidates: cands, elapsedMs: 5 }],
          mergedCandidates: cands,
          localSidecar: null,
        })),
      }),
    );
    const track = makeTrack();
    libraryStore.setState((s) => ({ ...s, tracks: [track], selectedTrackId: track.id }));
    const user = userEvent.setup();
    const view = render(<DiscoveryWorkspace track={track} />);
    await user.click(screen.getByTestId('search-lyrics-btn'));
    await screen.findByTestId(`candidate-card-${cands[0]!.id}`);
    return { user, track, view };
  }

  it('filters candidates without overwriting the pick, and restores it when cleared', async () => {
    const synced = makeCandidate({ id: 'c-synced' });
    const plain = makeCandidate({ id: 'c-plain', lyricType: 'plain' });
    const { user, track } = await searchWith([synced, plain]);
    const picked = () => searchStore.getState().byTrackId[track.id]?.selectedCandidateId;

    await user.click(screen.getByTestId('candidate-card-c-plain'));
    const synPlus = screen.getByRole('button', { name: 'Synced+' });
    await user.click(synPlus);
    expect(synPlus.getAttribute('aria-pressed')).toBe('true');
    expect(screen.queryByTestId('candidate-card-c-plain')).toBeNull();
    expect(picked()).toBe('c-plain');

    await user.click(screen.getByRole('button', { name: 'Any type' }));
    expect(screen.getByTestId('candidate-card-c-plain').className).toContain('--accent');
    expect(picked()).toBe('c-plain');
  });

  it('shows a distinct empty state for filters and resets them', async () => {
    const { user } = await searchWith([makeCandidate({ id: 'c-only' })]);

    await user.click(screen.getByRole('button', { name: 'Word' }));
    expect(screen.getByText('No candidates match the active filters')).toBeTruthy();
    expect(screen.getByRole('group', { name: 'Candidate filters' })).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Reset filters' }));
    expect(screen.getByTestId('candidate-card-c-only')).toBeTruthy();
  });

  it('resets filters when the track changes', async () => {
    const { user, track, view } = await searchWith([makeCandidate({ id: 'c-only' })]);
    await user.click(screen.getByRole('button', { name: 'Word' }));

    view.rerender(<DiscoveryWorkspace track={makeTrack({ id: 'other-track' })} />);
    view.rerender(<DiscoveryWorkspace track={track} />);

    expect(screen.getByTestId('candidate-card-c-only')).toBeTruthy();
  });

  it('toggles providers from their chips and keeps Retry separate', async () => {
    const retryProviderSearch = vi.fn();
    const api = createMockElectronApi({
      retryProviderSearch,
      searchLyrics: vi.fn(async (req) => ({
        trackId: req.trackId,
        requestId: req.requestId,
        results: [{ provider: 'lrclib' as const, ok: false, candidates: [], elapsedMs: 5 }],
        mergedCandidates: [],
        localSidecar: null,
      })),
    });
    setTestElectronApi(api);
    setSettingsSnapshot({
      ...makeRendererDefaultSettings(),
      providers: [
        { id: 'lrclib', enabled: true, priority: 1 },
        { id: 'limusic', enabled: false, priority: 2 },
        { id: 'ytmusic-search', enabled: false, priority: 3 },
      ],
    });
    const user = userEvent.setup();
    render(<DiscoveryWorkspace track={makeTrack()} />);

    expect(screen.queryByTestId('provider-chip-ytmusic-search')).toBeNull();
    const disabledChip = screen.getByTestId('provider-chip-limusic');
    expect(disabledChip.getAttribute('title')).toBe('disabled — click to enable');
    expect(disabledChip.textContent).toContain('disabled');
    expect(
      screen.getByRole('button', { name: 'Enable limusic' }).getAttribute('aria-pressed'),
    ).toBe('false');

    await user.click(screen.getByTestId('search-lyrics-btn'));
    const retry = await screen.findByRole('button', { name: 'Retry lrclib' });
    const toggle = screen.getByRole('button', { name: 'Disable lrclib' });
    expect(toggle.contains(retry)).toBe(false);
    await user.click(retry);
    expect(api.updateSettings).not.toHaveBeenCalled();
    expect(retryProviderSearch).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'Disable lrclib' }));
    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: 'Enable lrclib' }).getAttribute('aria-pressed'),
      ).toBe('false');
    });
    expect(uiStore.getState().settings.providers.map((p) => p.id)).toEqual([
      'lrclib',
      'limusic',
      'ytmusic-search',
    ]);
    expect(screen.queryByRole('button', { name: 'Retry lrclib' })).toBeNull();
    expect(api.searchLyrics).toHaveBeenCalledTimes(1);
  });
});
