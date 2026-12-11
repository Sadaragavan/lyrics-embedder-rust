import { createStore } from './createStore';

export interface PlayerState {
  activeTrackId: string | null;
  activeFilePath: string | null;
  isPlaying: boolean;
  currentTimeMs: number;
  durationMs: number;
  volume: number;
  muted: boolean;
  playbackRate: number;
  errorMessage: string | null;
}

export const playerStore = createStore<PlayerState>({
  activeTrackId: null,
  activeFilePath: null,
  isPlaying: false,
  currentTimeMs: 0,
  durationMs: 0,
  volume: 0.9,
  muted: false,
  playbackRate: 1,
  errorMessage: null,
});
