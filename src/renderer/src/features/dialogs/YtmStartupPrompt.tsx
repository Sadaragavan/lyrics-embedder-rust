import { useEffect, useState } from 'react';
import { ExternalLink, ShieldCheck, X } from 'lucide-react';
import { getElectronApi, reportClientLog } from '../../services/electronBridge';
import { useStore } from '../../stores/createStore';
import {
  addToast,
  setSettingsSnapshot,
  setYtmPromptOpen,
  uiStore,
} from '../../stores/uiStore';

/** First-launch / optional prompt inviting YouTube Music browser sign-in without bypassing Google checks. */
export function YtmStartupPrompt() {
  const open = useStore(uiStore, (s) => s.ytmPromptOpen);
  const settings = useStore(uiStore, (s) => s.settings);

  const [signingIn, setSigningIn] = useState(false);
  const [dontShowAgain, setDontShowAgain] = useState(false);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent): void => {
      if (e.key === 'Escape' && !signingIn) {
        e.preventDefault();
        setYtmPromptOpen(false);
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [open, signingIn]);

  if (!open || settings.hasYtMusicCookies) {
    return null;
  }

  const persistHideIfChecked = async (): Promise<void> => {
    if (!dontShowAgain) return;
    await getElectronApi().ytMusicSetShowPrompt(false);
    setSettingsSnapshot({ ...settings, ytMusicShowSignInPrompt: false });
  };

  const handleDismiss = async (): Promise<void> => {
    await persistHideIfChecked();
    setYtmPromptOpen(false);
  };

  const handleSignIn = async (): Promise<void> => {
    setSigningIn(true);
    try {
      await persistHideIfChecked();
      const res = await getElectronApi().ytMusicSignIn();
      setSettingsSnapshot(res.settings);
      if (res.signedIn) {
        addToast('success', 'Signed in to YouTube Music');
        setYtmPromptOpen(false);
      } else {
        addToast('warning', 'YouTube Music sign-in canceled or incomplete');
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      reportClientLog('error', 'ytm-ui', `Startup prompt sign-in error: ${msg}`);
      addToast('error', 'YouTube Music sign-in failed', msg);
    } finally {
      setSigningIn(false);
    }
  };

  const handleCancelSignIn = async (): Promise<void> => {
    await getElectronApi().ytMusicCancelSignIn();
    setSigningIn(false);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="YouTube Music Sign-In"
      data-testid="ytm-startup-prompt"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[var(--bg-overlay)] p-4"
    >
      <div className="w-full max-w-md rounded-xl border border-[var(--border-strong)] bg-[var(--bg-surface)] p-5 shadow-[var(--shadow-modal)]">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-[var(--text-primary)]">
            <ShieldCheck className="h-4 w-4 shrink-0 text-[var(--accent)]" aria-hidden="true" />
            <span>Sign in to YouTube Music (Optional)</span>
          </div>
          {!signingIn && (
            <button
              type="button"
              onClick={() => void handleDismiss()}
              aria-label="Close sign-in prompt"
              className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
            >
              <X className="h-4 w-4" aria-hidden="true" />
            </button>
          )}
        </div>

        <p className="mt-2.5 text-xs leading-5 text-[var(--text-secondary)]">
          Sign in inside a secure Windows Edge WebView2 window to unlock personal YouTube Music
          search and synced lyrics. Cookies remain encrypted on disk via Windows DPAPI and are never
          logged or exposed.
        </p>

        <label className="mt-3 flex items-center gap-2 text-xs text-[var(--text-secondary)]">
          <input
            type="checkbox"
            checked={dontShowAgain}
            onChange={(e) => setDontShowAgain(e.target.checked)}
            className="accent-[var(--accent)]"
          />
          <span>Don&apos;t show this prompt again</span>
        </label>

        <div className="mt-4 flex justify-end gap-2">
          {signingIn ? (
            <button
              type="button"
              onClick={() => void handleCancelSignIn()}
              className="rounded-md border border-[var(--border-strong)] px-3 py-1.5 text-xs font-medium text-[var(--status-error)] hover:bg-[var(--status-error-soft)]"
            >
              Cancel Sign-In
            </button>
          ) : (
            <button
              type="button"
              onClick={() => void handleDismiss()}
              className="rounded-md border border-[var(--border-strong)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              Not Now
            </button>
          )}

          <button
            type="button"
            disabled={signingIn}
            onClick={() => void handleSignIn()}
            data-testid="ytm-prompt-signin-btn"
            className="inline-flex items-center gap-1.5 rounded-md bg-[var(--accent)] px-3.5 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)] disabled:opacity-50"
          >
            <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{signingIn ? 'Waiting for Browser...' : 'Sign in with Browser'}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
