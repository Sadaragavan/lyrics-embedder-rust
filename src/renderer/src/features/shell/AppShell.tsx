import { AlertTriangle, X } from 'lucide-react';
import { useStore } from '../../stores/createStore';
import { getSelectedTrack, libraryStore } from '../../stores/libraryStore';
import { setLayerWarning, uiStore } from '../../stores/uiStore';
import { BatchWorkspace } from '../batch/BatchWorkspace';
import { YtmStartupPrompt } from '../dialogs/YtmStartupPrompt';
import { DiscoveryWorkspace } from '../discover/DiscoveryWorkspace';
import { AiAssistantDrawer } from '../drawers/AiAssistantDrawer';
import { TagInspectorDrawer } from '../drawers/TagInspectorDrawer';
import { LibrarySidebar } from '../library/LibrarySidebar';
import { RemovedLyricsWorkspace } from '../removed/RemovedLyricsWorkspace';
import { SettingsWorkspace } from '../settings/SettingsWorkspace';
import { RawLrcEditor } from '../studio/RawLrcEditor';
import { SyncedStage } from '../studio/SyncedStage';
import { TimelineGrid } from '../studio/TimelineGrid';
import { TrackHeader } from '../studio/TrackHeader';
import { AlignmentWorkbench } from '../workbench/AlignmentWorkbench';
import { ActivityRail } from './ActivityRail';
import { CommandPalette } from './CommandPalette';
import { TitleBar } from './TitleBar';
import { ToastHost } from './ToastHost';
import { TransportBar } from './TransportBar';

/** Primary Studio shell unifying TitleBar, ActivityRail, LibrarySidebar, active Workspace, drawers, and TransportBar. */
export function AppShell() {
  const activeTab = useStore(uiStore, (s) => s.activityTab);
  const studioMode = useStore(uiStore, (s) => s.studioMode);
  const layerWarning = useStore(uiStore, (s) => s.layerWarning);
  const lib = useStore(libraryStore);
  const selectedTrack = getSelectedTrack(lib);

  return (
    <div
      className="flex h-screen w-screen flex-col overflow-hidden bg-[var(--bg-app)] text-[var(--text-primary)]"
      data-testid="app-shell"
    >
      <TitleBar />

      {layerWarning && (
        <div
          role="alert"
          className="flex items-center justify-between border-b border-[var(--border-subtle)] bg-[var(--status-warn-soft)] px-4 py-1.5 text-xs text-[var(--status-warn)]"
        >
          <div className="flex items-center gap-2">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span className="font-medium">{layerWarning.message}</span>
            {layerWarning.detail && <span className="opacity-80">— {layerWarning.detail}</span>}
          </div>
          <button
            type="button"
            onClick={() => setLayerWarning(null)}
            aria-label="Dismiss warning"
            className="hover:opacity-80"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      )}

      <div className="flex min-h-0 flex-1 overflow-hidden">
        <ActivityRail />
        <LibrarySidebar />

        <main className="flex min-w-0 flex-1 flex-col overflow-hidden bg-[var(--bg-app)]">
          {activeTab === 'studio' && (
            <div className="flex h-full flex-col overflow-hidden">
              {selectedTrack ? (
                <>
                  <TrackHeader track={selectedTrack} />
                  <div className="flex min-h-0 flex-1 overflow-hidden">
                    <div
                      className="min-w-0 flex-1 overflow-hidden"
                      data-testid={`studio-panel-${studioMode}`}
                    >
                      {studioMode === 'stage' && <SyncedStage track={selectedTrack} />}
                      {studioMode === 'timeline' && <TimelineGrid track={selectedTrack} />}
                      {studioMode === 'source' && <RawLrcEditor track={selectedTrack} />}
                      {studioMode === 'discover' && <DiscoveryWorkspace track={selectedTrack} />}
                    </div>

                    <AiAssistantDrawer key={selectedTrack.id} track={selectedTrack} />
                    <TagInspectorDrawer track={selectedTrack} />
                  </div>
                </>
              ) : (
                <div className="flex flex-1 flex-col items-center justify-center px-6 text-center">
                  <p className="text-sm font-medium text-[var(--text-secondary)]">
                    Select a track from the Library sidebar to preview or edit lyrics.
                  </p>
                </div>
              )}
            </div>
          )}

          {activeTab === 'batch' && <BatchWorkspace />}
          {activeTab === 'removed' && <RemovedLyricsWorkspace />}
          {activeTab === 'settings' && <SettingsWorkspace />}
        </main>
      </div>

      {selectedTrack && <AlignmentWorkbench track={selectedTrack} />}
      <YtmStartupPrompt />
      <TransportBar />
      <CommandPalette />
      <ToastHost />
    </div>
  );
}
