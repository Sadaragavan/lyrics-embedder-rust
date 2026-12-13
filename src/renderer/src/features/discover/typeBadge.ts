import type { LyricType } from '../../../../shared/types';

/** One colour per timing level, shared by the result cards and the detail pane. */
export const TYPE_BADGE_CLASS: Record<LyricType, string> = {
  word: 'bg-[var(--badge-word-bg)] text-[var(--badge-word)]',
  synced: 'bg-[var(--badge-synced-bg)] text-[var(--badge-synced)]',
  plain: 'bg-[var(--badge-plain-bg)] text-[var(--badge-plain)]',
  empty: 'bg-[var(--badge-empty-bg)] text-[var(--badge-empty)]',
};
