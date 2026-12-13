import type { ProviderConfig, ProviderId } from './provider';

export type SaveMode = 'embedded' | 'sidecar' | 'both';

export type LyricTextSize = 'sm' | 'md' | 'lg';

export type ThemePreference = 'dark' | 'light' | 'system';

/** Persistent Stage visual look controls. */
export interface PlayerLookConfig {
  lyricScale: number;
  extraScale: number;
  motionEnabled: boolean;
}

export const DEFAULT_PLAYER_LOOK: Readonly<PlayerLookConfig> = {
  lyricScale: 1,
  extraScale: 1,
  motionEnabled: true,
};

/** Configuration for OpenAI-compatible AI translation and romanization. */
export interface AiSettings {
  baseUrl: string;
  model: string;
  targetLanguage: string;
}

export const DEFAULT_AI_SETTINGS: Readonly<AiSettings> = {
  baseUrl: 'https://api.openai.com/v1',
  model: 'gpt-4o-mini',
  targetLanguage: 'English',
};

export type AiTransformMode = 'translate' | 'romanize';

export interface AiTransformLineInput {
  index: number;
  text: string;
}

export interface AiTransformRequest {
  trackId: string;
  mode: AiTransformMode;
  targetLanguage?: string;
  lines: AiTransformLineInput[];
}

export interface AiTransformLineOutput {
  index: number;
  output: string;
}

export interface AiTransformResult {
  trackId: string;
  mode: AiTransformMode;
  lines: AiTransformLineOutput[];
}

export type PriorityFormat = 'word' | 'synced' | 'plain';

/** One row of the priority list: a source and one lyric format it can return. */
export interface PriorityEntry {
  provider: ProviderId;
  format: PriorityFormat;
}

export interface AppSettings {
  saveMode: SaveMode;
  keepWordTimestamps: boolean;
  includeLocalSidecar: boolean;
  defaultTextSize: LyricTextSize;
  durationToleranceSec: number;
  removeExtraLyricTags: boolean;
  createBackupOnWrite: boolean;
  useSecureDns: boolean;
  theme: ThemePreference;
  playerLook: PlayerLookConfig;
  providers: ProviderConfig[];
  /** Ranked source and format rows, best first. */
  priorityOrder?: PriorityEntry[];
  settingsVersion?: number;
  hasMusixmatchToken: boolean;
  hasBoiduApiKey: boolean;
  boiduBaseUrl: string;
  hasNeteaseCookie: boolean;
  hasAiApiKey: boolean;
  hasYtMusicCookies: boolean;
  ytMusicShowSignInPrompt: boolean;
  aiConfig: AiSettings;
}

export type SecretKeyName =
  | 'musixmatchToken'
  | 'boiduApiKey'
  | 'neteaseCookie'
  | 'aiApiKey'
  | 'ytMusicCookies';

export interface SecretsStatus {
  hasMusixmatchToken: boolean;
  hasBoiduApiKey: boolean;
  hasNeteaseCookie: boolean;
  hasAiApiKey: boolean;
  hasYtMusicCookies: boolean;
}
