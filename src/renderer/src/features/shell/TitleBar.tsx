import { useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Command, Minus, Music2, Sparkles, Square, X } from 'lucide-react';
import { useStore } from '../../stores/createStore';
import { editorStore } from '../../stores/editorStore';
import { getSelectedTrack, libraryStore } from '../../stores/libraryStore';
import { setCommandPaletteOpen } from '../../stores/uiStore';

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** Frameless graphite title bar with Tauri drag region and window caption controls. */
export function TitleBar() {
  const lib = useStore(libraryStore);
  const selectedTrack = getSelectedTrack(lib);
  const session = useStore(editorStore, (s) =>
    selectedTrack ? s.sessionsByTrackId[selectedTrack.id] : undefined,
  );
  const [maximized, setMaximized] = useState(false);

  const handleMinimize = (): void => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow().minimize();
  };

  const handleToggleMaximize = (): void => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    void win.toggleMaximize().then(() =>
      win.isMaximized().then((m) => setMaximized(m)),
    );
  };

  const handleClose = (): void => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow().close();
  };

  return (
    <header
      data-tauri-drag-region
      className="app-drag-region flex h-9 shrink-0 items-center justify-between border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] pl-3 pr-2 select-none"
      data-testid="title-bar"
    >
      <div data-tauri-drag-region className="flex items-center gap-2.5 min-w-0">
        <span className="inline-flex h-5 w-5 shrink-0 items-center justify-center rounded bg-[var(--accent-soft)] text-[var(--accent)]">
          <Music2 className="h-3.5 w-3.5" aria-hidden="true" />
        </span>
        <span className="text-xs font-semibold tracking-wide text-[var(--text-primary)] whitespace-nowrap">
          Lyrics Embedder 4
        </span>

        {selectedTrack && (
          <div className="hidden sm:flex items-center gap-2 pl-2 text-xs text-[var(--text-secondary)] truncate">
            <span className="text-[var(--border-strong)]">/</span>
            <span className="truncate font-medium text-[var(--text-primary)]">
              {selectedTrack.metadata.title || selectedTrack.fileName}
            </span>
            {selectedTrack.metadata.artist && (
              <span className="truncate text-[var(--text-muted)]">
                — {selectedTrack.metadata.artist}
              </span>
            )}
            {session?.dirty && (
              <span
                className="inline-flex items-center gap-1 rounded-full bg-[var(--status-warn-soft)] px-2 py-0.5 text-[10px] font-medium text-[var(--status-warn)]"
                data-testid="unsaved-pill"
              >
                <Sparkles className="h-2.5 w-2.5" aria-hidden="true" />
                Unsaved
              </span>
            )}
          </div>
        )}
      </div>

      <div className="app-no-drag flex items-center gap-2">
        <button
          type="button"
          onClick={() => setCommandPaletteOpen(true)}
          className="flex items-center gap-2 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-secondary)] transition hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--border-focus)]"
          title="Open Command Palette (Ctrl/⌘+K)"
        >
          <Command className="h-3 w-3 text-[var(--accent)]" aria-hidden="true" />
          <span className="hidden md:inline">Commands</span>
          <kbd className="rounded bg-[var(--bg-input)] px-1.5 py-0.2 text-[10px] font-mono text-[var(--text-muted)]">
            Ctrl/⌘ K
          </kbd>
        </button>

        <div className="flex items-center gap-0.5 pl-1">
          <button
            type="button"
            onClick={handleMinimize}
            aria-label="Minimize window"
            className="flex h-7 w-7 items-center justify-center rounded text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
          >
            <Minus className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            onClick={handleToggleMaximize}
            aria-label={maximized ? 'Restore window' : 'Maximize window'}
            className="flex h-7 w-7 items-center justify-center rounded text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
          >
            <Square className="h-3 w-3" aria-hidden="true" />
          </button>
          <button
            type="button"
            onClick={handleClose}
            aria-label="Close window"
            className="flex h-7 w-7 items-center justify-center rounded text-[var(--text-secondary)] hover:bg-[var(--status-error-soft)] hover:text-[var(--status-error)]"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>
    </header>
  );
}
