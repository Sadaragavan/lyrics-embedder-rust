import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { parseLyrics } from '../../src/shared/lyrics';
import type { TrackInfo } from '../../src/shared/types';
import { App } from '../../src/renderer/src/App';
import { setTestElectronApi } from '../../src/renderer/src/services/electronBridge';
import { audioEngine } from '../../src/renderer/src/services/audioEngine';
import { uiStore } from '../../src/renderer/src/stores/uiStore';
import { createMockElectronApi, makeRendererDefaultSettings } from './mockElectronApi';

function makeTrack(id: string, title: string, lyricType: 'word' | 'empty'): TrackInfo {
  const rawLyrics = lyricType === 'word' ? '[00:01.00]<00:01.00>Hello <00:01.50>world' : '';
  return {
    id,
    filePath: `C:\\Music\\${title}.flac`,
    fileName: `${title}.flac`,
    folderPath: 'C:\\Music',
    format: 'flac',
    fileSizeBytes: 2048,
    modifiedAtMs: 1_700_000_000_000,
    metadata: {
      title,
      artist: 'Artist Name',
      album: 'Album Name',
      albumArtist: '',
      durationSec: 185,
      trackNumber: 1,
      year: 2025,
    },
    embeddedLyricsRaw: rawLyrics || null,
    extraLyricTags: [],
    sidecarLrcPath: null,
    sidecarLyricsRaw: null,
    activeLyrics: parseLyrics(rawLyrics),
    status: {
      lyricType,
      source: lyricType === 'empty' ? 'none' : 'embedded',
      hasEmbedded: lyricType !== 'empty',
      hasSidecar: false,
      extraTagCount: 0,
    },
  };
}

describe('AppShell, LibrarySidebar, TransportBar, and CommandPalette', () => {
  beforeEach(() => {
    vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => undefined);
    vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => undefined);
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockImplementation(async () => undefined);
  });

  afterEach(() => {
    cleanup();
    audioEngine.dispose();
    setTestElectronApi(null);
    vi.restoreAllMocks();
  });

  it('mounts shell, filters library tracks, switches tabs/modes, toggles batch checkboxes, opens Ctrl+K palette, and handles save unload ack', async () => {
    const tWord = makeTrack('t1', 'Starlight', 'word');
    const tMissing = makeTrack('t2', 'Silent Instrumental', 'empty');
    let unloadCallback: ((filePath: string) => void) | null = null;

    const api = createMockElectronApi({
      getLibraryState: vi.fn(async () => ({
        folders: ['C:\\Music'],
        tracks: [tWord, tMissing],
        settings: makeRendererDefaultSettings(),
        drafts: {},
      })),
      onBeforeSaveUnload: vi.fn((cb) => {
        unloadCallback = cb;
        return () => {
          unloadCallback = null;
        };
      }),
    });
    setTestElectronApi(api);

    const user = userEvent.setup();
    render(<App />);

    await waitFor(() => {
      expect(screen.getByTestId('track-row-t1')).toBeDefined();
      expect(screen.getByTestId('track-row-t2')).toBeDefined();
    });

    // Status filter tabs narrow list cleanly.
    await user.click(screen.getByRole('tab', { name: 'Missing' }));
    expect(screen.queryByTestId('track-row-t1')).toBeNull();
    expect(screen.getByTestId('track-row-t2')).toBeDefined();

    await user.click(screen.getByRole('tab', { name: 'All' }));
    expect(screen.getByTestId('track-row-t1')).toBeDefined();

    // Multi-select checkboxes update badge counter cleanly.
    await user.click(screen.getByRole('button', { name: 'Toggle Multi-Select' }));
    await user.click(screen.getByRole('checkbox', { name: /Select Starlight/i }));
    expect(screen.getByTestId('batch-badge-count').textContent).toBe('1');

    // Switch ActivityRail workspaces.
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    expect(screen.getByTestId('workspace-settings')).toBeDefined();
    await user.click(screen.getByRole('button', { name: 'Studio' }));
    expect(screen.getByTestId('studio-panel-stage')).toBeDefined();

    // Switch Studio mode & Command Palette shortcut.
    await user.click(screen.getByRole('tab', { name: 'Timeline' }));
    expect(screen.getByTestId('studio-panel-timeline')).toBeDefined();

    await user.keyboard('{Control>}k{/Control}');
    expect(screen.getByRole('dialog', { name: 'Command Palette' })).toBeDefined();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog', { name: 'Command Palette' })).toBeNull();

    // Theme cycling updates settings & document theme attribute.
    await user.click(screen.getByRole('button', { name: /Theme: dark/i }));
    await waitFor(() => {
      expect(api.updateSettings).toHaveBeenCalledWith({ theme: 'light' });
      expect(document.documentElement.dataset['theme']).toBe('light');
    });

    // Clicking transport play loads the selected track URL and triggers HTMLAudioElement.play().
    await user.click(screen.getByTestId('transport-play-toggle'));
    await waitFor(() => {
      expect(api.getTrackMediaUrl).toHaveBeenCalledWith('t1');
      expect(HTMLMediaElement.prototype.play).toHaveBeenCalled();
    });

    // Audio unload handshake acknowledges cleanly.
    expect(unloadCallback).not.toBeNull();
    unloadCallback!(tWord.filePath);
    await waitFor(() => {
      expect(api.ackSaveUnload).toHaveBeenCalledWith(tWord.filePath);
    });
  });

  it('returns to Studio on track click while preserving the last Studio view', async () => {
    const track = makeTrack('t1', 'Starlight', 'word');
    setTestElectronApi(
      createMockElectronApi({
        getLibraryState: vi.fn(async () => ({
          folders: ['C:\\Music'],
          tracks: [track],
          settings: makeRendererDefaultSettings(),
          drafts: {},
        })),
      }),
    );
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId('track-row-t1');

    await user.click(screen.getByRole('tab', { name: 'Timeline' }));
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    await user.click(screen.getByTestId('track-row-t1'));

    expect(uiStore.getState().activityTab).toBe('studio');
    expect(uiStore.getState().studioMode).toBe('timeline');
    expect(screen.getByTestId('studio-panel-timeline')).toBeDefined();
  });
});
