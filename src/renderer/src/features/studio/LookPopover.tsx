import { useState } from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { DEFAULT_PLAYER_LOOK } from '../../../../shared/types';
import { useStore } from '../../stores/createStore';
import { uiStore, updatePlayerLook } from '../../stores/uiStore';

/** Remembered "Look" popover adjusting Stage lyric scale, extra-layer scale, and motion toggle. */
export function LookPopover() {
  const look = useStore(uiStore, (s) => s.settings.playerLook);
  const [open, setOpen] = useState(false);

  return (
    <div className="relative z-20" data-testid="look-popover-root">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        aria-label="Look settings"
        className={`flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition ${
          open
            ? 'border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent)]'
            : 'border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]'
        }`}
      >
        <SlidersHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
        <span>Look</span>
      </button>

      {open && (
        <div
          role="dialog"
          aria-label="Stage Look Preferences"
          className="absolute right-0 top-9 w-64 space-y-3 rounded-xl border border-[var(--border-strong)] bg-[var(--bg-surface)] p-3.5 shadow-[var(--shadow-popover)]"
        >
          <div className="flex items-center justify-between">
            <span className="text-xs font-semibold text-[var(--text-primary)]">Stage Look</span>
            <button
              type="button"
              onClick={() => void updatePlayerLook({ ...DEFAULT_PLAYER_LOOK })}
              className="text-[11px] text-[var(--accent)] hover:underline"
            >
              Reset
            </button>
          </div>

          <label className="block space-y-1 text-xs">
            <div className="flex justify-between text-[var(--text-secondary)]">
              <span>Lyric size</span>
              <span className="font-mono text-[var(--text-primary)]">
                {Math.round(look.lyricScale * 100)}%
              </span>
            </div>
            <input
              type="range"
              aria-label="Lyric size"
              min={0.75}
              max={1.75}
              step={0.05}
              value={look.lyricScale}
              onChange={(e) => void updatePlayerLook({ lyricScale: Number(e.target.value) })}
              className="w-full accent-[var(--accent)]"
            />
          </label>

          <label className="block space-y-1 text-xs">
            <div className="flex justify-between text-[var(--text-secondary)]">
              <span>Extra text size</span>
              <span className="font-mono text-[var(--text-primary)]">
                {Math.round(look.extraScale * 100)}%
              </span>
            </div>
            <input
              type="range"
              aria-label="Extra text size"
              min={0.7}
              max={1.6}
              step={0.05}
              value={look.extraScale}
              onChange={(e) => void updatePlayerLook({ extraScale: Number(e.target.value) })}
              className="w-full accent-[var(--accent)]"
            />
          </label>

          <label className="flex cursor-pointer items-center justify-between pt-1 text-xs text-[var(--text-primary)]">
            <span>Word lift &amp; glow motion</span>
            <input
              type="checkbox"
              aria-label="Motion enabled"
              checked={look.motionEnabled}
              onChange={(e) => void updatePlayerLook({ motionEnabled: e.target.checked })}
              className="h-4 w-4 accent-[var(--accent)]"
            />
          </label>
        </div>
      )}
    </div>
  );
}
