import { useState, type ReactNode, type WheelEvent } from 'react';
import { ChevronRight } from 'lucide-react';

const STORAGE_PREFIX = 'le4.open.';

/** Open or closed state that survives restarts when the browser allows storing it. */
export function usePersistedOpen(
  id: string,
  defaultOpen: boolean,
): [boolean, (open: boolean) => void] {
  const [open, setOpen] = useState(() => {
    try {
      const saved = window.localStorage.getItem(STORAGE_PREFIX + id);
      return saved === null ? defaultOpen : saved === '1';
    } catch {
      return defaultOpen;
    }
  });
  const update = (next: boolean): void => {
    setOpen(next);
    try {
      window.localStorage.setItem(STORAGE_PREFIX + id, next ? '1' : '0');
    } catch {
      // Not remembering the choice is harmless.
    }
  };
  return [open, update];
}

/** A mouse wheel moves a sideways row, which otherwise needs Shift on a desktop mouse. */
function scrollSideways(event: WheelEvent<HTMLDivElement>): void {
  if (event.deltaX === 0) event.currentTarget.scrollLeft += event.deltaY;
}

/** A titled single-line row that scrolls sideways and folds away to a short summary. */
export function CollapsibleRow({
  id,
  title,
  summary,
  children,
}: {
  id: string;
  title: string;
  summary: string;
  children: ReactNode;
}) {
  const [open, setOpen] = usePersistedOpen(id, true);
  return (
    <div className="flex items-start gap-2 text-[11px]">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="inline-flex w-[4.75rem] shrink-0 items-center gap-1 py-1 font-semibold uppercase tracking-wide text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
      >
        <ChevronRight
          className={`h-3 w-3 transition-transform ${open ? 'rotate-90' : ''}`}
          aria-hidden="true"
        />
        <span>{title}</span>
      </button>
      {open ? (
        <div
          onWheel={scrollSideways}
          className="flex min-w-0 flex-1 items-center gap-2 overflow-x-auto pb-1 [&>*]:shrink-0"
        >
          {children}
        </div>
      ) : (
        <span className="truncate py-1 text-[var(--text-muted)]">{summary}</span>
      )}
    </div>
  );
}

/** A labelled cluster inside a row whose contents can be folded behind its label. */
export function CollapsibleGroup({
  id,
  label,
  note,
  defaultOpen = true,
  children,
}: {
  id: string;
  label: string;
  /** Shown beside the label, for counts that matter while the group is closed. */
  note?: string;
  defaultOpen?: boolean;
  children: ReactNode;
}) {
  const [open, setOpen] = usePersistedOpen(id, defaultOpen);
  return (
    <div className="flex items-center gap-1 whitespace-nowrap rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-app)] px-1 py-0.5">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="inline-flex items-center gap-0.5 px-1 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)] hover:text-[var(--text-primary)]"
      >
        <ChevronRight
          className={`h-3 w-3 transition-transform ${open ? 'rotate-90' : ''}`}
          aria-hidden="true"
        />
        <span>{label}</span>
        {note && <span className="normal-case tracking-normal">({note})</span>}
      </button>
      {open && children}
    </div>
  );
}
