import { useEffect } from 'react';
import { audioEngine } from './services/audioEngine';
import { getElectronApi } from './services/electronBridge';
import { handleGlobalKeyDown } from './services/shortcutManager';
import {
  hydrateEditorDrafts,
  normalizeTrackSession,
  redoTrackEdit,
  revertTrackDraft,
  saveTrackLyricsSession,
  undoTrackEdit,
} from './stores/editorStore';
import {
  addFolderViaDialog,
  bootstrapRendererState,
  getSelectedTrack,
  libraryStore,
} from './stores/libraryStore';
import {
  applyDocumentTheme,
  setActivityTab,
  setCommandPaletteOpen,
  setLayerWarning,
  setStudioMode,
  toggleBatchCheckboxes,
  uiStore,
} from './stores/uiStore';
import { AppShell } from './features/shell/AppShell';

export function App() {
  useEffect(() => {
    applyDocumentTheme(uiStore.getState().settings.theme);
    audioEngine.ensureInitialized();

    let active = true;
    void (async () => {
      try {
        const { drafts, draftRoles } = await bootstrapRendererState();
        if (!active) return;
        hydrateEditorDrafts(drafts, libraryStore.getState().tracks, draftRoles);
      } catch {
        // Initial load errors stay graceful during early mount or isolated tests.
      }
    })();

    const onKeyDown = (e: KeyboardEvent): void => handleGlobalKeyDown(e);
    window.addEventListener('keydown', onKeyDown);

    let unsubMenu: (() => void) | null = null;
    let unsubWarning: (() => void) | null = null;
    try {
      const api = getElectronApi();
      unsubMenu = api.onMenuAction((action) => {
        const track = getSelectedTrack();
        if (action === 'add-folder') void addFolderViaDialog();
        else if (action === 'save-track' && track) void saveTrackLyricsSession(track);
        else if (action === 'normalize' && track) normalizeTrackSession(track);
        else if (action === 'revert' && track) void revertTrackDraft(track);
        else if (action === 'open-settings') setActivityTab('settings');
        else if (action === 'mode-stage') setStudioMode('stage');
        else if (action === 'mode-timeline') setStudioMode('timeline');
        else if (action === 'mode-source') setStudioMode('source');
        else if (action === 'mode-discover') setStudioMode('discover');
        else if (action === 'toggle-checkboxes') toggleBatchCheckboxes();
        else if (action === 'command-palette') setCommandPaletteOpen(true);
        else if (action === 'play-pause') void audioEngine.togglePlay(track);
        else if (action === 'seek-back') audioEngine.skipMs(-5000);
        else if (action === 'seek-forward') audioEngine.skipMs(5000);
        else if (action === 'undo' && track) undoTrackEdit(track.id);
        else if (action === 'redo' && track) redoTrackEdit(track.id);
      });
      unsubWarning = api.onLayerRecordsWarning((payload) => setLayerWarning(payload));
    } catch {
      // Preload unavailable in test harness until mocked.
    }

    return () => {
      active = false;
      window.removeEventListener('keydown', onKeyDown);
      unsubMenu?.();
      unsubWarning?.();
    };
  }, []);

  return <AppShell />;
}
