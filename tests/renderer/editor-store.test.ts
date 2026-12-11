import { afterEach, describe, expect, it } from 'vitest';
import { parseLyrics } from '../../src/shared/lyrics';
import type { TrackInfo } from '../../src/shared/types';
import {
  editorStore,
  ensureTrackEditorSession,
  normalizeTrackSession,
  redoTrackEdit,
  revertTrackDraft,
  saveTrackLyricsSession,
  undoTrackEdit,
  updateTrackLyrics,
} from '../../src/renderer/src/stores/editorStore';
import { setTestElectronApi } from '../../src/renderer/src/services/electronBridge';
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
});
