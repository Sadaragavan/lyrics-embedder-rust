import { afterEach, describe, expect, it, vi } from 'vitest';
import { parseLyrics } from '../../src/shared/lyrics';
import type { LyricLayerRole, SaveTrackOutcome, TrackInfo } from '../../src/shared/types';
import {
  buildTrackSessionPreview,
  editorStore,
  ensureTrackEditorSession,
  hydrateEditorDrafts,
  normalizeTrackSession,
  redoTrackEdit,
  revertTrackDraft,
  saveTrackLyricsSession,
  undoTrackEdit,
  updateTrackLyrics,
} from '../../src/renderer/src/stores/editorStore';
import { setTestElectronApi } from '../../src/renderer/src/services/electronBridge';
import { draftAutosaver } from '../../src/renderer/src/services/draftAutosaver';
import { createMockElectronApi } from './mockElectronApi';

function makeTrack(): TrackInfo {
  const raw = '[00:05.00]Line two\n[00:01.00]Line one';
  return {
    id: 'track-ed-1',
    filePath: 'C:\\Music\\ed.flac',
    fileName: 'ed.flac',
    folderPath: 'C:\\Music',
    format: 'flac',
    fileSizeBytes: 1000,
    modifiedAtMs: 1_700_000_000_000,
    metadata: {
      title: 'Ed Track',
      artist: 'Ed Artist',
      album: 'Album',
      albumArtist: '',
      durationSec: 180,
      trackNumber: 1,
      year: 2025,
    },
    embeddedLyricsRaw: raw,
    extraLyricTags: [],
    sidecarLrcPath: null,
    sidecarLyricsRaw: null,
    activeLyrics: parseLyrics(raw),
    status: {
      lyricType: 'synced',
      source: 'embedded',
      hasEmbedded: true,
      hasSidecar: false,
      extraTagCount: 0,
    },
  };
}

describe('editorStore undo/redo, normalize, save, and revert', () => {
  afterEach(() => {
    vi.useRealTimers();
    draftAutosaver.cancelTrack(makeTrack().id);
    editorStore.setState({
      sessionsByTrackId: {},
      draftsByTrackId: {},
      savingTrackId: null,
      workbench: null,
    });
    setTestElectronApi(null);
  });

  it('tracks dirty state, supports single-step undo/redo, normalizes order, and clears drafts after verified save', async () => {
    const track = makeTrack();
    const api = createMockElectronApi();
    setTestElectronApi(api);

    const initial = ensureTrackEditorSession(track);
    expect(initial.dirty).toBe(false);

    // Simulate single undoable Alignment Workbench edit.
    const mergedText = '[00:05.00]Line two\n[00:05.00]Trad two\n[00:01.00]Line one\n[00:01.00]Trad one';
    updateTrackLyrics(track, mergedText, { pushHistory: true });
    expect(editorStore.getState().sessionsByTrackId[track.id]?.dirty).toBe(true);
    expect(editorStore.getState().sessionsByTrackId[track.id]?.past).toHaveLength(1);

    // Undo reverts in one step.
    expect(undoTrackEdit(track.id)).toBe(true);
    expect(editorStore.getState().sessionsByTrackId[track.id]?.dirty).toBe(false);

    // Redo restores in one step.
    expect(redoTrackEdit(track.id)).toBe(true);
    expect(editorStore.getState().sessionsByTrackId[track.id]?.rawText).toBe(mergedText);

    // Normalize sorts out-of-order timestamps chronologically.
    normalizeTrackSession(track);
    const normalizedText = editorStore.getState().sessionsByTrackId[track.id]!.rawText;
    expect(normalizedText.indexOf('[00:01.00]')).toBeLessThan(normalizedText.indexOf('[00:05.00]'));

    // Revert clears draft cleanly.
    await revertTrackDraft(track);
    expect(api.deleteDraft).toHaveBeenCalledWith(track.id);
    expect(editorStore.getState().sessionsByTrackId[track.id]?.dirty).toBe(false);

    // Save writes via IPC.
    updateTrackLyrics(track, '[00:01.00]Final saved line');
    const ok = await saveTrackLyricsSession(track);
    expect(ok).toBe(true);
    expect(api.saveTrackLyrics).toHaveBeenCalled();
  });

  it('reconciles sessions when the track on disk changes', () => {
    setTestElectronApi(createMockElectronApi());
    const track = makeTrack();
    const initial = ensureTrackEditorSession(track);
    expect(buildTrackSessionPreview({ ...track })).toBe(initial);
    expect(ensureTrackEditorSession({ ...track })).toBe(initial);

    // A clean session is rebuilt from the new baseline with no history.
    const changed = { ...track, activeLyrics: parseLyrics('[00:02.00]Rescanned') };
    const rebuilt = ensureTrackEditorSession(changed);
    expect(rebuilt.rawText).toContain('Rescanned');
    expect(rebuilt.past).toHaveLength(0);
    expect(rebuilt.dirty).toBe(false);

    // A dirty session keeps the edit and history, and recomputes `dirty`.
    updateTrackLyrics(changed, '[00:02.00]My edit');
    const again = { ...changed, activeLyrics: parseLyrics('[00:03.00]Changed again') };
    const kept = ensureTrackEditorSession(again);
    expect(kept.rawText).toBe('[00:02.00]My edit');
    expect(kept.past).toHaveLength(1);
    expect(kept.baselineRaw).toContain('Changed again');
    expect(kept.dirty).toBe(true);

    const caughtUp = { ...again, activeLyrics: parseLyrics('[00:02.00]My edit') };
    expect(ensureTrackEditorSession(caughtUp).dirty).toBe(false);
  });

  it('autosaves undo and redo of a role-only edit and restores the draft roles', async () => {
    vi.useFakeTimers();
    const raw = '[00:01.00]Original\n[00:01.00]Second layer';
    const track = { ...makeTrack(), activeLyrics: parseLyrics(raw) };
    const api = createMockElectronApi();
    setTestElectronApi(api);
    const roles: LyricLayerRole[][] = [['primary', 'romanization']];
    updateTrackLyrics(track, raw, { lineRoles: roles });
    expect(ensureTrackEditorSession(track).dirty).toBe(true);
    await vi.advanceTimersByTimeAsync(650);
    expect(api.saveDraft).toHaveBeenLastCalledWith(expect.objectContaining({ rawText: raw }), roles);

    expect(undoTrackEdit(track.id)).toBe(true);
    await vi.advanceTimersByTimeAsync(650);
    expect(api.deleteDraft).toHaveBeenCalledWith(track.id);
    expect(redoTrackEdit(track.id)).toBe(true);
    await vi.advanceTimersByTimeAsync(650);
    expect(api.saveDraft).toHaveBeenCalledTimes(2);

    const { draftsByTrackId } = editorStore.getState();
    hydrateEditorDrafts(draftsByTrackId, [track], { [track.id]: roles });
    const recovered = ensureTrackEditorSession(track);
    expect(recovered.lineRoles).toEqual(roles);
    expect(recovered.dirty).toBe(true);
  });

  it('keeps edits and undo history made while a save is in flight', async () => {
    const track = makeTrack();
    const saved = '[00:01.00]Saved snapshot';
    const newer = '[00:01.00]Newer edit';
    let finishSave!: (value: SaveTrackOutcome) => void;
    const api = createMockElectronApi({
      saveTrackLyrics: vi.fn(() => new Promise<SaveTrackOutcome>((resolve) => { finishSave = resolve; })),
    });
    setTestElectronApi(api);
    updateTrackLyrics(track, saved);
    const saving = saveTrackLyricsSession(track);
    await vi.waitFor(() => expect(api.saveTrackLyrics).toHaveBeenCalled());
    updateTrackLyrics(track, newer);
    const updatedTrack = { ...track, activeLyrics: parseLyrics(saved) };
    finishSave({
      result: { ok: true, filePath: track.filePath, sidecarLrcPath: null, wroteEmbedded: true, wroteSidecar: false, verifiedType: 'synced' },
      updatedTrack,
    });
    expect(await saving).toBe(true);
    expect(ensureTrackEditorSession(updatedTrack)).toMatchObject({ rawText: newer, dirty: true });
    expect(api.saveDraft).toHaveBeenLastCalledWith(expect.objectContaining({ rawText: newer }), [['primary']]);
    expect(undoTrackEdit(track.id)).toBe(true);
    expect(ensureTrackEditorSession(updatedTrack)).toMatchObject({ rawText: saved, dirty: false });
    expect(undoTrackEdit(track.id)).toBe(true);
    expect(ensureTrackEditorSession(updatedTrack).rawText).toContain('Line one');
  });
});
