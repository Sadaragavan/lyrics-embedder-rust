import type { ReactNode } from 'react';
import { ChevronRight, type LucideIcon } from 'lucide-react';

/** A checkbox drawn as an on/off switch. */
export function Switch({
  checked,
  disabled,
  label,
  onChange,
}: {
  checked: boolean;
  disabled?: boolean;
  label?: string;
  onChange: (checked: boolean) => void;
}) {
  return (
    <span className="relative inline-flex h-4 w-7 shrink-0">
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        aria-label={label}
        onChange={(e) => onChange(e.target.checked)}
        className="peer absolute inset-0 z-10 m-0 cursor-pointer opacity-0 disabled:cursor-not-allowed"
      />
      <span className="h-4 w-7 rounded-full border border-[var(--border-strong)] bg-[var(--bg-active)] transition-colors peer-checked:border-[var(--accent)] peer-checked:bg-[var(--accent)] peer-focus-visible:ring-2 peer-focus-visible:ring-[var(--border-focus)] peer-disabled:opacity-40" />
      <span className="absolute left-0.5 top-0.5 h-3 w-3 rounded-full bg-[var(--text-secondary)] transition-transform peer-checked:translate-x-3 peer-checked:bg-[var(--text-inverse)] peer-disabled:opacity-40" />
    </span>
  );
}

/** A card whose body folds away, leaving its title and current values readable. */
export function SettingsSection({
  id,
  icon: Icon,
  title,
  summary,
  open,
  onToggle,
  children,
}: {
  id: string;
  icon: LucideIcon;
  title: string;
  summary: string;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  return (
    <section
      id={`settings-card-${id}`}
      className="scroll-mt-28 overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]"
    >
      <h2>
        <button
          type="button"
          aria-expanded={open}
          aria-controls={`settings-${id}`}
          onClick={onToggle}
          className="flex w-full items-center gap-3 px-4 py-3 text-left hover:bg-[var(--bg-hover)]"
        >
          <span className="rounded-lg bg-[var(--accent-soft)] p-2 text-[var(--accent)]">
            <Icon className="h-4 w-4" aria-hidden="true" />
          </span>
          <span className="min-w-0 flex-1">
            <span className="block text-sm font-semibold text-[var(--text-primary)]">{title}</span>
            <span className="block truncate text-[11px] text-[var(--text-secondary)]">
              {summary}
            </span>
          </span>
          <ChevronRight
            className={`h-4 w-4 shrink-0 text-[var(--text-muted)] transition-transform ${open ? 'rotate-90' : ''}`}
            aria-hidden="true"
          />
        </button>
      </h2>
      {open && (
        <div
          id={`settings-${id}`}
          className="space-y-3 border-t border-[var(--border-subtle)] p-4"
        >
          {children}
        </div>
      )}
    </section>
  );
}
