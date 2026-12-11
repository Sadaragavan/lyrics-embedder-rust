import { getSelectedTrack } from '../stores/libraryStore';
import {
  redoTrackEdit,
  saveTrackLyricsSession,
  undoTrackEdit,
} from '../stores/editorStore';
import { setCommandPaletteOpen, uiStore } from '../stores/uiStore';
import { audioEngine } from './audioEngine';

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName;
  return (
    tag === 'INPUT' ||
    tag === 'TEXTAREA' ||
    tag === 'SELECT' ||
    target.isContentEditable
  );
}

/** Handles global workspace keyboard shortcuts without stealing text-input or scoped modal shortcuts. */
export function handleGlobalKeyDown(event: KeyboardEvent): void {
  const mod = event.ctrlKey || event.metaKey;
  const key = event.key.toLowerCase();
  const ui = uiStore.getState();

  if (mod && key === 'k') {
    event.preventDefault();
    setCommandPaletteOpen(!ui.commandPaletteOpen);
    return;
  }

  if (event.key === 'Escape' && ui.commandPaletteOpen) {
    event.preventDefault();
    setCommandPaletteOpen(false);
    return;
  }

  // Alignment Workbench manages its own scoped Undo/Redo when active.
  if (ui.activeDrawer === 'workbench') {
    return;
  }

  if (mod && key === 's' && !event.shiftKey) {
    const selected = getSelectedTrack();
    if (selected) {
      event.preventDefault();
      void saveTrackLyricsSession(selected);
    }
    return;
  }

  if (mod && !isEditableElement(event.target)) {
    const selected = getSelectedTrack();
    if (!selected) return;

    if (key === 'z' && !event.shiftKey) {
      if (undoTrackEdit(selected.id)) {
        event.preventDefault();
      }
      return;
    }
    if ((key === 'z' && event.shiftKey) || key === 'y') {
      if (redoTrackEdit(selected.id)) {
        event.preventDefault();
      }
      return;
    }
  }

  if (event.code === 'Space' && !isEditableElement(event.target) && !mod && !event.altKey) {
    event.preventDefault();
    void audioEngine.togglePlay(getSelectedTrack());
  }
}
