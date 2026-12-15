import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { parseLyrics } from '../../src/shared/lyrics';
import type {
  BatchFetchItemResult,
  BatchProgressUpdate,
  BatchSaveTrackInput,
  BatchTrackUpdate,
  RemovedLyricRecord,
  TrackInfo,
} from '../../src/shared/types';
import { BatchWorkspace } from '../../src/renderer/src/features/batch/BatchWorkspace';
import { YtmStartupPrompt } from '../../src/renderer/src/features/dialogs/YtmStartupPrompt';
import { RemovedLyricsWorkspace } from '../../src/renderer/src/features/removed/RemovedLyricsWorkspace';
import { SettingsWorkspace } from '../../src/renderer/src/features/settings/SettingsWorkspace';
import { setTestElectronApi } from '../../src/renderer/src/services/electronBridge';
import { batchStore, resetBatchSubscriptions } from '../../src/renderer/src/stores/batchStore';
import {
  editorStore,
  ensureTrackEditorSession,
  updateTrackLyrics,
} from '../../src/renderer/src/stores/editorStore';
import { libraryStore } from '../../src/renderer/src/stores/libraryStore';
import { setSettingsSnapshot, setYtmPromptOpen, uiStore } from '../../src/renderer/src/stores/uiStore';
import { createMockElectronApi, makeRendererDefaultSettings } from './mockElectronApi';

function makeTrack(id: string, format: 'flac' | 'wav', hasLyrics = false): TrackInfo {
  const raw = hasLyrics ? '[00:01.00]Line one' : '';
  return {
    id,
    filePath: `C:\\Music\\Track-${id}.${format}`,
    fileName: `Track-${id}.${format}`,
    folderPath: 'C:\\Music',
    format,
    fileSizeBytes: 4096,
    modifiedAtMs: 1_700_000_000_000,
    metadata: {
      title: `Song ${id}`,
      artist: 'Batch Artist',
      album: 'Batch Album',
      albumArtist: '',
      durationSec: 180,
      trackNumber: 1,
      year: 2025,
    },
    embeddedLyricsRaw: raw || null,
    extraLyricTags: [],
    sidecarLrcPath: null,
    sidecarLyricsRaw: null,
    activeLyrics: parseLyrics(raw),
    status: {
      lyricType: hasLyrics ? 'synced' : 'empty',
      source: hasLyrics ? 'embedded' : 'none',
      hasEmbedded: hasLyrics && format !== 'wav',
      hasSidecar: false,
      extraTagCount: 0,
    },
  };
}

/** Opens the run dialog and accepts the recommended option. */
async function startBatch(user: ReturnType<typeof userEvent.setup>): Promise<void> {
  await user.click(screen.getByTestId('batch-fetch-btn'));
  const start = await screen.findByTestId('batch-start-btn');
  await waitFor(() => expect((start as HTMLButtonElement).disabled).toBe(false));
  await user.click(start);
}

describe('M6 Workspaces & Dialogs: Batch, Removed, Settings, YTM Prompt', () => {
  beforeEach(() => {
    setSettingsSnapshot({
      ...makeRendererDefaultSettings(),
      providers: [
        { id: 'lrclib', enabled: true, priority: 1 },
        { id: 'limusic', enabled: false, priority: 2 },
        { id: 'netease', enabled: true, priority: 3 },
      ],
    });
  });

  afterEach(() => {
    cleanup();
    resetBatchSubscriptions();
    window.localStorage.clear();
    batchStore.setState({
      running: false,
      progress: null,
      fetchResults: [],
      saveResults: [],
    });
    editorStore.setState({
      sessionsByTrackId: {},
      draftsByTrackId: {},
      savingTrackId: null,
      workbench: null,
    });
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
      ytmPromptOpen: false,
    }));
    setTestElectronApi(null);
    vi.restoreAllMocks();
  });

  it('BatchWorkspace fetches selected tracks, renders live progress, holds review items by default, and saves WAV as sidecar', async () => {
    const flacTrack = makeTrack('f1', 'flac', false);
    const wavTrack = makeTrack('w1', 'wav', false);
    let emitProgress: ((u: BatchProgressUpdate) => void) | null = null;

    const batchFetchLyrics = vi.fn(async () => {
      emitProgress?.({
        total: 2,
        completed: 2,
        succeeded: 1,
        failed: 1,
        currentTrackId: null,
        currentFileName: null,
      });
      return [
        {
          trackId: wavTrack.id,
          fileName: wavTrack.fileName,
          status: 'matched' as const,
          provider: 'lrclib' as const,
          lyricType: 'synced' as const,
          rawLyrics: '[00:01.00]Matched line',
        },
        {
          trackId: flacTrack.id,
          fileName: flacTrack.fileName,
          status: 'needs_review' as const,
          provider: 'netease' as const,
          lyricType: 'synced' as const,
          rawLyrics: '[00:01.00]Needs review line',
          reviewReasons: ['Duration diff 8s'],
        },
      ];
    });

    const batchSaveLyrics = vi.fn(async (items: BatchSaveTrackInput[]) =>
      items.map((item) => ({
        trackId: item.trackId,
        fileName: wavTrack.fileName,
        filePath: item.filePath,
        result: {
          ok: true,
          filePath: item.filePath,
          sidecarLrcPath: 'C:\\Music\\Track-w1.lrc',
          wroteEmbedded: false,
          wroteSidecar: true,
          verifiedType: 'synced' as const,
        },
      })),
    );

    const api = createMockElectronApi({
      onBatchProgress: vi.fn((cb) => {
        emitProgress = cb;
        return () => {
          emitProgress = null;
        };
      }),
      batchFetchLyrics,
      batchSaveLyrics,
    });
    setTestElectronApi(api);
    libraryStore.setState((s) => ({ ...s, tracks: [flacTrack, wavTrack] }));

    const user = userEvent.setup();
    render(<BatchWorkspace />);

    await startBatch(user);
    await waitFor(() => {
      expect(batchFetchLyrics).toHaveBeenCalledWith([flacTrack.id, wavTrack.id], {
        parallelTracks: 4,
      });
      expect(screen.getByTestId('batch-progress-bar').textContent).toContain('2/2 (100%)');
    });

    expect(screen.getByTestId(`batch-row-${flacTrack.id}`).textContent).toContain('Duration diff 8s');

    // Only matched track (w1) should be included by default; WAV uses sidecar mode.
    await user.click(screen.getByTestId('batch-save-btn'));
    const dialog = screen.getByRole('dialog', { name: 'Overwrite 1 file(s)?' });
    expect(dialog.textContent).toContain('0 item(s) will write embedded tags and 1 will write .lrc');
    expect(batchSaveLyrics).not.toHaveBeenCalled();

    // Cancel writes nothing.
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByTestId('confirm-dialog')).toBeNull();
    expect(batchSaveLyrics).not.toHaveBeenCalled();

    await user.click(screen.getByTestId('batch-save-btn'));
    await user.click(screen.getByRole('button', { name: 'Overwrite files' }));
    await waitFor(() => {
      expect(batchSaveLyrics).toHaveBeenCalledTimes(1);
    });
    expect(batchSaveLyrics.mock.calls[0]?.[0]).toEqual([
      expect.objectContaining({
        trackId: wavTrack.id,
        mode: 'sidecar',
      }),
    ]);
  });

  it('keeps saved rows listed, will not save them twice, and clears old badges on the next run', async () => {
    const track = makeTrack('s1', 'flac', false);
    const batchFetchLyrics = vi.fn(async () => [
      {
        trackId: track.id,
        fileName: track.fileName,
        status: 'matched' as const,
        provider: 'lrclib' as const,
        lyricType: 'synced' as const,
        rawLyrics: '[00:01.00]Matched line',
        regionBlocked: ['netease' as const],
      },
    ]);
    const batchSaveLyrics = vi.fn(async (items: BatchSaveTrackInput[]) =>
      items.map((item) => ({
        trackId: item.trackId,
        fileName: track.fileName,
        filePath: item.filePath,
        result: {
          ok: true,
          filePath: item.filePath,
          sidecarLrcPath: null,
          wroteEmbedded: true,
          wroteSidecar: false,
          verifiedType: 'synced' as const,
        },
        updatedTrack: makeTrack('s1', 'flac', true),
      })),
    );
    setTestElectronApi(createMockElectronApi({ batchFetchLyrics, batchSaveLyrics }));
    libraryStore.setState((s) => ({ ...s, tracks: [track] }));
    ensureTrackEditorSession(track);
    updateTrackLyrics(track, '[00:01.00]Typed by hand');

    const user = userEvent.setup();
    const view = render(<BatchWorkspace />);
    await startBatch(user);

    // A source the run could not reach is switched off.
    await waitFor(() => {
      const netease = uiStore.getState().settings.providers.find((p) => p.id === 'netease');
      expect(netease?.enabled).toBe(false);
    });

    await user.click(screen.getByTestId('batch-save-btn'));
    expect(screen.getByRole('dialog').textContent).toContain('Unsaved edits on 1 of these tracks');
    await user.click(screen.getByRole('button', { name: 'Overwrite files' }));

    // The track is no longer missing lyrics, yet its outcome stays on screen.
    await waitFor(() => {
      expect(screen.getByTestId('batch-row-s1').textContent).toContain('Saved');
    });
    expect((screen.getByTestId('batch-save-btn') as HTMLButtonElement).disabled).toBe(true);
    expect(editorStore.getState().sessionsByTrackId[track.id]).toBeUndefined();

    // Leaving the screen and coming back keeps the results.
    view.unmount();
    render(<BatchWorkspace />);
    expect(screen.getByTestId('batch-row-s1').textContent).toContain('Saved');

    batchFetchLyrics.mockResolvedValueOnce([]);
    await user.click(screen.getByRole('button', { name: /All Tracks/ }));
    await startBatch(user);
    await waitFor(() => {
      expect(screen.getByTestId('batch-row-s1').textContent).not.toContain('Saved');
    });
  });

  it('links the videos batch is sure of and flags the ones it is not', async () => {
    const sure = makeTrack('v1', 'flac', false);
    const doubt = makeTrack('v2', 'flac', false);
    const found = (track: TrackInfo, videoId: string, isSure: boolean) => ({
      trackId: track.id,
      fileName: track.fileName,
      status: 'no_match' as const,
      youtubeMatch: { videoId, title: `Title ${track.id}`, artist: 'Artist', sure: isSure },
    });
    const batchFetchLyrics = vi.fn(async () => [
      found(sure, 'sureVideo01', true),
      found(doubt, 'maybeVideo1', false),
    ]);
    setTestElectronApi(createMockElectronApi({ batchFetchLyrics }));
    libraryStore.setState((s) => ({ ...s, tracks: [sure, doubt] }));

    const user = userEvent.setup();
    render(<BatchWorkspace />);
    await startBatch(user);

    await waitFor(() => {
      expect(screen.getByTestId('batch-row-v1').textContent).toContain('Video linked: Title v1');
    });
    expect(screen.getByTestId('batch-row-v2').textContent).toContain('Unsure video: Title v2');
    const [first, second] = libraryStore.getState().tracks;
    expect(first?.youtubeVideoId).toBe('sureVideo01');
    expect(first?.youtubeMatchConfirmed).toBe('auto');
    expect(second?.youtubeVideoId).toBeUndefined();
  });

  it('lets the person pick how the batch runs, then lists each track as it goes', async () => {
    const a = makeTrack('p1', 'flac', false);
    const b = makeTrack('p2', 'flac', false);
    const c = makeTrack('p3', 'flac', false);
    let sendTrack: ((u: BatchTrackUpdate) => void) | null = null;
    let finish: ((r: BatchFetchItemResult[]) => void) | null = null;
    const batchFetchLyrics = vi.fn(
      () => new Promise<BatchFetchItemResult[]>((resolve) => (finish = resolve)),
    );
    setTestElectronApi(
      createMockElectronApi({
        batchFetchLyrics,
        onBatchTrack: vi.fn((cb) => {
          sendTrack = cb;
          return () => undefined;
        }),
      }),
    );
    libraryStore.setState((s) => ({ ...s, tracks: [a, b, c] }));

    const user = userEvent.setup();
    render(<BatchWorkspace />);
    await user.click(screen.getByTestId('batch-fetch-btn'));

    // The dialog shows the computer and recommends an option; the person can pick another.
    expect((await screen.findByTestId('batch-machine')).textContent).toContain('8 processor threads');
    expect(screen.getByTestId('batch-speed-balanced').textContent).toContain('Recommended');
    expect(screen.getByTestId('batch-speed-balanced').getAttribute('aria-checked')).toBe('true');
    await user.click(screen.getByTestId('batch-speed-fast'));
    await user.click(screen.getByTestId('batch-start-btn'));
    expect(batchFetchLyrics).toHaveBeenCalledWith(['p1', 'p2', 'p3'], { parallelTracks: 8 });

    const stateOf = (id: string): string | null =>
      screen.getByTestId(`batch-track-${id}`).getAttribute('data-state');
    await waitFor(() => expect(stateOf('p1')).toBe('waiting'));

    act(() => {
      sendTrack?.({ trackId: 'p1', status: null });
      sendTrack?.({ trackId: 'p2', status: null });
      sendTrack?.({ trackId: 'p1', status: 'matched', provider: 'lrclib', lyricType: 'synced', elapsedMs: 1500 });
    });
    expect([stateOf('p1'), stateOf('p2'), stateOf('p3')]).toEqual(['matched', 'searching', 'waiting']);
    expect(screen.getByTestId('batch-track-p1').textContent).toContain('lrclib (synced) · 1.5s');
    expect(screen.getByTestId('batch-track-panel').textContent).toContain(
      '1 searching · 1 waiting · 1 finished',
    );

    // The panel folds away to its summary and opens again.
    const toggle = screen.getByRole('button', { name: /Progress by track/ });
    await user.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    expect(screen.queryByTestId('batch-track-p1')).toBeNull();
    await user.click(toggle);
    expect(screen.getByTestId('batch-track-p1')).toBeTruthy();

    // Results settle any track whose last report was missed.
    act(() => {
      finish?.([
        { trackId: 'p1', fileName: a.fileName, status: 'matched' },
        { trackId: 'p2', fileName: b.fileName, status: 'no_match' },
        { trackId: 'p3', fileName: c.fileName, status: 'error', errorMessage: 'Offline' },
      ]);
    });
    await waitFor(() => expect(stateOf('p3')).toBe('error'));
    expect(stateOf('p2')).toBe('no_match');
    expect(screen.getByTestId('batch-track-p3').textContent).toContain('Offline');

    // The choice is remembered for next time.
    cleanup();
    render(<BatchWorkspace />);
    await user.click(screen.getByTestId('batch-fetch-btn'));
    await waitFor(() =>
      expect(screen.getByTestId('batch-speed-fast').getAttribute('aria-checked')).toBe('true'),
    );
  });

  it('still starts when the computer cannot be read', async () => {
    const track = makeTrack('q1', 'flac', false);
    const batchFetchLyrics = vi.fn(async () => []);
    setTestElectronApi(
      createMockElectronApi({
        batchFetchLyrics,
        getBatchPlan: vi.fn(async () => {
          throw new Error('unavailable');
        }),
      }),
    );
    libraryStore.setState((s) => ({ ...s, tracks: [track] }));

    const user = userEvent.setup();
    render(<BatchWorkspace />);
    await startBatch(user);

    expect(batchFetchLyrics).toHaveBeenCalledWith(['q1'], { parallelTracks: 2 });
  });

  it('lets the person fine-tune how many songs run at once with a slider', async () => {
    const track = makeTrack('s1', 'flac', false);
    const batchFetchLyrics = vi.fn(async () => []);
    setTestElectronApi(
      createMockElectronApi({
        batchFetchLyrics,
        // A modest computer: the "fast" preset stops well short of the slider's end.
        getBatchPlan: vi.fn(async () => ({
          machine: { logicalCores: 2, totalMemoryMb: 8192, freeMemoryMb: 4000 },
          options: [
            { id: 'gentle', label: 'Gentle', parallelTracks: 1, description: 'One song.' },
            { id: 'balanced', label: 'Balanced', parallelTracks: 2, description: 'A couple.' },
            { id: 'fast', label: 'Fast', parallelTracks: 4, description: 'Several.' },
          ],
          maxParallelTracks: 8,
          recommendedId: 'balanced',
          reason: 'A middle setting suits it.',
        })),
      }),
    );
    libraryStore.setState((s) => ({ ...s, tracks: [track] }));

    const user = userEvent.setup();
    render(<BatchWorkspace />);
    await user.click(screen.getByTestId('batch-fetch-btn'));

    const slider = (await screen.findByTestId('batch-parallel-slider')) as HTMLInputElement;
    // It starts on the recommended option and spans 1 to the most the plan allows.
    expect(slider.value).toBe('2');
    expect(slider.max).toBe('8');
    expect(screen.getByTestId('batch-speed-balanced').getAttribute('aria-checked')).toBe('true');

    // An in-between number matches no preset.
    fireEvent.change(slider, { target: { value: '3' } });
    expect(screen.getByTestId('batch-parallel-value').textContent).toBe('3');
    for (const id of ['gentle', 'balanced', 'fast']) {
      expect(screen.getByTestId(`batch-speed-${id}`).getAttribute('aria-checked')).toBe('false');
    }
    expect(screen.queryByTestId('batch-parallel-warning')).toBeNull();

    // Going past the "fast" preset warns; a preset moves the slider back.
    fireEvent.change(slider, { target: { value: '6' } });
    expect(screen.getByTestId('batch-parallel-warning')).toBeTruthy();
    await user.click(screen.getByTestId('batch-speed-fast'));
    expect(slider.value).toBe('4');
    expect(screen.queryByTestId('batch-parallel-warning')).toBeNull();

    fireEvent.change(slider, { target: { value: '3' } });
    await user.click(screen.getByTestId('batch-start-btn'));
    expect(batchFetchLyrics).toHaveBeenCalledWith(['s1'], { parallelTracks: 3 });

    // The exact number is remembered for next time.
    cleanup();
    render(<BatchWorkspace />);
    await user.click(screen.getByTestId('batch-fetch-btn'));
    await waitFor(() =>
      expect((screen.getByTestId('batch-parallel-slider') as HTMLInputElement).value).toBe('3'),
    );
  });

  it('SettingsWorkspace quick access opens a folded section and scrolls to it', async () => {
    setTestElectronApi(createMockElectronApi());
    const scrolled: string[] = [];
    const original = HTMLElement.prototype.scrollIntoView;
    HTMLElement.prototype.scrollIntoView = function scrollIntoView() {
      scrolled.push(this.id);
    };
    try {
      const user = userEvent.setup();
      render(<SettingsWorkspace />);
      const header = screen.getByRole('button', { name: /AI translation/ });
      expect(header.getAttribute('aria-expanded')).toBe('false');

      const jumps = within(screen.getByRole('navigation', { name: 'Quick access' }));
      await user.click(jumps.getByRole('button', { name: 'AI' }));
      expect(header.getAttribute('aria-expanded')).toBe('true');
      expect(document.activeElement).toBe(header);

      // Choosing it again keeps it open and scrolls back to it.
      await user.click(jumps.getByRole('button', { name: 'AI' }));
      expect(header.getAttribute('aria-expanded')).toBe('true');
      expect(scrolled).toEqual(['settings-card-ai', 'settings-card-ai']);
    } finally {
      HTMLElement.prototype.scrollIntoView = original;
    }
  });

  it('RemovedLyricsWorkspace filters blacklisted records, restores individual entries, and confirms Restore All', async () => {
    let records: RemovedLyricRecord[] = [
      {
        fingerprint: 'fp-111',
        provider: 'lrclib',
        title: 'Bad Match',
        artist: 'Artist A',
        album: 'Album A',
        lyricType: 'synced',
        lineCount: 2,
        snippetLines: ['Line one', 'Line two'],
        removedAt: 1_700_000_000_000,
      },
      {
        fingerprint: 'fp-222',
        provider: 'netease',
        title: 'Another Song',
        artist: 'Artist B',
        album: 'Album B',
        lyricType: 'word',
        lineCount: 4,
        snippetLines: ['Alpha', 'Beta'],
        removedAt: 1_700_000_100_000,
      },
    ];

    const api = createMockElectronApi({
      listRemovedLyrics: vi.fn(async () => records),
      restoreRemovedLyrics: vi.fn(async (fps) => {
        records = records.filter((r) => !fps.includes(r.fingerprint));
        return records;
      }),
      restoreAllRemovedLyrics: vi.fn(async () => {
        records = [];
        return records;
      }),
    });
    setTestElectronApi(api);

    const user = userEvent.setup();
    render(<RemovedLyricsWorkspace />);

    await waitFor(() => {
      expect(screen.getByTestId('removed-item-fp-111')).toBeTruthy();
      expect(screen.getByTestId('removed-item-fp-222')).toBeTruthy();
    });

    await user.type(screen.getByLabelText('Filter removed lyrics'), 'Another');
    expect(screen.queryByTestId('removed-item-fp-111')).toBeNull();
    expect(screen.getByTestId('removed-item-fp-222')).toBeTruthy();

    await user.clear(screen.getByLabelText('Filter removed lyrics'));
    await user.click(screen.getByRole('button', { name: 'Restore Bad Match' }));

    await waitFor(() => {
      expect(screen.queryByTestId('removed-item-fp-111')).toBeNull();
      expect(screen.getByTestId('removed-item-fp-222')).toBeTruthy();
    });

    await user.click(screen.getByTestId('removed-restore-all-btn'));
    expect(await screen.findByTestId('confirm-dialog')).toBeTruthy();
    await user.click(screen.getByTestId('confirm-dialog-confirm-btn'));

    await waitFor(() => {
      expect(screen.queryByTestId('removed-item-fp-222')).toBeNull();
    });
  });

  it('SettingsWorkspace renders Limusic privacy note, reorders providers, handles write-only secrets, and confirms Reset', async () => {
    const base = uiStore.getState().settings;
    const api = createMockElectronApi({
      setSecret: vi.fn(async () => ({ ...base, hasMusixmatchToken: true })),
      resetSettings: vi.fn(async () => base),
    });
    setTestElectronApi(api);

    // Limusic on and first, as a new install has it.
    setSettingsSnapshot({
      ...uiStore.getState().settings,
      providers: [
        { id: 'limusic', enabled: true, priority: 1 },
        { id: 'lrclib', enabled: true, priority: 2 },
        { id: 'netease', enabled: true, priority: 3 },
      ],
    });
    const user = userEvent.setup();
    render(<SettingsWorkspace />);
    // Priority and accounts start folded away.
    expect(screen.queryByRole('button', { name: 'Move netease synced up' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Expand all' }));

    // Limusic can be switched off, and carries its explicit privacy disclosure.
    const limusicCheckbox = screen.getByLabelText('Enable limusic') as HTMLInputElement;
    expect(limusicCheckbox.checked).toBe(true);
    expect(limusicCheckbox.disabled).toBe(false);
    const limusicNote = screen.getByTestId('limusic-privacy-note').textContent ?? '';
    expect(limusicNote).toContain('needs a YouTube Music match');
    expect(limusicNote).toContain('video ID, title, artist, and length');

    // Reorder source and format rows; the top row cannot move further up.
    const limusicUp = screen.getByRole('button', { name: 'Move limusic word-by-word up' });
    expect((limusicUp as HTMLButtonElement).disabled).toBe(true);
    await user.click(screen.getByRole('button', { name: 'Move netease synced up' }));
    await waitFor(() => {
      expect(api.updateSettings).toHaveBeenCalledWith({
        priorityOrder: [
          { provider: 'limusic', format: 'word' },
          { provider: 'netease', format: 'word' },
          { provider: 'limusic', format: 'synced' },
          { provider: 'netease', format: 'synced' },
          { provider: 'lrclib', format: 'synced' },
          { provider: 'limusic', format: 'plain' },
          { provider: 'lrclib', format: 'plain' },
          { provider: 'netease', format: 'plain' },
        ],
      });
    });

    // Write-only secret handling clears field after Save.
    const mxInput = screen.getByLabelText('Musixmatch User Token') as HTMLInputElement;
    await user.type(mxInput, 'super-secret-mx');
    await user.click(screen.getByRole('button', { name: 'Save Musixmatch User Token' }));
    await waitFor(() => {
      expect(api.setSecret).toHaveBeenCalledWith({
        key: 'musixmatchToken',
        value: 'super-secret-mx',
      });
      expect(mxInput.value).toBe('');
      expect(screen.getByText('Configured')).toBeTruthy();
    });

    // Confirm dialog guards Reset Defaults.
    await user.click(screen.getByTestId('settings-reset-btn'));
    expect(await screen.findByTestId('confirm-dialog')).toBeTruthy();
    await user.click(screen.getByTestId('confirm-dialog-confirm-btn'));
    await waitFor(() => {
      expect(api.resetSettings).toHaveBeenCalledTimes(1);
    });
  });

  it('SettingsWorkspace manages self-hosted Boidu URL, Musixmatch browser sign-in, and NetEase browser sign-in', async () => {
    const base = makeRendererDefaultSettings();
    setSettingsSnapshot(base);

    const api = createMockElectronApi({
      updateSettings: vi.fn(async (patch) => ({ ...base, ...patch })),
      musixmatchSignIn: vi.fn(async () => ({
        signedIn: true,
        settings: { ...base, hasMusixmatchToken: true },
      })),
      neteaseSignIn: vi.fn(async () => ({
        signedIn: true,
        settings: { ...base, hasNeteaseCookie: true },
      })),
      neteaseSignOut: vi.fn(async () => ({
        ...base,
        hasNeteaseCookie: false,
      })),
    });
    setTestElectronApi(api);

    const user = userEvent.setup();
    render(<SettingsWorkspace />);
    await user.click(screen.getByRole('button', { name: 'Expand all' }));

    const boiduUrlInput = screen.getByLabelText('Self-Hosted Boidu Base URL') as HTMLInputElement;
    await user.clear(boiduUrlInput);
    await user.type(boiduUrlInput, 'http://localhost:8080/getLyrics');
    await user.click(screen.getByRole('button', { name: 'Save Self-Hosted Boidu Base URL' }));
    await waitFor(() => {
      expect(api.updateSettings).toHaveBeenCalledWith({
        boiduBaseUrl: 'http://localhost:8080/getLyrics',
      });
    });

    expect(screen.getByText(/www\.musixmatch\.com/i)).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Musixmatch Browser Sign-In' }));
    await waitFor(() => {
      expect(api.musixmatchSignIn).toHaveBeenCalledTimes(1);
      expect(uiStore.getState().settings.hasMusixmatchToken).toBe(true);
    });

    await user.click(screen.getByRole('button', { name: 'NetEase Browser Sign-In' }));
    await waitFor(() => {
      expect(api.neteaseSignIn).toHaveBeenCalledTimes(1);
      expect(uiStore.getState().settings.hasNeteaseCookie).toBe(true);
    });

    await user.click(screen.getByRole('button', { name: 'Sign Out NetEase' }));
    await waitFor(() => {
      expect(api.neteaseSignOut).toHaveBeenCalledTimes(1);
      expect(uiStore.getState().settings.hasNeteaseCookie).toBe(false);
    });
  });

  it('YtmStartupPrompt persists dont-show-again and initiates browser sign-in', async () => {
    const settings = makeRendererDefaultSettings();
    const api = createMockElectronApi({
      ytMusicSignIn: vi.fn(async () => ({
        signedIn: true,
        settings: { ...settings, hasYtMusicCookies: true },
      })),
    });
    setTestElectronApi(api);
    setSettingsSnapshot({ ...settings, ytMusicShowSignInPrompt: true });
    setYtmPromptOpen(true);

    const user = userEvent.setup();
    render(<YtmStartupPrompt />);

    expect(screen.getByTestId('ytm-startup-prompt')).toBeTruthy();
    await user.click(screen.getByLabelText("Don't show this prompt again"));
    await user.click(screen.getByRole('button', { name: 'Not Now' }));

    await waitFor(() => {
      expect(api.ytMusicSetShowPrompt).toHaveBeenCalledWith(false);
      expect(screen.queryByTestId('ytm-startup-prompt')).toBeNull();
    });

    // Reopen and sign in.
    setYtmPromptOpen(true);
    await user.click(await screen.findByTestId('ytm-prompt-signin-btn'));
    await waitFor(() => {
      expect(api.ytMusicSignIn).toHaveBeenCalledTimes(1);
      expect(uiStore.getState().settings.hasYtMusicCookies).toBe(true);
    });
  });
});
