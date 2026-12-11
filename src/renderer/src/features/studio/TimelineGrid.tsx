import { useMemo, useState } from 'react';
import { ArrowLeftRight, Crosshair, Layers, Plus, Sparkles, Trash2 } from 'lucide-react';
import {
  attachLineRoles,
  CANONICAL_ROLE_ORDER,
  formatLrcTimestamp,
  getEffectiveLineRoles,
  reorderByRolePriority,
  serializeLyrics,
  shiftLyrics,
} from '../../../../shared/lyrics';
import type { LyricLayerRole, LyricLine, TrackInfo } from '../../../../shared/types';
import { audioEngine } from '../../services/audioEngine';
import { draftAutosaver } from '../../services/draftAutosaver';
import { useStore } from '../../stores/createStore';
import {
  openAlignmentWorkbench,
  updateTrackLyrics,
  useTrackEditorSession,
} from '../../stores/editorStore';
import { playerStore } from '../../stores/playerStore';
import { setActiveDrawer, uiStore } from '../../stores/uiStore';
import { TimelineRow } from './TimelineRow';

export interface TimelineGridProps {
  track: TrackInfo;
}

const ROLE_LABELS: Record<LyricLayerRole, string> = {
  primary: 'Primary Lyric',
  translation: 'Translation',
  romanization: 'Romanization',
  extra: 'Extra Layer',
};

function computeColumnLayout(
  lines: readonly LyricLine[],
  lineRoles: ReadonlyArray<readonly LyricLayerRole[]>,
  extraRequestedCols: readonly ('translation' | 'romanization')[],
): LyricLayerRole[] {
  const present = new Set<LyricLayerRole>(['primary']);
  for (let i = 0; i < lines.length; i += 1) {
    const roles = lineRoles[i] ?? getEffectiveLineRoles(lines[i]!);
    for (const r of roles) {
      present.add(r);
    }
  }
  for (const r of extraRequestedCols) {
    present.add(r);
  }
  return CANONICAL_ROLE_ORDER.filter((role) => present.has(role));
}

function buildColumnRawLrc(
  lines: readonly LyricLine[],
  lineRoles: ReadonlyArray<readonly LyricLayerRole[]>,
  targetRole: LyricLayerRole,
): string {
  const out: string[] = [];
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i]!;
    const roles = lineRoles[i] ?? getEffectiveLineRoles(line);
    const idx = roles.indexOf(targetRole);
    const text = idx >= 0 ? (line.texts[idx] ?? '').trim() : '';
    if (!text) continue;
    if (line.timeMs !== null) {
      out.push(`${formatLrcTimestamp(line.timeMs)}${text}`);
    } else {
      out.push(text);
    }
  }
  return out.join('\n');
}

/**
 * Multi-layer DAW-style timeline grid supporting row timing, + Translation / + Romanization columns,
 * Swap/Remove column actions, and column header "Align" trigger for the Alignment Workbench.
 */
function serializeRawLinesPreservingSpaces(lines: readonly LyricLine[]): string {
  const out: string[] = [];
  for (const line of lines) {
    if (line.timeMs === null) {
      for (const text of line.texts) {
        out.push(text);
      }
      continue;
    }
    const prefix = formatLrcTimestamp(line.timeMs);
    if (line.texts.length === 0) {
      out.push(prefix);
      continue;
    }
    for (const text of line.texts) {
      out.push(`${prefix}${text}`);
    }
  }
  return out.join('\n');
}

export function TimelineGrid({ track }: TimelineGridProps) {
  const session = useTrackEditorSession(track);
  const keepWords = useStore(uiStore, (s) => s.settings.keepWordTimestamps);
  const playerTrackId = useStore(playerStore, (s) => s.activeTrackId);
  const playerTimeMs = useStore(playerStore, (s) => s.currentTimeMs);

  const [openInspectorRow, setOpenInspectorRow] = useState<number | null>(null);
  const [addedEmptyCols, setAddedEmptyCols] = useState<Array<'translation' | 'romanization'>>([]);

  const currentTimeMs = playerTrackId === track.id ? playerTimeMs : 0;
  const lines = session.document.lines;
  const columnRoles = useMemo(
    () => computeColumnLayout(lines, session.lineRoles, addedEmptyCols),
    [lines, session.lineRoles, addedEmptyCols],
  );

  const commitLines = (
    nextLines: LyricLine[],
    nextRolesMatrix: LyricLayerRole[][],
  ): void => {
    const doc = attachLineRoles(
      {
        ...session.document,
        lines: nextLines,
      },
      nextRolesMatrix,
    );
    const serialized = serializeRawLinesPreservingSpaces(doc.lines);
    updateTrackLyrics(track, serialized, {
      lineRoles: nextRolesMatrix,
      pushHistory: true,
    });
    draftAutosaver.scheduleTrackSave(track.id);
  };

  const activeRowIndex = useMemo(() => {
    let idx = -1;
    for (let i = 0; i < lines.length; i += 1) {
      const t = lines[i]!.timeMs;
      if (t !== null && t <= currentTimeMs + 100) idx = i;
    }
    return idx;
  }, [lines, currentTimeMs]);

  const handleShiftAll = (deltaMs: number): void => {
    const shifted = shiftLyrics(session.document, deltaMs, { keepWordTimestamps: keepWords });
    const serialized = serializeLyrics(shifted, { keepWordTimestamps: keepWords });
    updateTrackLyrics(track, serialized, {
      lineRoles: shifted.lines.map((l) => getEffectiveLineRoles(l)),
      pushHistory: true,
    });
    draftAutosaver.scheduleTrackSave(track.id);
  };

  const handleAddColumn = (role: 'translation' | 'romanization'): void => {
    if (!addedEmptyCols.includes(role)) {
      setAddedEmptyCols((prev) => [...prev, role]);
    }
  };

  const handleRemoveColumn = (role: LyricLayerRole): void => {
    if (role === 'primary') return;
    setAddedEmptyCols((prev) => prev.filter((r) => r !== role));
    const nextLines: LyricLine[] = [];
    const nextMatrix: LyricLayerRole[][] = [];
    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i]!;
      const roles = session.lineRoles[i] ?? getEffectiveLineRoles(line);
      const keptTexts: string[] = [];
      const keptRoles: LyricLayerRole[] = [];
      for (let j = 0; j < line.texts.length; j += 1) {
        if (roles[j] !== role) {
          keptTexts.push(line.texts[j]!);
          keptRoles.push(roles[j] ?? 'extra');
        }
      }
      const ordered = reorderByRolePriority(
        keptTexts.length > 0 ? keptTexts : [''],
        keptRoles.length > 0 ? keptRoles : ['primary'],
      );
      nextLines.push({ timeMs: line.timeMs, texts: ordered.texts, roles: ordered.roles });
      nextMatrix.push(ordered.roles);
    }
    commitLines(nextLines, nextMatrix);
  };

  const handleSwapRoles = (roleA: LyricLayerRole): void => {
    const roleB: LyricLayerRole = roleA === 'translation' ? 'romanization' : 'translation';
    const nextLines: LyricLine[] = [];
    const nextMatrix: LyricLayerRole[][] = [];
    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i]!;
      const roles = session.lineRoles[i] ?? getEffectiveLineRoles(line);
      const swappedRoles = roles.map((r) =>
        r === roleA ? roleB : r === roleB ? roleA : r,
      );
      const ordered = reorderByRolePriority(line.texts, swappedRoles);
      nextLines.push({ timeMs: line.timeMs, texts: ordered.texts, roles: ordered.roles });
      nextMatrix.push(ordered.roles);
    }
    setAddedEmptyCols((prev) =>
      prev.map((c) => (c === roleA ? roleB : c === roleB ? roleA : c)) as Array<
        'translation' | 'romanization'
      >,
    );
    commitLines(nextLines, nextMatrix);
  };

  const handleOpenAlignForColumn = (role: 'translation' | 'romanization'): void => {
    const rawCol = buildColumnRawLrc(lines, session.lineRoles, role);
    openAlignmentWorkbench({
      trackId: track.id,
      targetRole: role,
      incomingRaw: rawCol,
      incomingLabel: role === 'translation' ? 'Translation Column' : 'Romanization Column',
      returnToDiscover: false,
    });
  };

  const updateRowCell = (rowIdx: number, targetRole: LyricLayerRole, nextText: string): void => {
    const line = lines[rowIdx]!;
    const roles = session.lineRoles[rowIdx] ?? getEffectiveLineRoles(line);
    const map = new Map<LyricLayerRole, string>();
    for (let j = 0; j < line.texts.length; j += 1) {
      map.set(roles[j] ?? 'extra', line.texts[j]!);
    }
    if (nextText.length > 0 || targetRole === 'primary') {
      map.set(targetRole, nextText);
    } else {
      map.delete(targetRole);
    }

    const nextTexts: string[] = [];
    const nextRoles: LyricLayerRole[] = [];
    for (const r of CANONICAL_ROLE_ORDER) {
      const val = map.get(r);
      if (val !== undefined) {
        nextTexts.push(val);
        nextRoles.push(r);
      }
    }

    const updatedLines = lines.map((l, i) =>
      i === rowIdx ? { timeMs: l.timeMs, texts: nextTexts, roles: nextRoles } : l,
    );
    const updatedMatrix = lines.map((l, i) =>
      i === rowIdx ? nextRoles : (session.lineRoles[i] ?? getEffectiveLineRoles(l)),
    );
    commitLines(updatedLines, updatedMatrix);
  };

  const updateRowTime = (rowIdx: number, nextTimeMs: number | null): void => {
    const updatedLines = lines.map((l, i) =>
      i === rowIdx ? { ...l, timeMs: nextTimeMs } : l,
    );
    const updatedMatrix = lines.map((l, i) => session.lineRoles[i] ?? getEffectiveLineRoles(l));
    commitLines(updatedLines, updatedMatrix);
  };

  const insertRowAfter = (rowIdx: number): void => {
    const baseTime =
      rowIdx >= 0 && lines[rowIdx]?.timeMs !== null
        ? lines[rowIdx]!.timeMs! + 1000
        : currentTimeMs;
    const newLine: LyricLine = { timeMs: Math.round(baseTime), texts: [''], roles: ['primary'] };
    const nextLines = [...lines.slice(0, rowIdx + 1), newLine, ...lines.slice(rowIdx + 1)];
    const nextMatrix = [
      ...session.lineRoles.slice(0, rowIdx + 1),
      ['primary'] as LyricLayerRole[],
      ...session.lineRoles.slice(rowIdx + 1),
    ];
    commitLines(nextLines, nextMatrix);
  };

  const deleteRowAt = (rowIdx: number): void => {
    const nextLines = lines.filter((_, i) => i !== rowIdx);
    const nextMatrix = session.lineRoles.filter((_, i) => i !== rowIdx);
    commitLines(nextLines, nextMatrix);
  };

  return (
    <section
      aria-label="Timeline Editor"
      data-testid="timeline-grid"
      className="flex h-full flex-col overflow-hidden bg-[var(--bg-app)]"
    >
      {/* Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-2">
        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={() => insertRowAfter(lines.length - 1)}
            className="inline-flex items-center gap-1 rounded-md bg-[var(--bg-elevated)] px-2.5 py-1 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
          >
            <Plus className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
            <span>Add Line</span>
          </button>

          {!columnRoles.includes('translation') && (
            <button
              type="button"
              onClick={() => handleAddColumn('translation')}
              className="inline-flex items-center gap-1 rounded-md bg-[var(--accent-soft)] px-2.5 py-1 text-xs font-medium text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)]"
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Translation</span>
            </button>
          )}

          {!columnRoles.includes('romanization') && (
            <button
              type="button"
              onClick={() => handleAddColumn('romanization')}
              className="inline-flex items-center gap-1 rounded-md bg-[var(--accent-soft)] px-2.5 py-1 text-xs font-medium text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)]"
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Romanization</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => setActiveDrawer('ai')}
            disabled={lines.length === 0}
            className="inline-flex items-center gap-1 rounded-md border border-[var(--border-subtle)] px-2.5 py-1 text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-40"
          >
            <Sparkles className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
            <span>AI Layer</span>
          </button>
        </div>

        <div className="flex items-center gap-1.5 text-xs">
          <span className="text-[var(--text-muted)]">Shift all:</span>
          <button
            type="button"
            onClick={() => handleShiftAll(-200)}
            disabled={lines.length === 0}
            className="rounded border border-[var(--border-subtle)] bg-[var(--bg-elevated)] px-2 py-0.5 font-mono text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] disabled:opacity-40"
          >
            -200ms
          </button>
          <button
            type="button"
            onClick={() => handleShiftAll(200)}
            disabled={lines.length === 0}
            className="rounded border border-[var(--border-subtle)] bg-[var(--bg-elevated)] px-2 py-0.5 font-mono text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] disabled:opacity-40"
          >
            +200ms
          </button>
        </div>
      </div>

      {/* Column Headers */}
      <div className="flex items-center gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-elevated)] px-6 py-1.5 text-[11px] font-semibold uppercase tracking-wide text-[var(--text-secondary)]">
        <div className="w-16 shrink-0">#</div>
        <div className="w-32 shrink-0 flex items-center gap-1">
          <span>Time</span>
          <Crosshair className="h-3 w-3 text-[var(--text-muted)]" aria-hidden="true" />
        </div>
        <div
          className="grid flex-1 gap-2"
          style={{ gridTemplateColumns: `repeat(${columnRoles.length}, minmax(0, 1fr))` }}
        >
          {columnRoles.map((role) => (
            <div
              key={role}
              data-testid={`column-header-${role}`}
              className="flex items-center justify-between gap-2"
            >
              <span>{ROLE_LABELS[role]}</span>
              {(role === 'translation' || role === 'romanization') && (
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => handleOpenAlignForColumn(role)}
                    aria-label={`Align ${role}`}
                    className="inline-flex items-center gap-1 rounded bg-[var(--accent-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)]"
                  >
                    <Layers className="h-2.5 w-2.5" aria-hidden="true" />
                    <span>Align</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => handleSwapRoles(role)}
                    title="Swap Translation / Romanization roles"
                    aria-label={`Swap ${role}`}
                    className="rounded p-0.5 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                  >
                    <ArrowLeftRight className="h-3 w-3" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    onClick={() => handleRemoveColumn(role)}
                    title={`Remove ${role} layer`}
                    aria-label={`Remove ${role}`}
                    className="rounded p-0.5 text-[var(--text-muted)] hover:bg-[var(--status-error-soft)] hover:text-[var(--status-error)]"
                  >
                    <Trash2 className="h-3 w-3" aria-hidden="true" />
                  </button>
                </div>
              )}
            </div>
          ))}
        </div>
        <div className="w-[74px] shrink-0" />
      </div>

      {/* Rows */}
      <div className="flex-1 space-y-1.5 overflow-y-auto px-4 py-3">
        {lines.length === 0 ? (
          <div className="flex h-48 flex-col items-center justify-center gap-2 text-xs text-[var(--text-muted)]">
            <p>No lyric rows yet.</p>
            <button
              type="button"
              onClick={() => insertRowAfter(-1)}
              className="rounded-md bg-[var(--accent)] px-3 py-1.5 font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
            >
              Add First Line
            </button>
          </div>
        ) : (
          lines.map((line, rowIdx) => {
            const roles = session.lineRoles[rowIdx] ?? getEffectiveLineRoles(line);
            const columnValues = columnRoles.map((targetRole) => {
              const rIdx = roles.indexOf(targetRole);
              return rIdx >= 0 ? (line.texts[rIdx] ?? '') : '';
            });

            return (
              <TimelineRow
                key={`${rowIdx}-${line.timeMs ?? 'plain'}`}
                rowIndex={rowIdx}
                timeMs={line.timeMs}
                columnValues={columnValues}
                columnRoles={columnRoles}
                isActiveRow={rowIdx === activeRowIndex}
                currentTimeMs={currentTimeMs}
                wordInspectorOpen={openInspectorRow === rowIdx}
                onToggleWordInspector={() =>
                  setOpenInspectorRow((prev) => (prev === rowIdx ? null : rowIdx))
                }
                onSeek={() => {
                  if (line.timeMs !== null) void audioEngine.seekMs(line.timeMs);
                }}
                onStampPlayhead={() => updateRowTime(rowIdx, Math.round(currentTimeMs))}
                onChangeTime={(nextMs) => updateRowTime(rowIdx, nextMs)}
                onChangeCell={(colIdx, nextText) =>
                  updateRowCell(rowIdx, columnRoles[colIdx]!, nextText)
                }
                onInsertBelow={() => insertRowAfter(rowIdx)}
                onDeleteRow={() => deleteRowAt(rowIdx)}
              />
            );
          })
        )}
      </div>
    </section>
  );
}
