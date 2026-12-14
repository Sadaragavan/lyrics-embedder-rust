import { useState } from 'react';

export type SectionId = 'general' | 'sources' | 'priority' | 'accounts' | 'ai';

const STORAGE_KEY = 'le4.open.settings';

const DEFAULT_OPEN: Record<SectionId, boolean> = {
  general: true,
  sources: true,
  priority: false,
  accounts: false,
  ai: false,
};

function load(): Record<SectionId, boolean> {
  try {
    const saved = window.localStorage.getItem(STORAGE_KEY);
    if (saved) return { ...DEFAULT_OPEN, ...(JSON.parse(saved) as Record<SectionId, boolean>) };
  } catch {
    // Unreadable or blocked storage just means starting from the defaults.
  }
  return DEFAULT_OPEN;
}

/** Which Settings cards are open, remembered between visits. */
export function useSettingsSections() {
  const [open, setOpen] = useState(load);

  const save = (next: Record<SectionId, boolean>): void => {
    setOpen(next);
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
    } catch {
      // Not remembering the choice is harmless.
    }
  };

  const allOpen = Object.values(open).every(Boolean);
  return {
    open,
    allOpen,
    toggle: (id: SectionId): void => save({ ...open, [id]: !open[id] }),
    openSection: (id: SectionId): void => save({ ...open, [id]: true }),
    toggleAll: (): void =>
      save({
        general: !allOpen,
        sources: !allOpen,
        priority: !allOpen,
        accounts: !allOpen,
        ai: !allOpen,
      }),
  };
}
