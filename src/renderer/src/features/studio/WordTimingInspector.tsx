import { useMemo } from 'react';
import { Clock, Crosshair, Minus, Plus, X } from 'lucide-react';
import {
  formatTimestampBody,
  formatWordTimestamp,
  parseWordSegments,
} from '../../../../shared/lyrics';
import type { WordSegment } from '../../../../shared/types';

export interface WordTimingInspectorProps {
  rawCellText: string;
  currentTimeMs: number;
  onChange: (nextRawText: string) => void;
  onClose: () => void;
}

function rebuildTextFromSegments(segments: readonly WordSegment[]): string {
  return segments
    .map((seg) =>
      seg.startMs !== null ? `${formatWordTimestamp(seg.startMs)}${seg.text}` : seg.text,
    )
    .join('');
}

/** Inline inspector allowing millisecond-level editing of `<mm:ss.xx>` word timing tokens on a single line. */
export function WordTimingInspector({
  rawCellText,
  currentTimeMs,
  onChange,
  onClose,
}: WordTimingInspectorProps) {
  const segments = useMemo(() => parseWordSegments(rawCellText), [rawCellText]);

  const updateSegmentTime = (idx: number, nextMs: number): void => {
    const clamped = Math.max(0, Math.round(nextMs));
    const next = segments.map((s, i) => (i === idx ? { ...s, startMs: clamped } : s));
    onChange(rebuildTextFromSegments(next));
  };

  const splitUntimedIntoWords = (): void => {
    const words = rawCellText.split(/(\s+)/).filter((part) => part.length > 0);
    if (words.length === 0) return;
    let cursorMs = Math.max(0, currentTimeMs);
    const tagged = words
      .map((part) => {
        if (/^\s+$/.test(part)) return part;
        const tok = `${formatWordTimestamp(cursorMs)}${part}`;
        cursorMs += 300;
        return tok;
      })
      .join('');
    onChange(tagged);
  };

  return (
    <div
      data-testid="word-timing-inspector"
      className="mt-2 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-elevated)] p-2.5"
    >
      <div className="mb-2 flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-[11px] font-semibold text-[var(--text-secondary)]">
          <Clock className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
          <span>Word Timings</span>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={splitUntimedIntoWords}
            className="rounded bg-[var(--accent-soft)] px-2 py-0.5 text-[11px] font-medium text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)]"
          >
            Auto-tag words from playhead
          </button>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close word timing inspector"
            className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>

      <div className="flex flex-wrap gap-1.5">
        {segments.map((seg, idx) => (
          <div
            key={idx}
            className="flex items-center gap-1 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2 py-1 text-xs"
          >
            <span className="font-medium text-[var(--text-primary)] whitespace-pre">
              {seg.text || '(empty)'}
            </span>
            <span className="font-mono text-[10px] text-[var(--accent)]">
              {seg.startMs !== null ? formatTimestampBody(seg.startMs) : 'untimed'}
            </span>
            <button
              type="button"
              onClick={() => updateSegmentTime(idx, (seg.startMs ?? currentTimeMs) - 50)}
              aria-label={`Shift word ${idx} back 50ms`}
              className="rounded p-0.5 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
            >
              <Minus className="h-2.5 w-2.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={() => updateSegmentTime(idx, (seg.startMs ?? currentTimeMs) + 50)}
              aria-label={`Shift word ${idx} forward 50ms`}
              className="rounded p-0.5 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
            >
              <Plus className="h-2.5 w-2.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={() => updateSegmentTime(idx, currentTimeMs)}
              title="Stamp current playhead time"
              aria-label={`Stamp playhead onto word ${idx}`}
              className="rounded p-0.5 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--accent)]"
            >
              <Crosshair className="h-2.5 w-2.5" aria-hidden="true" />
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
