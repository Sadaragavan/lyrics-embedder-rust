import { useEffect, useState } from 'react';
import { Cpu, X } from 'lucide-react';
import type { BatchPlan, BatchRunOptions } from '../../../../shared/types';
import { getElectronApi } from '../../services/electronBridge';

const CHOICE_KEY = 'le4.batch.parallel';
// Used when the computer cannot be read, which is the gentle side of a middle choice.
const FALLBACK_PARALLEL = 2;

function savedChoice(): number | null {
  try {
    const value = Number(window.localStorage.getItem(CHOICE_KEY));
    return Number.isInteger(value) && value >= 1 ? value : null;
  } catch {
    return null;
  }
}

function describeMemory(mb: number | null): string {
  return mb === null ? 'unknown' : `${(mb / 1024).toFixed(1)} GB`;
}

export interface BatchRunDialogProps {
  open: boolean;
  trackCount: number;
  onStart: (options: BatchRunOptions) => void;
  onCancel: () => void;
}

/** Shows what this computer can offer and lets the person decide how the batch runs. */
export function BatchRunDialog({ open, trackCount, onStart, onCancel }: BatchRunDialogProps) {
  const [plan, setPlan] = useState<BatchPlan | null>(null);
  const [failed, setFailed] = useState(false);
  // How many songs run at once: a preset's number, or anything the slider is moved to.
  const [parallel, setParallel] = useState(FALLBACK_PARALLEL);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    setPlan(null);
    setFailed(false);
    getElectronApi()
      .getBatchPlan()
      .then((loaded) => {
        if (!alive) return;
        const remembered = savedChoice();
        const recommended = loaded.options.find((o) => o.id === loaded.recommendedId);
        setPlan(loaded);
        setParallel(
          Math.min(remembered ?? recommended?.parallelTracks ?? FALLBACK_PARALLEL, loaded.maxParallelTracks),
        );
      })
      .catch(() => alive && setFailed(true));
    return () => {
      alive = false;
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onCancel();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [open, onCancel]);

  if (!open) return null;

  const ready = plan !== null || failed;
  const comfortable = plan?.options.find((o) => o.id === 'fast')?.parallelTracks ?? null;
  const beyondComfort = comfortable !== null && parallel > comfortable;

  const start = (): void => {
    if (plan) {
      try {
        window.localStorage.setItem(CHOICE_KEY, String(parallel));
      } catch {
        // Not remembering the choice is harmless.
      }
    }
    onStart({ parallelTracks: parallel });
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="How should this batch run?"
      data-testid="batch-run-dialog"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[var(--bg-overlay)] p-4"
    >
      <div className="w-full max-w-lg rounded-xl border border-[var(--border-strong)] bg-[var(--bg-surface)] p-5 shadow-[var(--shadow-modal)]">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-[var(--text-primary)]">
            <Cpu className="h-4 w-4 shrink-0 text-[var(--accent)]" aria-hidden="true" />
            <span>How should this batch run?</span>
          </div>
          <button
            type="button"
            onClick={onCancel}
            aria-label="Close"
            className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        {plan && (
          <div className="mt-2.5 space-y-1 text-xs text-[var(--text-secondary)]">
            <p data-testid="batch-machine">
              This computer: {plan.machine.logicalCores} processor thread
              {plan.machine.logicalCores === 1 ? '' : 's'} · {describeMemory(plan.machine.totalMemoryMb)}{' '}
              memory ({describeMemory(plan.machine.freeMemoryMb)} free)
            </p>
            <p>{plan.reason}</p>
          </div>
        )}
        {failed && (
          <p className="mt-2.5 text-xs text-[var(--status-warn)]">
            This computer&apos;s capabilities could not be read, so the batch will work on{' '}
            {FALLBACK_PARALLEL} songs at a time.
          </p>
        )}
        {!ready && <p className="mt-2.5 text-xs text-[var(--text-muted)]">Checking this computer…</p>}

        {plan && (
          <div role="radiogroup" aria-label="Batch speed" className="mt-3 space-y-2">
            {plan.options.map((option) => {
              const active = option.parallelTracks === parallel;
              return (
                <button
                  key={option.id}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  onClick={() => setParallel(option.parallelTracks)}
                  data-testid={`batch-speed-${option.id}`}
                  className={`w-full rounded-lg border px-3 py-2 text-left text-xs transition ${
                    active
                      ? 'border-[var(--accent)] bg-[var(--accent-soft)]'
                      : 'border-[var(--border-subtle)] bg-[var(--bg-elevated)] hover:border-[var(--border-strong)]'
                  }`}
                >
                  <span className="flex items-center justify-between gap-2">
                    <span className="font-semibold text-[var(--text-primary)]">
                      {option.label}
                      {option.id === plan.recommendedId && (
                        <span className="ml-2 rounded bg-[var(--status-ok-soft)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--status-ok)]">
                          Recommended
                        </span>
                      )}
                    </span>
                    <span className="font-mono text-[11px] text-[var(--text-secondary)]">
                      {option.parallelTracks} at a time
                    </span>
                  </span>
                  <span className="mt-0.5 block text-[var(--text-secondary)]">
                    {option.description}
                  </span>
                </button>
              );
            })}
          </div>
        )}


        {plan && (
          <div className="mt-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-elevated)] px-3 py-2.5">
            <label
              htmlFor="batch-parallel-slider"
              className="flex items-center justify-between gap-2 text-xs"
            >
              <span className="font-semibold text-[var(--text-primary)]">Songs at a time</span>
              <span
                data-testid="batch-parallel-value"
                className="font-mono text-[11px] text-[var(--text-secondary)]"
              >
                {parallel}
              </span>
            </label>
            <input
              id="batch-parallel-slider"
              data-testid="batch-parallel-slider"
              type="range"
              min={1}
              max={plan.maxParallelTracks}
              step={1}
              value={parallel}
              onChange={(e) => setParallel(Number(e.target.value))}
              aria-valuetext={`${parallel} ${parallel === 1 ? 'song' : 'songs'} at a time`}
              className="mt-2 w-full accent-[var(--accent)]"
            />
            <div className="mt-0.5 flex justify-between text-[10px] text-[var(--text-muted)]">
              <span>1 · lightest</span>
              <span>{plan.maxParallelTracks} · quickest</span>
            </div>
            {beyondComfort && (
              <p data-testid="batch-parallel-warning" className="mt-1.5 text-[11px] text-[var(--status-warn)]">
                That is more than this computer suits. The app may slow down, and some lyric
                services may refuse requests that arrive too quickly.
              </p>
            )}
          </div>
        )}

        <div className="mt-4 flex justify-end gap-2">
          <button
            type="button"
            onClick={onCancel}
            className="rounded-md border border-[var(--border-strong)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={!ready}
            onClick={start}
            data-testid="batch-start-btn"
            className="rounded-md bg-[var(--accent)] px-3.5 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)] disabled:opacity-45"
          >
            Start ({trackCount} {trackCount === 1 ? 'track' : 'tracks'})
          </button>
        </div>
      </div>
    </div>
  );
}
