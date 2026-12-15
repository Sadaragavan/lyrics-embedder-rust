import { useMemo } from 'react';
import { ChevronRight, LoaderCircle } from 'lucide-react';
import type { BatchTrackUpdate, TrackInfo } from '../../../../shared/types';
import { usePersistedOpen } from '../common/collapsible';

type TrackState = 'waiting' | 'searching' | NonNullable<BatchTrackUpdate['status']>;

const STATE_LABEL: Record<TrackState, string> = {
  waiting: 'Waiting',
  searching: 'Searching',
  matched: 'Matched',
  needs_review: 'Needs review',
  no_match: 'No match',
  error: 'Error',
  canceled: 'Canceled',
};

const STATE_STYLE: Record<TrackState, string> = {
  waiting: 'bg-[var(--bg-elevated)] text-[var(--text-muted)]',
  searching: 'bg-[var(--accent-soft)] text-[var(--accent)]',
  matched: 'bg-[var(--status-ok-soft)] text-[var(--status-ok)]',
  needs_review: 'bg-[var(--status-warn-soft)] text-[var(--status-warn)]',
  no_match: 'bg-[var(--bg-elevated)] text-[var(--text-secondary)]',
  error: 'bg-[var(--status-error-soft)] text-[var(--status-error)]',
  canceled: 'bg-[var(--status-error-soft)] text-[var(--status-error)]',
};

function stateOf(update: BatchTrackUpdate | undefined): TrackState {
  if (!update) return 'waiting';
  return update.status ?? 'searching';
}

function seconds(ms: number): string {
  return `${(ms / 1000).toFixed(1)}s`;
}

export interface BatchProgressPanelProps {
  trackIds: readonly string[];
  tracks: ReadonlyMap<string, TrackInfo>;
  progress: Readonly<Record<string, BatchTrackUpdate>>;
}

/** Folds away. Lists every track of the latest fetch with how far it has got. */
export function BatchProgressPanel({ trackIds, tracks, progress }: BatchProgressPanelProps) {
  const [open, setOpen] = usePersistedOpen('batch.progress', true);

  const counts = useMemo(() => {
    const tally: Record<TrackState, number> = {
      waiting: 0,
      searching: 0,
      matched: 0,
      needs_review: 0,
      no_match: 0,
      error: 0,
      canceled: 0,
    };
    for (const id of trackIds) tally[stateOf(progress[id])] += 1;
    return tally;
  }, [trackIds, progress]);

  const finished = trackIds.length - counts.waiting - counts.searching;
  const summary = `${counts.searching} searching · ${counts.waiting} waiting · ${finished} finished`;

  return (
    <div
      data-testid="batch-track-panel"
      className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] text-xs"
    >
      <button
        type="button"
        aria-expanded={open}
        aria-controls="batch-track-list"
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-1.5 px-3 py-2 text-left font-semibold text-[var(--text-primary)]"
      >
        <ChevronRight
          className={`h-3.5 w-3.5 shrink-0 transition-transform ${open ? 'rotate-90' : ''}`}
          aria-hidden="true"
        />
        <span>Progress by track</span>
        <span className="ml-auto font-mono text-[11px] font-normal text-[var(--text-secondary)]">
          {summary}
        </span>
      </button>

      {open && (
        <ul
          id="batch-track-list"
          className="max-h-56 space-y-px overflow-y-auto border-t border-[var(--border-subtle)] py-1"
        >
          {trackIds.map((id) => {
            const update = progress[id];
            const state = stateOf(update);
            const track = tracks.get(id);
            const name = track?.metadata.title || track?.fileName || id;
            const detail = [
              update?.provider && `${update.provider}${update.lyricType ? ` (${update.lyricType})` : ''}`,
              update?.message,
              update?.elapsedMs !== undefined && update.elapsedMs > 0 && seconds(update.elapsedMs),
            ]
              .filter(Boolean)
              .join(' · ');
            return (
              <li
                key={id}
                data-testid={`batch-track-${id}`}
                data-state={state}
                className="flex items-center gap-2 px-3 py-1"
              >
                <span className="min-w-0 flex-1 truncate text-[var(--text-primary)]">{name}</span>
                <span className="hidden max-w-[45%] truncate text-[11px] text-[var(--text-secondary)] sm:block">
                  {detail}
                </span>
                <span
                  className={`inline-flex w-24 shrink-0 items-center justify-center gap-1 rounded px-2 py-0.5 text-[11px] ${STATE_STYLE[state]}`}
                >
                  {state === 'searching' && (
                    <LoaderCircle className="h-3 w-3 animate-spin" aria-hidden="true" />
                  )}
                  {STATE_LABEL[state]}
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
