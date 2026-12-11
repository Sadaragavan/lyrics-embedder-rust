import { FileAudio, Lock, Tag, Video, X } from 'lucide-react';
import type { TrackInfo } from '../../../../shared/types';
import { useStore } from '../../stores/createStore';
import { setActiveDrawer, uiStore } from '../../stores/uiStore';

export interface TagInspectorDrawerProps {
  track: TrackInfo;
}

/** Right drawer inspecting embedded TagLib audio tags, extra lyric atoms, sidecar status, and file permissions. */
export function TagInspectorDrawer({ track }: TagInspectorDrawerProps) {
  const activeDrawer = useStore(uiStore, (s) => s.activeDrawer);
  const removeExtraLyricTags = useStore(uiStore, (s) => s.settings.removeExtraLyricTags);

  if (activeDrawer !== 'tags') {
    return null;
  }

  return (
    <aside
      aria-label="Tag & File Inspector"
      data-testid="tag-inspector-drawer"
      className="flex w-80 shrink-0 flex-col border-l border-[var(--border-subtle)] bg-[var(--bg-surface)]"
    >
      <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
        <div className="flex items-center gap-2 text-xs font-semibold text-[var(--text-primary)]">
          <Tag className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
          <span>Tag &amp; File Inspector</span>
        </div>
        <button
          type="button"
          onClick={() => setActiveDrawer('none')}
          aria-label="Close Tag Inspector"
          className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      <div className="flex-1 space-y-4 overflow-y-auto p-4 text-xs">
        <section className="space-y-1.5">
          <div className="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wide text-[var(--text-secondary)]">
            <FileAudio className="h-3.5 w-3.5" aria-hidden="true" />
            <span>Audio Metadata</span>
          </div>
          <dl className="grid grid-cols-3 gap-y-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] p-2.5 text-[11px]">
            <dt className="text-[var(--text-muted)]">Title</dt>
            <dd className="col-span-2 truncate text-[var(--text-primary)]">
              {track.metadata.title || '—'}
            </dd>
            <dt className="text-[var(--text-muted)]">Artist</dt>
            <dd className="col-span-2 truncate text-[var(--text-primary)]">
              {track.metadata.artist || '—'}
            </dd>
            <dt className="text-[var(--text-muted)]">Album</dt>
            <dd className="col-span-2 truncate text-[var(--text-primary)]">
              {track.metadata.album || '—'}
            </dd>
            <dt className="text-[var(--text-muted)]">Duration</dt>
            <dd className="col-span-2 font-mono text-[var(--text-primary)]">
              {track.metadata.durationSec > 0 ? `${track.metadata.durationSec.toFixed(1)}s` : '—'}
            </dd>
            <dt className="text-[var(--text-muted)]">Format</dt>
            <dd className="col-span-2 font-mono uppercase text-[var(--text-primary)]">
              {track.format} ({Math.round(track.fileSizeBytes / 1024)} KB)
            </dd>
          </dl>
        </section>

        <section className="space-y-1.5">
          <div className="text-[11px] font-semibold uppercase tracking-wide text-[var(--text-secondary)]">
            File Path &amp; Sidecar
          </div>
          <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] p-2.5 space-y-1.5 break-all font-mono text-[10px] text-[var(--text-secondary)]">
            <div>{track.filePath}</div>
            {track.sidecarLrcPath && (
              <div className="text-[var(--accent)]">Sidecar: {track.sidecarLrcPath}</div>
            )}
            {track.isReadOnly && (
              <div className="flex items-center gap-1 text-[var(--status-warn)] font-sans text-[11px]">
                <Lock className="h-3 w-3" aria-hidden="true" />
                <span>File is read-only on disk</span>
              </div>
            )}
            {track.format === 'wav' && (
              <div className="text-[var(--status-warn)] font-sans text-[11px]">
                WAV writes strictly as UTF-8 .lrc sidecars for Poweramp compatibility.
              </div>
            )}
          </div>
        </section>

        {track.youtubeVideoId && (
          <section className="space-y-1">
            <div className="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wide text-[var(--text-secondary)]">
              <Video className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Linked YouTube Music Video</span>
            </div>
            <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] p-2.5 font-mono text-[11px] text-[var(--accent)]">
              {track.youtubeVideoId} ({track.youtubeMatchConfidence ?? 'linked'})
            </div>
          </section>
        )}

        <section className="space-y-1.5">
          <div className="flex items-center justify-between text-[11px] font-semibold uppercase tracking-wide text-[var(--text-secondary)]">
            <span>Extra Lyric Tags ({track.extraLyricTags.length})</span>
            <span className="text-[10px] font-normal text-[var(--text-muted)]">
              {removeExtraLyricTags ? 'Cleared on save' : 'Preserved on save'}
            </span>
          </div>

          {track.extraLyricTags.length === 0 ? (
            <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] p-2.5 text-[11px] text-[var(--text-muted)]">
              No secondary USLT or alternate LYRICS atoms detected.
            </div>
          ) : (
            <div className="space-y-1.5">
              {track.extraLyricTags.map((tag, idx) => (
                <div
                  key={`${tag.key}-${idx}`}
                  className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] p-2.5 space-y-1"
                >
                  <div className="font-mono text-[10px] font-semibold text-[var(--accent)]">
                    {tag.key}
                  </div>
                  <div className="max-h-20 overflow-y-auto font-mono text-[10px] text-[var(--text-secondary)] whitespace-pre-wrap">
                    {tag.value}
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>
    </aside>
  );
}
