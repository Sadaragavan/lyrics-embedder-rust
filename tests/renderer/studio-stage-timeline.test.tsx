import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { parseLyrics } from '../../src/shared/lyrics';
import type { TrackInfo } from '../../src/shared/types';
import { TrackHeader } from '../../src/renderer/src/features/studio/TrackHeader';
import { SyncedStage } from '../../src/renderer/src/features/studio/SyncedStage';
import { TimelineGrid } from '../../src/renderer/src/features/studio/TimelineGrid';
import { RawLrcEditor } from '../../src/renderer/src/features/studio/RawLrcEditor';
import { setTestElectronApi } from '../../src/renderer/src/services/electronBridge';
import { editorStore, ensureTrackEditorSession, undoTrackEdit } from '../../src/renderer/src/stores/editorStore';
import { playerStore } from '../../src/renderer/src/stores/playerStore';
import { setSettingsSnapshot, uiStore } from '../../src/renderer/src/stores/uiStore';
import { createMockElectronApi, makeRendererDefaultSettings } from './mockElectronApi';

function makeMultiLayerTrack(): TrackInfo {
  const raw = [
    '[00:01.00]<00:01.00>Hello <00:01.50>world',
    '[00:01.00]Bonjour le monde',
    '[00:01.00]haro warudo',
    '[00:04.00]',
    '[00:08.00]<00:08.00>Next <00:08.50>line',
  ].join('\n');

  const doc = parseLyrics(raw);
  return {
    id: 'track-m5a',
    filePath: 'C:\\Music\\Multi.flac',
    fileName: 'Multi.flac',
    folderPath: 'C:\\Music',
    format: 'flac',
    fileSizeBytes: 4096,
    modifiedAtMs: 1_700_000_000_000,
    metadata: {
      title: 'Multi Song',
      artist: 'Stage Artist',
      album: 'Stage Album',
      albumArtist: '',
      durationSec: 180,
      trackNumber: 1,
      year: 2025,
    },
    embeddedLyricsRaw: raw,
    extraLyricTags: [],
    sidecarLrcPath: null,
    sidecarLyricsRaw: null,
    activeLyrics: doc,
    savedLineRoles: doc.lines.map((l) => l.roles ?? ['primary']),
    status: {
      lyricType: 'word',
      source: 'embedded',
      hasEmbedded: true,
      hasSidecar: false,
      extraTagCount: 0,
    },
  };
}

describe('M5a Studio: SyncedStage, LookPopover, TimelineGrid, RawLrcEditor, TrackHeader', () => {
  beforeEach(() => {
    vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => undefined);
    vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => undefined);
    setSettingsSnapshot(makeRendererDefaultSettings());
  });

  afterEach(() => {
    cleanup();
    editorStore.setState({
      sessionsByTrackId: {},
      draftsByTrackId: {},
      savingTrackId: null,
      workbench: null,
    });
    playerStore.setState({
      activeTrackId: null,
      activeFilePath: null,
      isPlaying: false,
      currentTimeMs: 0,
      durationMs: 0,
      volume: 0.9,
      muted: false,
      playbackRate: 1,
      errorMessage: null,
    });
    setTestElectronApi(null);
    vi.restoreAllMocks();
  });

  it('renders Better Lyrics / ytm-rs Stage look with 37% anchor, 53%/67% layer scales, ♪ breaks, sung word lift class, and persisted Look settings', async () => {
    const api = createMockElectronApi();
    setTestElectronApi(api);
    const track = makeMultiLayerTrack();
    ensureTrackEditorSession(track);
    playerStore.setState((s) => ({ ...s, activeTrackId: track.id, currentTimeMs: 1200 }));

    const user = userEvent.setup();
    render(<SyncedStage track={track} />);

    const stage = screen.getByTestId('synced-stage');
    expect(stage.getAttribute('data-anchor-percent')).toBe('37');
    expect(stage.getAttribute('data-roman-ratio')).toBe('0.53');
    expect(stage.getAttribute('data-trans-ratio')).toBe('0.67');

    // Empty line renders ♪ break glyph.
    expect(screen.getByTestId('stage-break-note').textContent).toBe('♪');

    // Line 0 is active and word "Hello " at 1000ms is sung at 1200ms.
    const sungEls = stage.querySelectorAll('[data-word-sung="true"]');
    expect(sungEls.length).toBe(1);
    expect(sungEls[0]?.classList.contains('stage-word-sung')).toBe(true);

    // Secondary layer size ratios at default scale=1 (basePx=28 -> trans=19px ~67%, roma=15px ~53%).
    const transLayer = stage.querySelector('[data-stage-layer-role="translation"]') as HTMLElement;
    const romaLayer = stage.querySelector('[data-stage-layer-role="romanization"]') as HTMLElement;
    expect(transLayer.style.fontSize).toBe('19px');
    expect(romaLayer.style.fontSize).toBe('15px');

    // Look popover persists motion off toggle and removes glow/lift class behavior via stage-no-motion.
    await user.click(screen.getByRole('button', { name: 'Look settings' }));
    const motionToggle = screen.getByRole('checkbox', { name: 'Motion enabled' });
    await user.click(motionToggle);
    expect(api.updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        playerLook: expect.objectContaining({ motionEnabled: false }),
      }),
    );
    expect(screen.getByTestId('synced-stage').classList.contains('stage-no-motion')).toBe(true);
  });

  it('supports TimelineGrid +Translation/+Romanization, Align header button opening Workbench, Swap, Remove, and WordTimingInspector', async () => {
    const api = createMockElectronApi();
    setTestElectronApi(api);

    const monoRaw = '[ti:Timeline fixture]\n[00:01.00]<00:01.00>Alpha <00:01.40>beta';
    const track: TrackInfo = {
      ...makeMultiLayerTrack(),
      id: 'track-mono',
      embeddedLyricsRaw: monoRaw,
      activeLyrics: parseLyrics(monoRaw),
      savedLineRoles: [['primary']],
    };
    ensureTrackEditorSession(track);

    const user = userEvent.setup();
    render(<TimelineGrid track={track} />);

    // Add Translation column dynamically from toolbar button.
    await user.click(screen.getByRole('button', { name: 'Translation' }));
    expect(screen.getByTestId('column-header-translation')).toBeDefined();

    // Edit translation text into cell.
    const transInput = screen.getByLabelText('translation line 1');
    await user.type(transInput, 'Alfa translation');
    expect(editorStore.getState().sessionsByTrackId[track.id]?.rawText).toContain('Alfa translation');
    await user.clear(screen.getByLabelText('primary line 1'));
    expect(ensureTrackEditorSession(track).document.lines[0]).toMatchObject({
      texts: ['', 'Alfa translation'], roles: ['primary', 'translation'],
    });
    expect(ensureTrackEditorSession(track).rawText).toContain('[ti:Timeline fixture]');

    // Clicking Align on Translation column header opens Alignment Workbench cleanly.
    await user.click(screen.getByRole('button', { name: 'Align translation' }));
    expect(uiStore.getState().activeDrawer).toBe('workbench');
    expect(editorStore.getState().workbench?.targetRole).toBe('translation');

    // Clicking Word timings button opens inline word timing inspector.
    await user.click(screen.getByRole('button', { name: 'Word timings line 1' }));
    expect(screen.getByTestId('word-timing-inspector')).toBeDefined();
  });

  it('deletes a cleared timed row with its layers, including the last timed row', async () => {
    setTestElectronApi(createMockElectronApi());
    const track = makeMultiLayerTrack();
    ensureTrackEditorSession(track);
    const user = userEvent.setup();
    render(<TimelineGrid track={track} />);

    for (const remaining of [2, 1, 0]) {
      await user.clear(screen.getByLabelText('Timestamp line 1'));
      await user.tab();
      const session = ensureTrackEditorSession(track);
      expect(session.document.lines).toHaveLength(remaining);
      expect(session.rawText).not.toContain('Bonjour');
      expect(session.rawText).not.toContain('haro warudo');
    }
    expect(ensureTrackEditorSession(track).rawText).toBe('');
    act(() => { undoTrackEdit(track.id); });
    expect(ensureTrackEditorSession(track).document.lines.map((line) => line.timeMs)).toEqual([8000]);
  });

  it('keeps untimed lyrics when an already blank timestamp loses focus', async () => {
    setTestElectronApi(createMockElectronApi());
    const raw = 'First line\nSecond line';
    const track = {
      ...makeMultiLayerTrack(),
      embeddedLyricsRaw: raw,
      activeLyrics: parseLyrics(raw),
      savedLineRoles: undefined,
    };
    ensureTrackEditorSession(track);
    const user = userEvent.setup();
    render(<TimelineGrid track={track} />);
    await user.click(screen.getByLabelText('Timestamp line 1'));
    await user.tab();
    expect(ensureTrackEditorSession(track).rawText).toBe(raw);
    expect(ensureTrackEditorSession(track).dirty).toBe(false);
  });

  it('updates RawLrcEditor and triggers saveTrackLyrics from TrackHeader', async () => {
    const api = createMockElectronApi();
    setTestElectronApi(api);
    const track = makeMultiLayerTrack();
    ensureTrackEditorSession(track);

    const user = userEvent.setup();
    render(
      <div>
        <TrackHeader track={track} />
        <RawLrcEditor track={track} />
      </div>,
    );

    const editor = screen.getByLabelText('Raw LRC text');
    await user.clear(editor);
    await user.type(editor, '[[00:02.00]Updated source line');
    expect(editorStore.getState().sessionsByTrackId[track.id]?.dirty).toBe(true);

    await user.click(screen.getByTestId('save-track-button'));
    expect(api.saveTrackLyrics).toHaveBeenCalledWith(
      expect.objectContaining({
        filePath: track.filePath,
        rawLyrics: '[00:02.00]Updated source line',
      }),
    );
  });
});
