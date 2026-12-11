import { useMemo, useState } from 'react';
import { Check, ExternalLink, Layers, Sparkles } from 'lucide-react';
import { getCandidateLayerColumns } from '../../../../shared/alignment';
import { extractLineRoles, serializeLyrics } from '../../../../shared/lyrics';
import type {
  CandidateLayerColumn,
  ProviderSearchCandidate,
  TrackInfo,
} from '../../../../shared/types';
import { draftAutosaver } from '../../services/draftAutosaver';
import {
  openAlignmentWorkbench,
  updateTrackLyrics,
} from '../../stores/editorStore';
import { addToast, setStudioMode } from '../../stores/uiStore';

export interface CandidateInspectorProps {
  track: TrackInfo;
  candidate: ProviderSearchCandidate;
}

function getColumnForRole(
  columns: readonly CandidateLayerColumn[],
  role: 'translation' | 'romanization',
): CandidateLayerColumn | undefined {
  return (
    columns.find((c) => c.suggestedRole === role) ??
    columns.find((c) => c.suggestedRole === 'primary') ??
    columns[0]
  );
}

/** Detail pane comparing candidate metadata, multi-layer columns, and full/layer apply triggers. */
export function CandidateInspector({ track, candidate }: CandidateInspectorProps) {
  const columns = useMemo(() => getCandidateLayerColumns(candidate), [candidate]);
  const [selectedColId, setSelectedColId] = useState<string>(columns[0]?.id ?? 'primary');

  const activeCol = columns.find((c) => c.id === selectedColId) ?? columns[0];

  const handleReplaceFull = (): void => {
    const cleanRaw = serializeLyrics(candidate.document, { keepWordTimestamps: true });
    updateTrackLyrics(track, cleanRaw, {
      lineRoles: extractLineRoles(candidate.document),
      pushHistory: true,
    });
    draftAutosaver.scheduleTrackSave(track.id);
    addToast('success', 'Replaced lyrics', candidate.attribution?.displayName ?? candidate.provider);
    setStudioMode('timeline');
  };

  const handleApplyLayerViaWorkbench = (targetRole: 'translation' | 'romanization'): void => {
    const sourceCol = getColumnForRole(columns, targetRole);
    const incomingRaw = sourceCol ? sourceCol.rawLyrics : candidate.rawLyrics;
    const incomingLabel = `${candidate.attribution?.displayName ?? candidate.provider} (${sourceCol?.label ?? targetRole})`;

    openAlignmentWorkbench({
      trackId: track.id,
      targetRole,
      incomingRaw,
      incomingLabel,
      returnToDiscover: true,
    });
  };

  return (
    <div
      data-testid="candidate-inspector"
      className="flex h-full flex-col overflow-hidden bg-[var(--bg-surface)]"
    >
      {/* Metadata Header */}
      <div className="border-b border-[var(--border-subtle)] px-4 py-3">
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0">
            <h2 className="truncate text-sm font-semibold text-[var(--text-primary)]">
              {candidate.title}
            </h2>
            <p className="truncate text-xs text-[var(--text-secondary)]">
              {candidate.artist}
              {candidate.album ? ` · ${candidate.album}` : ''}
              {candidate.durationSec !== null ? ` · ${candidate.durationSec}s` : ''}
            </p>
          </div>
          {candidate.sourceUrl && (
            <a
              href={candidate.sourceUrl}
              target="_blank"
              rel="noreferrer"
              className="inline-flex shrink-0 items-center gap-1 rounded border border-[var(--border-subtle)] px-2 py-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--accent)]"
            >
              <span>Source</span>
              <ExternalLink className="h-3 w-3" aria-hidden="true" />
            </a>
          )}
        </div>

        <div className="mt-2 flex flex-wrap items-center gap-1.5 text-[11px]">
          <span className="rounded bg-[var(--accent-soft)] px-2 py-0.5 font-medium text-[var(--accent)]">
            {candidate.attribution?.displayName ?? candidate.provider}
          </span>
          <span className="rounded bg-[var(--bg-elevated)] px-2 py-0.5 uppercase font-mono text-[var(--text-secondary)]">
            {candidate.lyricType}
          </span>
          {candidate.durationDiffSec !== null && (
            <span className="rounded bg-[var(--bg-elevated)] px-2 py-0.5 text-[var(--text-muted)]">
              Diff: {candidate.durationDiffSec}s
            </span>
          )}
          {candidate.checkReasons.map((reason) => (
            <span
              key={reason}
              className="rounded bg-[var(--status-warn-soft)] px-2 py-0.5 text-[var(--status-warn)]"
            >
              {reason}
            </span>
          ))}
        </div>

        {/* Apply Buttons */}
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={handleReplaceFull}
            data-testid="apply-full-candidate-btn"
            className="inline-flex items-center gap-1.5 rounded-md bg-[var(--accent)] px-3 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
          >
            <Check className="h-3.5 w-3.5" aria-hidden="true" />
            <span>Replace All Lyrics</span>
          </button>

          <button
            type="button"
            onClick={() => handleApplyLayerViaWorkbench('translation')}
            data-testid="apply-as-translation-btn"
            className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-elevated)] px-3 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
          >
            <Layers className="h-3.5 w-3.5 text-[var(--role-translation)]" aria-hidden="true" />
            <span>Apply as Translation...</span>
          </button>

          <button
            type="button"
            onClick={() => handleApplyLayerViaWorkbench('romanization')}
            data-testid="apply-as-romanization-btn"
            className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-elevated)] px-3 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
          >
            <Sparkles className="h-3.5 w-3.5 text-[var(--role-romanization)]" aria-hidden="true" />
            <span>Apply as Romanization...</span>
          </button>
        </div>
      </div>

      {/* Column selector tabs */}
      {columns.length > 1 && (
        <div className="flex items-center gap-1 border-b border-[var(--border-subtle)] bg-[var(--bg-elevated)] px-4 py-1.5">
          {columns.map((col) => (
            <button
              key={col.id}
              type="button"
              onClick={() => setSelectedColId(col.id)}
              className={`rounded px-2 py-0.5 text-xs font-medium transition ${
                activeCol?.id === col.id
                  ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                  : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
              }`}
            >
              {col.label} ({col.suggestedRole})
            </button>
          ))}
        </div>
      )}

      {/* Raw Preview */}
      <pre className="flex-1 overflow-auto p-4 font-mono text-xs leading-6 text-[var(--text-primary)] whitespace-pre-wrap">
        {activeCol?.rawLyrics ?? candidate.rawLyrics}
      </pre>
    </div>
  );
}
