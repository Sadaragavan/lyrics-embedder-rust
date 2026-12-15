import { useEffect, useState } from 'react';
import { Cpu, X } from 'lucide-react';
import type { BatchPlan, BatchRunOptions } from '../../../../shared/types';
import { getElectronApi } from '../../services/electronBridge';

const CHOICE_KEY = 'le4.batch.speed';
// Used when the computer cannot be read, which is the gentle side of a middle choice.
const FALLBACK_PARALLEL = 2;

function savedChoice(): string | null {
  try {
    return window.localStorage.getItem(CHOICE_KEY);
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
  const [choice, setChoice] = useState<string | null>(null);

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
        setPlan(loaded);
        setChoice(
          loaded.options.some((o) => o.id === remembered) ? remembered : loaded.recommendedId,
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

  const selected = plan?.options.find((o) => o.id === choice);
  const parallelTracks = selected?.parallelTracks ?? FALLBACK_PARALLEL;
  const ready = plan !== null || failed;

  const start = (): void => {
    if (selected) {
      try {
        window.localStorage.setItem(CHOICE_KEY, selected.id);
      } catch {
        // Not remembering the choice is harmless.
      }
    }
    onStart({ parallelTracks });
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
              const active = option.id === choice;
              return (
                <button
                  key={option.id}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  onClick={() => setChoice(option.id)}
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
