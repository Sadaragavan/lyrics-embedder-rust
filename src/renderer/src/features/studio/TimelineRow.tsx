import { useState } from 'react';
import { Clock, Crosshair, Play, Plus, Trash2 } from 'lucide-react';
import {
  formatTimestampBody,
  parseLrcTimestamp,
} from '../../../../shared/lyrics';
import type { LyricLayerRole } from '../../../../shared/types';
import { WordTimingInspector } from './WordTimingInspector';

export interface TimelineRowProps {
  rowIndex: number;
  timeMs: number | null;
  columnValues: string[];
  columnRoles: LyricLayerRole[];
  isActiveRow: boolean;
  currentTimeMs: number;
  wordInspectorOpen: boolean;
  onToggleWordInspector: () => void;
  onSeek: () => void;
  onStampPlayhead: () => void;
  onChangeTime: (nextTimeMs: number) => void;
  onChangeCell: (colIdx: number, nextText: string) => void;
  onInsertBelow: () => void;
  onDeleteRow: () => void;
}

interface EditableLayerInputProps {
  value: string;
  role: LyricLayerRole;
  rowIndex: number;
  onChange: (next: string) => void;
}

function EditableLayerInput({ value, role, rowIndex, onChange }: EditableLayerInputProps) {
  const [focused, setFocused] = useState(false);
  const [draftVal, setDraftVal] = useState(value);

  return (
    <input
      type="text"
      value={focused ? draftVal : value}
      onFocus={() => {
        setFocused(true);
        setDraftVal(value);
      }}
      onBlur={() => setFocused(false)}
      onChange={(e) => {
        const next = e.target.value;
        setDraftVal(next);
        onChange(next);
      }}
      aria-label={`${role} line ${rowIndex + 1}`}
      placeholder={role === 'primary' ? 'Lyric text...' : `${role}...`}
      className="w-full rounded border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1 text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--border-focus)] focus:outline-none"
    />
  );
}

/** Single multi-column timeline cue row with playback stamp, inline text inputs, and expandable word timings. */
export function TimelineRow(props: TimelineRowProps) {
  const {
    rowIndex,
    timeMs,
    columnValues,
    columnRoles,
    isActiveRow,
    currentTimeMs,
    wordInspectorOpen,
    onToggleWordInspector,
    onSeek,
    onStampPlayhead,
    onChangeTime,
    onChangeCell,
    onInsertBelow,
    onDeleteRow,
  } = props;

  const formattedTime = timeMs !== null ? formatTimestampBody(timeMs) : '';

  const handleTimeBlur = (rawVal: string): void => {
    const trimmed = rawVal.trim();
    if (!trimmed) {
      if (timeMs !== null) onDeleteRow();
      return;
    }
    const parsed = parseLrcTimestamp(trimmed.startsWith('[') ? trimmed : `[${trimmed}]`);
    if (parsed !== null) {
      onChangeTime(parsed);
    }
  };

  return (
    <div
      data-testid={`timeline-row-${rowIndex}`}
      className={`group rounded-lg border px-2.5 py-2 transition ${
        isActiveRow
          ? 'border-[var(--accent)] bg-[var(--accent-soft)]'
          : 'border-[var(--border-subtle)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)]'
      }`}
    >
      <div className="flex items-start gap-2">
        {/* Line number & seek */}
        <div className="flex w-16 shrink-0 items-center gap-1 pt-1">
          <button
            type="button"
            onClick={onSeek}
            title="Play/seek to line"
            aria-label={`Seek to line ${rowIndex + 1}`}
            className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--accent)]"
          >
            <Play className="h-3 w-3" aria-hidden="true" />
          </button>
          <span className="text-[11px] font-mono text-[var(--text-muted)]">
            {rowIndex + 1}
          </span>
        </div>

        {/* Timestamp input + stamp button */}
        <div className="flex w-32 shrink-0 items-center gap-1">
          <input
            type="text"
            defaultValue={formattedTime}
            key={`${rowIndex}-${formattedTime}`}
            onBlur={(e) => handleTimeBlur(e.target.value)}
            placeholder="--:--.--"
            title="Clearing a timestamp deletes the row and its layers"
            aria-label={`Timestamp line ${rowIndex + 1}`}
            className="w-24 rounded border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2 py-1 font-mono text-xs text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
          />
          <button
            type="button"
            onClick={onStampPlayhead}
            title="Stamp current playhead timestamp"
            aria-label={`Stamp playhead line ${rowIndex + 1}`}
            className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--accent)]"
          >
            <Crosshair className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>

        {/* Multi-layer editable inputs */}
        <div
          className="grid flex-1 gap-2"
          style={{ gridTemplateColumns: `repeat(${columnRoles.length}, minmax(0, 1fr))` }}
        >
          {columnValues.map((val, colIdx) => (
            <EditableLayerInput
              key={colIdx}
              value={val}
              role={columnRoles[colIdx] ?? 'extra'}
              rowIndex={rowIndex}
              onChange={(nextText) => onChangeCell(colIdx, nextText)}
            />
          ))}
        </div>

        {/* Row utility buttons */}
        <div className="flex shrink-0 items-center gap-0.5 pt-0.5">
          <button
            type="button"
            onClick={onToggleWordInspector}
            title="Edit inline <mm:ss.xx> word timings"
            aria-label={`Word timings line ${rowIndex + 1}`}
            className={`flex h-6 w-6 items-center justify-center rounded transition ${
              wordInspectorOpen
                ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                : 'text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]'
            }`}
          >
            <Clock className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            onClick={onInsertBelow}
            title="Insert row below"
            aria-label={`Insert row below ${rowIndex + 1}`}
            className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            onClick={onDeleteRow}
            title="Delete row"
            aria-label={`Delete row ${rowIndex + 1}`}
            className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--status-error-soft)] hover:text-[var(--status-error)]"
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>

      {wordInspectorOpen && (
        <WordTimingInspector
          rawCellText={columnValues[0] ?? ''}
          currentTimeMs={currentTimeMs}
          onChange={(nextRaw) => onChangeCell(0, nextRaw)}
          onClose={onToggleWordInspector}
        />
      )}
    </div>
  );
}
