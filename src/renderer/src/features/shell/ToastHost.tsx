import { useEffect } from 'react';
import { AlertCircle, AlertTriangle, CheckCircle2, Info, X } from 'lucide-react';
import { useStore } from '../../stores/createStore';
import { dismissToast, uiStore, type ToastItem } from '../../stores/uiStore';

const ICON_MAP: Record<ToastItem['variant'], { Icon: typeof Info; colorClass: string }> = {
  info: { Icon: Info, colorClass: 'text-[var(--accent)]' },
  success: { Icon: CheckCircle2, colorClass: 'text-[var(--status-ok)]' },
  warning: { Icon: AlertTriangle, colorClass: 'text-[var(--status-warn)]' },
  error: { Icon: AlertCircle, colorClass: 'text-[var(--status-error)]' },
};

/** Non-intrusive toast stack displaying save, scan, and provider notifications. */
export function ToastHost() {
  const toasts = useStore(uiStore, (s) => s.toasts);

  useEffect(() => {
    if (toasts.length === 0) return;
    const timers = toasts.map((t) => setTimeout(() => dismissToast(t.id), 4_500));
    return () => {
      for (const id of timers) clearTimeout(id);
    };
  }, [toasts]);

  if (toasts.length === 0) {
    return null;
  }

  return (
    <div
      aria-live="polite"
      className="pointer-events-none fixed bottom-20 right-4 z-50 flex flex-col gap-2"
    >
      {toasts.map((toast) => {
        const { Icon, colorClass } = ICON_MAP[toast.variant];
        return (
          <div
            key={toast.id}
            role="status"
            className="pointer-events-auto flex w-80 items-start gap-2.5 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-2.5 shadow-[var(--shadow-popover)]"
          >
            <Icon className={`mt-0.5 h-4 w-4 shrink-0 ${colorClass}`} aria-hidden="true" />
            <div className="min-w-0 flex-1">
              <div className="text-xs font-semibold text-[var(--text-primary)]">
                {toast.message}
              </div>
              {toast.detail && (
                <div className="mt-0.5 text-[11px] text-[var(--text-secondary)]">
                  {toast.detail}
                </div>
              )}
            </div>
            <button
              type="button"
              onClick={() => dismissToast(toast.id)}
              aria-label="Dismiss notification"
              className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
