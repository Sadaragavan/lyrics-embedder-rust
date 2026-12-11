import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  ArrowDown,
  ArrowUp,
  CheckCircle2,
  GitMerge,
  Redo2,
  Trash2,
  Undo2,
  Wand2,
  X,
} from 'lucide-react';
import {
  alignIncoming,
  applyAllCrossings,
  buildAlignedDocument,
  clearRow,
  DEFAULT_ALIGN_TOLERANCE_MS,
  findCrossings,
  getIncomingLines,
  getPrimaryLines,
  mergeNextIntoRow,
  moveLeadingToPrev,
  moveTrailingToNext,
  setRowText,
  shiftAllRows,
  summarizeRows,
  type AlignRow,
} from '../../../../shared/alignment';
import {
  extractLineRoles,
  formatTimestampBody,
  parseLyrics,
  serializeLyrics,
} from '../../../../shared/lyrics';
import type { TrackInfo } from '../../../../shared/types';
import { draftAutosaver } from '../../services/draftAutosaver';
import { useStore } from '../../stores/createStore';
import {
  closeAlignmentWorkbench,
  editorStore,
  updateTrackLyrics,
  useTrackEditorSession,
} from '../../stores/editorStore';
import { addToast, setStudioMode, uiStore } from '../../stores/uiStore';

const TOLERANCE_OPTIONS = [150, 300, 500, 800] as const;

interface WorkbenchRowInputProps {
  value: string;
  rowIndex: number;
  onCommit: (text: string) => void;
}

function WorkbenchRowInput({ value, rowIndex, onCommit }: WorkbenchRowInputProps) {
  const [focused, setFocused] = useState(false);
  const [localVal, setLocalVal] = useState(value);

  return (
    <input
      type="text"
      value={focused ? localVal : value}
      aria-label={`Aligned row ${rowIndex + 1}`}
      onFocus={() => {
        setFocused(true);
        setLocalVal(value);
      }}
      onBlur={() => setFocused(false)}
      onChange={(e) => {
        setLocalVal(e.target.value);
        onCommit(e.target.value);
      }}
      className="min-w-0 flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2 py-1 text-xs text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
    />
  );
}

export interface AlignmentWorkbenchProps {
  track: TrackInfo;
}

/**
 * Interactive Alignment Workbench modal implementing ported DP alignment (300ms default tolerance,
 * 150ms trail / 500ms lead / median-lag crossings), scoped Ctrl+Z/Ctrl+Y undo history,
 * "Looks right, apply" on perfect matches, and single undoable apply step into editorStore.
 */
export function AlignmentWorkbench({ track }: AlignmentWorkbenchProps) {
  const workbench = useStore(editorStore, (s) => s.workbench);
  const keepWord = useStore(uiStore, (s) => s.settings.keepWordTimestamps);
  const session = useTrackEditorSession(track);

  const primaryLines = useMemo(() => getPrimaryLines(session.document), [session.document]);
  const incomingLines = useMemo(
    () => (workbench ? getIncomingLines(parseLyrics(workbench.incomingRaw)) : []),
    [workbench],
  );

  const [toleranceMs, setToleranceMs] = useState<number>(DEFAULT_ALIGN_TOLERANCE_MS);
  const [rowsHistory, setRowsHistory] = useState<{
    past: AlignRow[][];
    present: AlignRow[];
    future: AlignRow[][];
  }>(() => ({
    past: [],
    present: alignIncoming(primaryLines, incomingLines, {
      toleranceMs: DEFAULT_ALIGN_TOLERANCE_MS,
    }),
    future: [],
  }));

  // Reset local alignment rows whenever a fresh workbench session or tolerance opens.
  useEffect(() => {
    const initial = alignIncoming(primaryLines, incomingLines, { toleranceMs });
    setRowsHistory({ past: [], present: initial, future: [] });
  }, [primaryLines, incomingLines, toleranceMs, workbench]);

  const commitRows = useCallback((nextRows: AlignRow[]) => {
    setRowsHistory((prev) => ({
      past: [...prev.past.slice(-39), prev.present],
      present: nextRows,
      future: [],
    }));
  }, []);

  const undoLocal = useCallback(() => {
    setRowsHistory((prev) => {
      if (prev.past.length === 0) return prev;
      const previous = prev.past[prev.past.length - 1]!;
      return {
        past: prev.past.slice(0, -1),
        present: previous,
        future: [prev.present, ...prev.future.slice(0, 39)],
      };
    });
  }, []);

  const redoLocal = useCallback(() => {
    setRowsHistory((prev) => {
      if (prev.future.length === 0) return prev;
      const next = prev.future[0]!;
      return {
        past: [...prev.past.slice(-39), prev.present],
        present: next,
        future: prev.future.slice(1),
      };
    });
  }, []);

  // Scoped Ctrl+Z / Ctrl+Y while Workbench is open.
  useEffect(() => {
    if (!workbench) return;
    const onKeyDown = (e: KeyboardEvent): void => {
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      if (mod && key === 'z' && !e.shiftKey) {
        e.preventDefault();
        e.stopPropagation();
        undoLocal();
      } else if (mod && ((key === 'z' && e.shiftKey) || key === 'y')) {
        e.preventDefault();
        e.stopPropagation();
        redoLocal();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        closeAlignmentWorkbench();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [workbench, undoLocal, redoLocal]);

  if (!workbench || workbench.trackId !== track.id) {
    return null;
  }

  const rows = rowsHistory.present;
  const crossings = findCrossings(rows);
  const summary = summarizeRows(rows);

  const handleApply = (): void => {
    const mergedDoc = buildAlignedDocument(session.document, rows, workbench.targetRole);
    const serialized = serializeLyrics(mergedDoc, { keepWordTimestamps: keepWord });
    const nextRoles = extractLineRoles(mergedDoc);

    // Commit strictly as ONE undoable step into main editorStore history.
    updateTrackLyrics(track, serialized, {
      lineRoles: nextRoles,
      pushHistory: true,
    });
    draftAutosaver.scheduleTrackSave(track.id);
    closeAlignmentWorkbench();
    setStudioMode('timeline');
    addToast('success', `Applied ${workbench.targetRole} layer`, workbench.incomingLabel);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Alignment Workbench"
      data-testid="alignment-workbench"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[var(--bg-overlay)] p-4"
    >
      <div className="flex h-[85vh] w-full max-w-5xl flex-col overflow-hidden rounded-xl border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-[var(--shadow-modal)]">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-5 py-3">
          <div>
            <h2 className="text-sm font-semibold text-[var(--text-primary)]">
              Alignment Workbench · {workbench.targetRole}
            </h2>
            <p className="text-xs text-[var(--text-secondary)]">
              Source: {workbench.incomingLabel} · Matched {summary.matched}/{summary.total}, Drifting{' '}
              {summary.drifting}, Crossings {summary.crossings}
            </p>
          </div>
          <button
            type="button"
            onClick={closeAlignmentWorkbench}
            aria-label="Close Alignment Workbench"
            className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        {/* Controls Strip */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-elevated)] px-5 py-2 text-xs">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[var(--text-secondary)]">Tolerance:</span>
            {TOLERANCE_OPTIONS.map((tol) => (
              <button
                key={tol}
                type="button"
                onClick={() => setToleranceMs(tol)}
                className={`rounded px-2 py-0.5 font-mono text-[11px] ${
                  toleranceMs === tol
                    ? 'bg-[var(--accent-soft)] text-[var(--accent)] font-semibold'
                    : 'bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
                }`}
              >
                {tol}ms
              </button>
            ))}

            <span className="ml-2 text-[var(--border-strong)]">|</span>
            <button
              type="button"
              onClick={() => commitRows(shiftAllRows(rows, -150))}
              className="rounded bg-[var(--bg-surface)] px-2 py-0.5 font-mono text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              -150ms
            </button>
            <button
              type="button"
              onClick={() => commitRows(shiftAllRows(rows, 150))}
              className="rounded bg-[var(--bg-surface)] px-2 py-0.5 font-mono text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              +150ms
            </button>
          </div>

          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={undoLocal}
              disabled={rowsHistory.past.length === 0}
              aria-label="Workbench Undo"
              className="flex h-7 w-7 items-center justify-center rounded bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] disabled:opacity-35"
            >
              <Undo2 className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={redoLocal}
              disabled={rowsHistory.future.length === 0}
              aria-label="Workbench Redo"
              className="flex h-7 w-7 items-center justify-center rounded bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] disabled:opacity-35"
            >
              <Redo2 className="h-3.5 w-3.5" aria-hidden="true" />
            </button>

            {crossings.length > 0 && (
              <button
                type="button"
                onClick={() => commitRows(applyAllCrossings(rows))}
                className="inline-flex items-center gap-1 rounded bg-[var(--status-warn-soft)] px-2.5 py-1 text-xs font-semibold text-[var(--status-warn)]"
              >
                <Wand2 className="h-3.5 w-3.5" aria-hidden="true" />
                <span>Fix Crossings ({crossings.length})</span>
              </button>
            )}
          </div>
        </div>

        {/* Rows Table */}
        <div className="flex-1 overflow-y-auto p-4 space-y-2">
          {rows.map((row, rowIndex) => {
            const plainTokens = row.tokens.map((t) => t.text).join(' ');
            const hasPrev = rowIndex > 0 && row.tokens.length > 0;
            const hasNext = rowIndex < rows.length - 1 && row.tokens.length > 0;

            return (
              <div
                key={row.docIndex}
                data-testid={`workbench-row-${rowIndex}`}
                className="grid grid-cols-12 items-center gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] px-3 py-2 text-xs"
              >
                <div className="col-span-5 min-w-0">
                  <div className="font-mono text-[10px] text-[var(--accent)]">
                    {formatTimestampBody(row.primaryTimeMs)}
                  </div>
                  <div className="truncate font-medium text-[var(--text-primary)]">
                    {row.primaryText || '♪'}
                  </div>
                </div>

                <div className="col-span-2 text-center">
                  <span
                    className={`rounded px-1.5 py-0.5 text-[10px] font-mono ${
                      row.status === 'match'
                        ? 'bg-[var(--status-ok-soft)] text-[var(--status-ok)]'
                        : row.status === 'empty'
                          ? 'bg-[var(--badge-empty-bg)] text-[var(--badge-empty)]'
                          : 'bg-[var(--status-warn-soft)] text-[var(--status-warn)]'
                    }`}
                  >
                    {row.status}
                    {row.deltaMs !== null ? ` (${row.deltaMs >= 0 ? '+' : ''}${row.deltaMs}ms)` : ''}
                  </span>
                </div>

                <div className="col-span-5 flex items-center gap-1.5">
                  <WorkbenchRowInput
                    value={plainTokens}
                    rowIndex={rowIndex}
                    onCommit={(val) => commitRows(setRowText(rows, rowIndex, val))}
                  />

                  <button
                    type="button"
                    disabled={!hasPrev}
                    onClick={() => commitRows(moveLeadingToPrev(rows, rowIndex, 1))}
                    title="Move first word to previous row"
                    aria-label={`Move word up row ${rowIndex + 1}`}
                    className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-30"
                  >
                    <ArrowUp className="h-3 w-3" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    disabled={!hasNext}
                    onClick={() => commitRows(moveTrailingToNext(rows, rowIndex, 1))}
                    title="Move last word to next row"
                    aria-label={`Move word down row ${rowIndex + 1}`}
                    className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-30"
                  >
                    <ArrowDown className="h-3 w-3" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    disabled={rowIndex >= rows.length - 1}
                    onClick={() => commitRows(mergeNextIntoRow(rows, rowIndex))}
                    title="Pull next row up into this row"
                    aria-label={`Merge next into row ${rowIndex + 1}`}
                    className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-30"
                  >
                    <GitMerge className="h-3 w-3" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    disabled={row.tokens.length === 0}
                    onClick={() => commitRows(clearRow(rows, rowIndex))}
                    title="Clear row"
                    aria-label={`Clear row ${rowIndex + 1}`}
                    className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--status-error-soft)] hover:text-[var(--status-error)] disabled:opacity-30"
                  >
                    <Trash2 className="h-3 w-3" aria-hidden="true" />
                  </button>
                </div>
              </div>
            );
          })}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] px-5 py-3">
          <div className="flex items-center gap-2 text-xs">
            {summary.perfect ? (
              <span className="inline-flex items-center gap-1.5 text-[var(--status-ok)] font-medium">
                <CheckCircle2 className="h-4 w-4" aria-hidden="true" />
                Every line aligns cleanly within tolerance.
              </span>
            ) : (
              <span className="text-[var(--text-secondary)]">
                Review offsets or move split words before applying.
              </span>
            )}
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={closeAlignmentWorkbench}
              className="rounded-md border border-[var(--border-strong)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={handleApply}
              data-testid="workbench-apply-button"
              className="rounded-md bg-[var(--accent)] px-4 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
            >
              {summary.perfect ? 'Looks right, apply' : 'Apply aligned layer'}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
