import { Pause, Play, RotateCcw, RotateCw, Volume2, VolumeX } from 'lucide-react';
import { formatTimestampBody } from '../../../../shared/lyrics';
import { audioEngine } from '../../services/audioEngine';
import { useStore } from '../../stores/createStore';
import { getSelectedTrack, libraryStore } from '../../stores/libraryStore';
import { playerStore } from '../../stores/playerStore';
import { setStudioMode } from '../../stores/uiStore';

const PLAYBACK_RATES = [0.75, 1, 1.25] as const;

function formatClock(ms: number): string {
  const safe = Math.max(0, ms);
  return formatTimestampBody(safe);
}

/** Bottom fixed playback transport console with accessible scrub slider, skip, volume, and speed. */
export function TransportBar() {
  const player = useStore(playerStore);
  const lib = useStore(libraryStore);

  const playingTrack =
    lib.tracks.find((t) => t.id === player.activeTrackId) ?? getSelectedTrack(lib);

  const maxDurationMs = Math.max(
    1,
    player.durationMs ||
      (playingTrack?.metadata.durationSec ? Math.round(playingTrack.metadata.durationSec * 1000) : 0),
  );
  const clampedPosMs = Math.min(maxDurationMs, player.currentTimeMs);

  const cycleRate = (): void => {
    const idx = PLAYBACK_RATES.indexOf(player.playbackRate as (typeof PLAYBACK_RATES)[number]);
    const next = PLAYBACK_RATES[(idx + 1) % PLAYBACK_RATES.length]!;
    audioEngine.setPlaybackRate(next);
  };

  return (
    <footer
      aria-label="Playback Transport"
      data-testid="transport-bar"
      className="flex h-[68px] shrink-0 items-center justify-between gap-4 border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 select-none"
    >
      {/* Track metadata summary */}
      <div className="flex min-w-0 w-[220px] items-center gap-2.5">
        {playingTrack ? (
          <button
            type="button"
            onClick={() => setStudioMode('stage')}
            className="min-w-0 text-left hover:opacity-90 focus-visible:outline-2 focus-visible:outline-[var(--border-focus)]"
          >
            <div className="truncate text-xs font-semibold text-[var(--text-primary)]">
              {playingTrack.metadata.title || playingTrack.fileName}
            </div>
            <div className="truncate text-[11px] text-[var(--text-secondary)]">
              {playingTrack.metadata.artist || 'Unknown Artist'}
              <span className="ml-1.5 rounded bg-[var(--bg-elevated)] px-1 py-0.5 text-[9px] font-mono uppercase text-[var(--text-muted)]">
                {playingTrack.format}
              </span>
            </div>
            {player.errorMessage && (
              <div
                role="status"
                title={player.errorMessage}
                className="truncate text-[10px] text-[var(--status-error)]"
              >
                {player.errorMessage}
              </div>
            )}
          </button>
        ) : (
          <div className="text-xs text-[var(--text-muted)]">No track loaded</div>
        )}
      </div>

      {/* Primary controls + scrub */}
      <div className="flex flex-1 max-w-[620px] flex-col items-center gap-1">
        <div className="flex items-center gap-3">
          <button
            type="button"
            onClick={() => audioEngine.skipMs(-5_000)}
            disabled={!playingTrack}
            aria-label="Seek backward 5 seconds"
            title="Back 5s"
            className="flex h-7 w-7 items-center justify-center rounded-full text-[var(--text-secondary)] transition hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-40"
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
          </button>

          <button
            type="button"
            onClick={() => void audioEngine.togglePlay(playingTrack)}
            disabled={!playingTrack}
            aria-label={player.isPlaying ? 'Pause' : 'Play'}
            data-testid="transport-play-toggle"
            className="flex h-9 w-9 items-center justify-center rounded-full bg-[var(--accent)] text-[var(--text-inverse)] transition hover:bg-[var(--accent-hover)] disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-[var(--border-focus)]"
          >
            {player.isPlaying ? (
              <Pause className="h-4 w-4 fill-current" aria-hidden="true" />
            ) : (
              <Play className="h-4 w-4 fill-current translate-x-0.5" aria-hidden="true" />
            )}
          </button>

          <button
            type="button"
            onClick={() => audioEngine.skipMs(5_000)}
            disabled={!playingTrack}
            aria-label="Seek forward 5 seconds"
            title="Forward 5s"
            className="flex h-7 w-7 items-center justify-center rounded-full text-[var(--text-secondary)] transition hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-40"
          >
            <RotateCw className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>

        <div className="flex w-full items-center gap-2.5 text-[11px] font-mono text-[var(--text-secondary)]">
          <span className="w-16 text-right tabular-nums" data-testid="transport-current-time">
            {formatClock(clampedPosMs)}
          </span>
          <input
            type="range"
            min={0}
            max={maxDurationMs}
            value={clampedPosMs}
            disabled={!playingTrack}
            onChange={(e) => audioEngine.seekMs(Number(e.target.value))}
            aria-label="Seek position"
            className="h-1.5 flex-1 cursor-pointer accent-[var(--accent)]"
          />
          <span className="w-16 tabular-nums text-[var(--text-muted)]">
            {formatClock(maxDurationMs)}
          </span>
        </div>
      </div>

      {/* Volume + rate */}
      <div className="flex w-[190px] items-center justify-end gap-2.5">
        <button
          type="button"
          onClick={cycleRate}
          aria-label={`Playback speed ${player.playbackRate}x`}
          className="rounded border border-[var(--border-subtle)] bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[11px] font-mono text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
        >
          {player.playbackRate}x
        </button>

        <button
          type="button"
          onClick={() => audioEngine.toggleMute()}
          aria-label={player.muted ? 'Unmute' : 'Mute'}
          className="flex h-7 w-7 items-center justify-center rounded text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
        >
          {player.muted || player.volume === 0 ? (
            <VolumeX className="h-4 w-4" aria-hidden="true" />
          ) : (
            <Volume2 className="h-4 w-4" aria-hidden="true" />
          )}
        </button>

        <input
          type="range"
          min={0}
          max={1}
          step={0.02}
          value={player.muted ? 0 : player.volume}
          onChange={(e) => audioEngine.setVolume(Number(e.target.value))}
          aria-label="Volume"
          className="h-1.5 w-20 cursor-pointer accent-[var(--accent)]"
        />
      </div>
    </footer>
  );
}
