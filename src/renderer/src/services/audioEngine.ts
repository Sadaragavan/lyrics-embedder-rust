import type { TrackInfo } from '../../../shared/types';
import { playerStore } from '../stores/playerStore';
import { getElectronApi, reportClientLog } from './electronBridge';

class AudioEngineService {
  private audio: HTMLAudioElement | null = null;
  private rafId: number | null = null;
  private initialized = false;
  private unsubUnload: (() => void) | null = null;

  ensureInitialized(): void {
    if (this.initialized || typeof document === 'undefined') {
      return;
    }
    this.initialized = true;

    const audio = new Audio();
    audio.preload = 'metadata';
    audio.volume = playerStore.getState().volume;
    audio.muted = playerStore.getState().muted;
    audio.playbackRate = playerStore.getState().playbackRate;
    this.audio = audio;

    audio.addEventListener('loadedmetadata', () => {
      const durMs = Number.isFinite(audio.duration) ? Math.round(audio.duration * 1000) : 0;
      playerStore.setState((s) => ({ ...s, durationMs: durMs }));
    });

    audio.addEventListener('play', () => {
      playerStore.setState((s) => ({ ...s, isPlaying: true, errorMessage: null }));
      this.startTickLoop();
    });

    audio.addEventListener('pause', () => {
      this.stopTickLoop();
      playerStore.setState((s) => ({
        ...s,
        isPlaying: false,
        currentTimeMs: Math.round(audio.currentTime * 1000),
      }));
    });

    audio.addEventListener('ended', () => {
      this.stopTickLoop();
      playerStore.setState((s) => ({
        ...s,
        isPlaying: false,
        currentTimeMs: Math.round(audio.currentTime * 1000),
      }));
    });

    audio.addEventListener('timeupdate', () => {
      playerStore.setState((s) => ({
        ...s,
        currentTimeMs: Math.round(audio.currentTime * 1000),
      }));
    });

    audio.addEventListener('error', () => {
      this.stopTickLoop();
      const code = audio.error?.code;
      const reason =
        code === 1
          ? 'Playback aborted.'
          : code === 2
            ? 'Network or media protocol error loading track.'
            : code === 3
              ? 'Unable to decode audio track.'
              : code === 4
                ? 'Audio source format not supported or track missing.'
                : 'Unable to decode audio track.';
      reportClientLog(
        'error',
        'audio',
        `Audio element error code=${String(code ?? 'unknown')} activeTrackId=${String(playerStore.getState().activeTrackId ?? 'none')}`,
      );
      playerStore.setState((s) => ({
        ...s,
        isPlaying: false,
        errorMessage: reason,
      }));
    });

    try {
      this.unsubUnload = getElectronApi().onBeforeSaveUnload((filePath) => {
        void this.handleBeforeSaveUnload(filePath);
      });
    } catch {
      // Preload unavailable in standalone jsdom test prior to mock injection.
    }
  }

  dispose(): void {
    this.stopTickLoop();
    this.unsubUnload?.();
    this.unsubUnload = null;
    if (this.audio) {
      this.audio.pause();
      this.audio.removeAttribute('src');
      this.audio.load();
      this.audio = null;
    }
    this.initialized = false;
  }

  private startTickLoop(): void {
    if (this.rafId !== null || typeof requestAnimationFrame !== 'function') {
      return;
    }
    const tick = (): void => {
      if (!this.audio || this.audio.paused) {
        this.rafId = null;
        return;
      }
      const ms = Math.round(this.audio.currentTime * 1000);
      if (ms !== playerStore.getState().currentTimeMs) {
        playerStore.setState((s) => ({ ...s, currentTimeMs: ms }));
      }
      this.rafId = requestAnimationFrame(tick);
    };
    this.rafId = requestAnimationFrame(tick);
  }

  private stopTickLoop(): void {
    if (this.rafId !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
  }

  async loadTrack(track: TrackInfo, autoplay = false): Promise<void> {
    this.ensureInitialized();
    const audio = this.audio;
    const url = getElectronApi().getTrackMediaUrl(track.id);
    const metaDurMs = track.metadata.durationSec > 0 ? Math.round(track.metadata.durationSec * 1000) : 0;

    playerStore.setState((s) => ({
      ...s,
      activeTrackId: track.id,
      activeFilePath: track.filePath,
      currentTimeMs: 0,
      durationMs: metaDurMs,
      isPlaying: false,
      errorMessage: null,
    }));

    if (audio) {
      audio.src = url;
      audio.load();
      if (autoplay) {
        try {
          await audio.play();
        } catch (err) {
          const isAbort = err instanceof Error && err.name === 'AbortError';
          if (!isAbort) {
            const detail = err instanceof Error ? err.message : String(err);
            reportClientLog('warn', 'audio', `audio.play() rejected on loadTrack: ${detail}`);
            playerStore.setState((s) => ({
              ...s,
              isPlaying: false,
              errorMessage: s.errorMessage ?? 'Playback could not start for this track.',
            }));
          }
        }
      }
    }
  }

  async playTrack(track: TrackInfo): Promise<void> {
    if (
      playerStore.getState().activeTrackId !== track.id ||
      !this.audio?.src ||
      this.audio?.error
    ) {
      await this.loadTrack(track, true);
      return;
    }
    await this.play();
  }

  async play(): Promise<void> {
    this.ensureInitialized();
    if (!this.audio) return;
    try {
      await this.audio.play();
    } catch (err) {
      const detail = err instanceof Error ? err.message : String(err);
      reportClientLog('warn', 'audio', `audio.play() rejected: ${detail}`);
      playerStore.setState((s) => ({
        ...s,
        isPlaying: false,
        errorMessage: s.errorMessage ?? 'Playback could not start for this track.',
      }));
    }
  }

  pause(): void {
    this.audio?.pause();
    playerStore.setState((s) => ({ ...s, isPlaying: false }));
  }

  async togglePlay(selectedTrack?: TrackInfo | null): Promise<void> {
    const state = playerStore.getState();
    if (state.isPlaying) {
      this.pause();
      return;
    }
    if (
      selectedTrack &&
      (state.activeTrackId !== selectedTrack.id || !this.audio?.src || this.audio?.error)
    ) {
      await this.loadTrack(selectedTrack, true);
      return;
    }
    await this.play();
  }

  seekMs(targetMs: number): void {
    const dur = playerStore.getState().durationMs;
    const clamped = Math.max(0, dur > 0 ? Math.min(dur, targetMs) : targetMs);
    if (this.audio) {
      this.audio.currentTime = clamped / 1000;
    }
    playerStore.setState((s) => ({ ...s, currentTimeMs: Math.round(clamped) }));
  }

  skipMs(deltaMs: number): void {
    this.seekMs(playerStore.getState().currentTimeMs + deltaMs);
  }

  setVolume(volume: number): void {
    const clamped = Math.max(0, Math.min(1, volume));
    if (this.audio) {
      this.audio.volume = clamped;
      this.audio.muted = clamped === 0 ? true : playerStore.getState().muted;
    }
    playerStore.setState((s) => ({ ...s, volume: clamped }));
  }

  toggleMute(): void {
    const nextMuted = !playerStore.getState().muted;
    if (this.audio) {
      this.audio.muted = nextMuted;
    }
    playerStore.setState((s) => ({ ...s, muted: nextMuted }));
  }

  setPlaybackRate(rate: number): void {
    const clamped = Math.max(0.5, Math.min(2, rate));
    if (this.audio) {
      this.audio.playbackRate = clamped;
    }
    playerStore.setState((s) => ({ ...s, playbackRate: clamped }));
  }

  private async handleBeforeSaveUnload(filePath: string): Promise<void> {
    const curPath = playerStore.getState().activeFilePath;
    if (curPath && curPath.toLowerCase() === filePath.toLowerCase() && this.audio) {
      this.stopTickLoop();
      this.audio.pause();
      this.audio.removeAttribute('src');
      this.audio.load();
      playerStore.setState((s) => ({ ...s, isPlaying: false }));
    }
    try {
      await getElectronApi().ackSaveUnload(filePath);
    } catch {
      // Ignore ack failure during teardown.
    }
  }
}

export const audioEngine = new AudioEngineService();
