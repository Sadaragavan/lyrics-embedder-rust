import { useState } from 'react';
import {
  AlertTriangle,
  Check,
  Download,
  FileUp,
  Redo2,
  RotateCcw,
  Save,
  Sparkles,
  Tag,
  Undo2,
  Wand2,
} from 'lucide-react';
import {
  buildAiTransformInputLines,
  extractLineRoles,
  getAvailableExportFormats,
  normalizeLyrics,
  parseLyrics,
} from '../../../../shared/lyrics';
import type { SaveMode, TrackInfo } from '../../../../shared/types';
import { draftAutosaver } from '../../services/draftAutosaver';
import { getElectronApi } from '../../services/electronBridge';
import { useStore } from '../../stores/createStore';
import {
  editorStore,
  normalizeTrackSession,
  redoTrackEdit,
  revertTrackDraft,
  saveTrackLyricsSession,
  undoTrackEdit,
  updateTrackLyrics,
  useTrackEditorSession,
} from '../../stores/editorStore';
import { upsertLibraryTrack } from '../../stores/libraryStore';
import {
  addToast,
  setActiveDrawer,
  setStudioMode,
  uiStore,
  type StudioViewMode,
} from '../../stores/uiStore';

const STUDIO_MODES: ReadonlyArray<{ id: StudioViewMode; label: string }> = [
  { id: 'stage', label: 'Stage' },
  { id: 'timeline', label: 'Timeline' },
  { id: 'source', label: 'Source' },
  { id: 'discover', label: 'Discover' },
];

export interface TrackHeaderProps {
  track: TrackInfo;
}

/** Studio header displaying track metadata, mode switcher, save/export actions, undo/redo, and role alert resolution. */
export function TrackHeader({ track }: TrackHeaderProps) {
  const settings = useStore(uiStore, (s) => s.settings);
  const activeDrawer = useStore(uiStore, (s) => s.activeDrawer);
  const studioMode = useStore(uiStore, (s) => s.studioMode);
  const session = useTrackEditorSession(track);
  const isSaving = useStore(editorStore, (s) => s.savingTrackId === track.id);

  const [saveMenuOpen, setSaveMenuOpen] = useState(false);
  const [exportMenuOpen, setExportMenuOpen] = useState(false);

  const exportFormats = getAvailableExportFormats(session.document);
  const effectiveDefaultMode: SaveMode = track.format === 'wav' ? 'sidecar' : settings.saveMode;
  const displayTitle = track.metadata.title || track.fileName;

  const hasRoleAlert =
    track.layerRoleStatus !== undefined &&
    track.layerRoleStatus !== 'ok' &&
    session.document.lines.some((l) => l.texts.length > 1);

  const handleSave = async (mode: SaveMode): Promise<void> => {
    setSaveMenuOpen(false);
    draftAutosaver.cancelTrack(track.id);
    await saveTrackLyricsSession(track, mode);
  };

  const handleImportLrc = async (): Promise<void> => {
    try {
      const res = await getElectronApi().importLrcDialog();
      if (res.canceled || !res.rawText) return;
      const parsed = parseLyrics(res.rawText);
      const norm = normalizeLyrics(parsed, { keepWordTimestamps: settings.keepWordTimestamps });
      updateTrackLyrics(track, res.rawText, {
        lineRoles: extractLineRoles(norm),
        pushHistory: true,
      });
      draftAutosaver.scheduleTrackSave(track.id);
      addToast('success', 'Imported lyrics', res.filePath?.split(/[\\/]/).pop());
    } catch (err) {
      addToast('error', 'Import failed', err instanceof Error ? err.message : String(err));
    }
  };

  const handleExport = async (format: (typeof exportFormats)[number]): Promise<void> => {
    setExportMenuOpen(false);
    try {
      const res = await getElectronApi().exportLyrics({
        rawLyrics: session.rawText,
        format,
        artist: track.metadata.artist,
        title: displayTitle,
        durationMs:
          track.metadata.durationSec > 0 ? Math.round(track.metadata.durationSec * 1000) : null,
      });
      if (!res.canceled) {
        addToast('success', `Exported .${format}`, res.filePath?.split(/[\\/]/).pop());
      }
    } catch (err) {
      addToast('error', 'Export failed', err instanceof Error ? err.message : String(err));
    }
  };

  const handleConfirmCurrentRoles = async (): Promise<void> => {
    try {
      const updated = await getElectronApi().confirmLayerRoles({
        trackId: track.id,
        rawLyrics: session.rawText,
        lineRoles: session.lineRoles,
      });
      upsertLibraryTrack(updated);
      addToast('success', 'Layer roles confirmed');
    } catch (err) {
      addToast('error', 'Failed confirming roles', err instanceof Error ? err.message : String(err));
    }
  };

  const aiReadyLines = buildAiTransformInputLines(session.document);

  return (
    <div
      className="flex flex-col border-b border-[var(--border-subtle)] bg-[var(--bg-surface)]"
      data-testid="track-header"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5">
        {/* Track Info */}
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <h1 className="truncate text-sm font-semibold text-[var(--text-primary)]">
              {displayTitle}
            </h1>
            <span className="rounded bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[10px] font-mono uppercase text-[var(--text-muted)]">
              {track.format}
            </span>
            {session.dirty && (
              <span className="rounded-full bg-[var(--status-warn-soft)] px-2 py-0.5 text-[10px] font-medium text-[var(--status-warn)]">
                Modified
              </span>
            )}
          </div>
          <div className="mt-0.5 truncate text-xs text-[var(--text-secondary)]">
            {track.metadata.artist || 'Unknown artist'}
            {track.metadata.album ? ` · ${track.metadata.album}` : ''}
          </div>
        </div>

        {/* Mode Switcher */}
        <div
          role="tablist"
          aria-label="Studio workspace view"
          className="flex items-center gap-0.5 rounded-lg bg-[var(--bg-elevated)] p-0.5"
        >
          {STUDIO_MODES.map((mode) => {
            const active = studioMode === mode.id;
            return (
              <button
                key={mode.id}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => setStudioMode(mode.id)}
                className={`rounded-md px-2.5 py-1 text-xs font-medium transition ${
                  active
                    ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                    : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
                }`}
              >
                {mode.label}
              </button>
            );
          })}
        </div>

        {/* Editing & Save Actions */}
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => undoTrackEdit(track.id)}
            disabled={session.past.length === 0}
            title="Undo (Ctrl+Z)"
            aria-label="Undo"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-35"
          >
            <Undo2 className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            onClick={() => redoTrackEdit(track.id)}
            disabled={session.future.length === 0}
            title="Redo (Ctrl+Y)"
            aria-label="Redo"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-35"
          >
            <Redo2 className="h-3.5 w-3.5" aria-hidden="true" />
          </button>

          <button
            type="button"
            onClick={() => {
              normalizeTrackSession(track);
              draftAutosaver.scheduleTrackSave(track.id);
            }}
            title="Normalize timestamps and line order"
            aria-label="Normalize lyrics"
            className="flex h-7 items-center gap-1 rounded-md px-2 text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
          >
            <Wand2 className="h-3.5 w-3.5" aria-hidden="true" />
            <span className="hidden xl:inline">Normalize</span>
          </button>

          {session.dirty && (
            <button
              type="button"
              onClick={() => void revertTrackDraft(track)}
              title="Revert unsaved edits"
              aria-label="Revert draft"
              className="flex h-7 items-center gap-1 rounded-md px-2 text-xs text-[var(--status-warn)] hover:bg-[var(--status-warn-soft)]"
            >
              <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
              <span className="hidden xl:inline">Revert</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => void handleImportLrc()}
            title="Import .lrc file"
            aria-label="Import LRC"
            className="flex h-7 items-center gap-1 rounded-md px-2 text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
          >
            <FileUp className="h-3.5 w-3.5" aria-hidden="true" />
          </button>

          {/* Export dropdown */}
          <div className="relative">
            <button
              type="button"
              onClick={() => setExportMenuOpen((v) => !v)}
              disabled={exportFormats.length === 0}
              title="Export lyrics (.lrc, .txt, .srt, .vtt)"
              aria-label="Export lyrics"
              className="flex h-7 items-center gap-1 rounded-md px-2 text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-35"
            >
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            {exportMenuOpen && exportFormats.length > 0 && (
              <div className="absolute right-0 top-8 z-30 w-44 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] py-1 shadow-[var(--shadow-popover)]">
                {exportFormats.map((fmt) => (
                  <button
                    key={fmt}
                    type="button"
                    onClick={() => void handleExport(fmt)}
                    className="flex w-full items-center justify-between px-3 py-1.5 text-left text-xs text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                  >
                    <span>Export .{fmt}</span>
                  </button>
                ))}
              </div>
            )}
          </div>

          <button
            type="button"
            onClick={() => setActiveDrawer(activeDrawer === 'ai' ? 'none' : 'ai')}
            disabled={aiReadyLines.length === 0}
            title="AI Translate / Romanize Drawer"
            aria-label="AI Transform Drawer"
            className={`flex h-7 items-center gap-1 rounded-md px-2 text-xs transition ${
              activeDrawer === 'ai'
                ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]'
            } disabled:opacity-35`}
          >
            <Sparkles className="h-3.5 w-3.5" aria-hidden="true" />
            <span className="hidden lg:inline">AI</span>
          </button>

          <button
            type="button"
            onClick={() => setActiveDrawer(activeDrawer === 'tags' ? 'none' : 'tags')}
            title="Tag & Metadata Inspector"
            aria-label="Tag Inspector Drawer"
            className={`flex h-7 items-center gap-1 rounded-md px-2 text-xs transition ${
              activeDrawer === 'tags'
                ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]'
            }`}
          >
            <Tag className="h-3.5 w-3.5" aria-hidden="true" />
          </button>

          {/* Primary Save Button with Mode Chooser */}
          <div className="relative flex items-center">
            <button
              type="button"
              disabled={isSaving || (track.isReadOnly && effectiveDefaultMode !== 'sidecar')}
              onClick={() => void handleSave(effectiveDefaultMode)}
              data-testid="save-track-button"
              className="flex h-7 items-center gap-1.5 rounded-l-md bg-[var(--accent)] px-2.5 text-xs font-semibold text-[var(--text-inverse)] transition hover:bg-[var(--accent-hover)] disabled:opacity-45"
            >
              <Save className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{isSaving ? 'Saving...' : 'Save'}</span>
            </button>
            <button
              type="button"
              onClick={() => setSaveMenuOpen((v) => !v)}
              aria-label="Choose save target mode"
              className="flex h-7 items-center rounded-r-md border-l border-[var(--border-subtle)] bg-[var(--accent)] px-1.5 text-[10px] font-bold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
            >
              ▾
            </button>
            {saveMenuOpen && (
              <div className="absolute right-0 top-8 z-30 w-44 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] py-1 shadow-[var(--shadow-popover)]">
                {(['embedded', 'sidecar', 'both'] as const).map((mode) => {
                  const disabled = mode !== 'sidecar' && track.format === 'wav';
                  return (
                    <button
                      key={mode}
                      type="button"
                      disabled={disabled}
                      onClick={() => void handleSave(mode)}
                      className="flex w-full items-center justify-between px-3 py-1.5 text-left text-xs text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40"
                    >
                      <span className="capitalize">Save ({mode})</span>
                      {effectiveDefaultMode === mode && (
                        <Check className="h-3 w-3 text-[var(--accent)]" aria-hidden="true" />
                      )}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      </div>

      {/* Ambiguous / Changed Role Banner */}
      {hasRoleAlert && (
        <div
          role="region"
          aria-label="Layer Role Confirmation"
          className="flex items-center justify-between gap-3 border-t border-[var(--border-subtle)] bg-[var(--status-warn-soft)] px-4 py-1.5 text-xs text-[var(--status-warn)]"
        >
          <div className="flex items-center gap-2 min-w-0">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span className="truncate">
              Layer roles ({track.layerRoleStatus}) need confirmation for this multi-layer track.
            </span>
          </div>
          <button
            type="button"
            onClick={() => void handleConfirmCurrentRoles()}
            className="shrink-0 rounded bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
          >
            Confirm current roles
          </button>
        </div>
      )}
    </div>
  );
}
