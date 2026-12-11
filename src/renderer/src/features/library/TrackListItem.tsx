import { AlertTriangle, FileText, Lock, Play } from 'lucide-react';
import type { LyricType, TrackInfo } from '../../../../shared/types';

export interface TrackListItemProps {
  track: TrackInfo;
  selected: boolean;
  isPlayingTrack: boolean;
  hasDraft: boolean;
  hasRoleAlert: boolean;
  showCheckbox: boolean;
  checked: boolean;
  onSelect: (track: TrackInfo) => void;
  onToggleCheck: (trackId: string) => void;
  onDoublePlay: (track: TrackInfo) => void;
}

const LYRIC_BADGE_STYLES: Record<LyricType, string> = {
  word: 'bg-[var(--badge-word-bg)] text-[var(--badge-word)]',
  synced: 'bg-[var(--badge-synced-bg)] text-[var(--badge-synced)]',
  plain: 'bg-[var(--badge-plain-bg)] text-[var(--badge-plain)]',
  empty: 'bg-[var(--badge-empty-bg)] text-[var(--badge-empty)]',
};

const LYRIC_BADGE_LABELS: Record<LyricType, string> = {
  word: 'Word',
  synced: 'Synced',
  plain: 'Plain',
  empty: 'None',
};

/** Single compact virtualized track row for the library sidebar. */
export function TrackListItem(props: TrackListItemProps) {
  const {
    track,
    selected,
    isPlayingTrack,
    hasDraft,
    hasRoleAlert,
    showCheckbox,
    checked,
    onSelect,
    onToggleCheck,
    onDoublePlay,
  } = props;

  const badgeStyle = LYRIC_BADGE_STYLES[track.status.lyricType];
  const badgeLabel = LYRIC_BADGE_LABELS[track.status.lyricType];
  const displayTitle = track.metadata.title || track.fileName;

  return (
    <div
      role="option"
      aria-selected={selected}
      data-testid={`track-row-${track.id}`}
      className={`group flex h-14 items-center gap-2 rounded-lg px-2.5 transition select-none cursor-pointer ${
        selected
          ? 'bg-[var(--bg-active)] text-[var(--text-primary)] ring-1 ring-inset ring-[var(--accent-soft)]'
          : 'text-[var(--text-primary)] hover:bg-[var(--bg-hover)]'
      }`}
      onClick={() => onSelect(track)}
      onDoubleClick={() => onDoublePlay(track)}
    >
      {showCheckbox && (
        <input
          type="checkbox"
          checked={checked}
          aria-label={`Select ${displayTitle} for batch`}
          onChange={(e) => {
            e.stopPropagation();
            onToggleCheck(track.id);
          }}
          onClick={(e) => e.stopPropagation()}
          className="h-3.5 w-3.5 shrink-0 accent-[var(--accent)] cursor-pointer"
        />
      )}

      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          {isPlayingTrack && (
            <Play
              className="h-3 w-3 shrink-0 fill-[var(--accent)] text-[var(--accent)]"
              aria-hidden="true"
            />
          )}
          <span className="truncate text-xs font-medium text-[var(--text-primary)]">
            {displayTitle}
          </span>
          {hasDraft && (
            <span
              className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--status-warn)]"
              title="Unsaved local draft"
            />
          )}
        </div>

        <div className="mt-0.5 flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
          <span className="truncate">{track.metadata.artist || 'Unknown artist'}</span>
          <span className="shrink-0 text-[var(--text-muted)]">·</span>
          <span className="shrink-0 uppercase text-[10px] font-mono text-[var(--text-muted)]">
            {track.format}
          </span>
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1">
        {hasRoleAlert && (
          <span
            title="Multi-layer role resolution needs confirmation"
            className="text-[var(--status-warn)]"
          >
            <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
          </span>
        )}
        {track.isReadOnly && (
          <span title="Read-only file" className="text-[var(--text-muted)]">
            <Lock className="h-3 w-3" aria-hidden="true" />
          </span>
        )}
        {track.status.hasSidecar && (
          <span title="Has .lrc sidecar" className="text-[var(--accent)]">
            <FileText className="h-3 w-3" aria-hidden="true" />
          </span>
        )}
        <span
          className={`rounded px-1.5 py-0.5 text-[10px] font-semibold leading-none ${badgeStyle}`}
        >
          {badgeLabel}
        </span>
      </div>
    </div>
  );
}
