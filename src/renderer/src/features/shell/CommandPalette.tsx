import { useMemo, useState } from 'react';
import { Command, Search } from 'lucide-react';
import { audioEngine } from '../../services/audioEngine';
import { useStore } from '../../stores/createStore';
import {
  normalizeTrackSession,
  saveTrackLyricsSession,
} from '../../stores/editorStore';
import {
  addFolderViaDialog,
  getSelectedTrack,
  libraryStore,
  rescanLibrary,
  selectTrack,
} from '../../stores/libraryStore';
import {
  setActivityTab,
  setCommandPaletteOpen,
  setStudioMode,
  uiStore,
} from '../../stores/uiStore';

interface PaletteAction {
  id: string;
  label: string;
  category: string;
  run: () => void;
}

/** Keyboard-driven Ctrl+K command palette for navigation, track jump, and editing commands. */
export function CommandPalette() {
  const open = useStore(uiStore, (s) => s.commandPaletteOpen);
  const lib = useStore(libraryStore);
  const selectedTrack = getSelectedTrack(lib);
  const [query, setQuery] = useState('');

  const actions = useMemo<PaletteAction[]>(() => {
    const base: PaletteAction[] = [
      { id: 'add-folder', label: 'Add Music Folder...', category: 'Library', run: () => void addFolderViaDialog() },
      { id: 'rescan', label: 'Rescan Library', category: 'Library', run: () => void rescanLibrary(false) },
      { id: 'tab-studio', label: 'Go to Studio', category: 'View', run: () => setActivityTab('studio') },
      { id: 'tab-batch', label: 'Go to Batch Operations', category: 'View', run: () => setActivityTab('batch') },
      { id: 'tab-removed', label: 'Go to Removed Lyrics', category: 'View', run: () => setActivityTab('removed') },
      { id: 'tab-settings', label: 'Open Settings', category: 'View', run: () => setActivityTab('settings') },
      { id: 'mode-stage', label: 'Studio: Stage View', category: 'Studio', run: () => setStudioMode('stage') },
      { id: 'mode-timeline', label: 'Studio: Timeline Grid', category: 'Studio', run: () => setStudioMode('timeline') },
      { id: 'mode-source', label: 'Studio: Source LRC Editor', category: 'Studio', run: () => setStudioMode('source') },
      { id: 'mode-discover', label: 'Studio: Discover Lyrics', category: 'Studio', run: () => setStudioMode('discover') },
    ];

    if (selectedTrack) {
      base.unshift(
        {
          id: 'save-track',
          label: `Save Track: ${selectedTrack.metadata.title || selectedTrack.fileName}`,
          category: 'Editor',
          run: () => void saveTrackLyricsSession(selectedTrack),
        },
        {
          id: 'normalize-track',
          label: 'Normalize & Sort Lyric Timestamps',
          category: 'Editor',
          run: () => normalizeTrackSession(selectedTrack),
        },
      );
    }

    for (const track of lib.tracks.slice(0, 60)) {
      base.push({
        id: `track:${track.id}`,
        label: `${track.metadata.title || track.fileName} — ${track.metadata.artist || 'Unknown'}`,
        category: 'Track',
        run: () => {
          selectTrack(track.id);
          setActivityTab('studio');
          void audioEngine.loadTrack(track, false);
        },
      });
    }

    const q = query.trim().toLowerCase();
    if (!q) return base.slice(0, 12);
    return base
      .filter((a) => `${a.category} ${a.label}`.toLowerCase().includes(q))
      .slice(0, 14);
  }, [lib.tracks, query, selectedTrack]);

  if (!open) {
    return null;
  }

  const execute = (action: PaletteAction): void => {
    setCommandPaletteOpen(false);
    setQuery('');
    action.run();
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Command Palette"
      className="fixed inset-0 z-50 flex items-start justify-center bg-[var(--bg-overlay)] pt-20"
      onClick={() => setCommandPaletteOpen(false)}
    >
      <div
        className="w-full max-w-lg overflow-hidden rounded-xl border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-[var(--shadow-modal)]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 border-b border-[var(--border-subtle)] px-3.5 py-2.5">
          <Search className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
          <input
            autoFocus
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && actions[0]) {
                e.preventDefault();
                execute(actions[0]);
              } else if (e.key === 'Escape') {
                e.preventDefault();
                setCommandPaletteOpen(false);
              }
            }}
            placeholder="Run a command or jump to track..."
            aria-label="Command search"
            className="flex-1 bg-transparent text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
          />
          <Command className="h-3.5 w-3.5 text-[var(--text-muted)]" aria-hidden="true" />
        </div>

        <div className="max-h-72 overflow-y-auto p-1.5">
          {actions.length === 0 ? (
            <div className="px-3 py-6 text-center text-xs text-[var(--text-muted)]">
              No matching commands or tracks.
            </div>
          ) : (
            actions.map((action) => (
              <button
                key={action.id}
                type="button"
                onClick={() => execute(action)}
                className="flex w-full items-center justify-between rounded-lg px-3 py-2 text-left text-xs text-[var(--text-primary)] transition hover:bg-[var(--bg-hover)]"
              >
                <span className="truncate font-medium">{action.label}</span>
                <span className="ml-3 shrink-0 rounded bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[10px] text-[var(--text-secondary)]">
                  {action.category}
                </span>
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
