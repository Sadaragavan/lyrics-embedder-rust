import type {
  PriorityEntry,
  PriorityFormat,
  ProviderConfig,
  ProviderId,
} from '../../../../shared/types';

export const PROVIDER_LABELS: Record<ProviderId, string> = {
  limusic: 'Limusic',
  lrclib: 'LRCLIB',
  boidu: 'Boidu Lyrics',
  unison: 'Unison',
  lyricsplus: 'LyricsPlus',
  netease: 'NetEase Cloud Music',
  qqmusic: 'QQ Music',
  kugou: 'Kugou',
  musixmatch: 'Musixmatch',
  'ytmusic-lyrics': 'YouTube Music Lyrics',
  'ytmusic-search': 'YouTube Music Video Search',
};

/** Limusic's note also carries its privacy disclosure. */
export const PROVIDER_AVAILABILITY: Record<ProviderId, string> = {
  limusic:
    'Always on. Each lookup needs a YouTube Music match and sends video ID, title, artist, and length (GET lookup-only).',
  lrclib: 'Synced and plain lyrics. No sign-in.',
  boidu: 'Word-by-word and synced. No sign-in for songs it has already cached.',
  unison: 'Community lyrics. No sign-in.',
  lyricsplus: 'Word-by-word and synced. No sign-in; uses public mirrors.',
  netease:
    'Blocked in some regions. Switched off automatically if it cannot be reached. Sign-in optional.',
  qqmusic:
    'Blocked in some regions. Switched off automatically if it cannot be reached. No sign-in.',
  kugou: 'Word-by-word, synced and plain. No sign-in.',
  musixmatch: 'Coming soon. Musixmatch is currently refusing this app’s requests.',
  'ytmusic-lyrics': 'Synced and plain. Sign-in optional.',
  'ytmusic-search': 'Finds videos to match against; not a lyric source.',
};

export const FORMAT_LABELS: Record<PriorityFormat, string> = {
  word: 'Word-by-word',
  synced: 'Synced',
  plain: 'Plain',
};

export const isAlwaysOn = (id: ProviderId): boolean => id === 'limusic';
export const isComingSoon = (id: ProviderId): boolean => id === 'musixmatch';
export const isRegional = (id: ProviderId): boolean => id === 'netease' || id === 'qqmusic';

const FORMATS: readonly PriorityFormat[] = ['word', 'synced', 'plain'];

/** Mirrors `provider_has_format` in the Rust settings store. */
function hasFormat(id: ProviderId, format: PriorityFormat): boolean {
  if (id === 'ytmusic-search') return false;
  if (format === 'word') return id !== 'lrclib' && id !== 'ytmusic-lyrics';
  if (format === 'plain') return id !== 'lyricsplus' && id !== 'boidu';
  return true;
}

/** Keeps each Limusic row ahead of every other row of the same format. */
export function pinAlwaysOnRows(rows: readonly PriorityEntry[]): PriorityEntry[] {
  const next = rows.filter((r) => !isAlwaysOn(r.provider));
  for (const format of FORMATS) {
    const pinned = rows.find((r) => isAlwaysOn(r.provider) && r.format === format);
    if (!pinned) continue;
    const at = next.findIndex((r) => r.format === format);
    next.splice(at < 0 ? next.length : at, 0, pinned);
  }
  return next;
}

/** The saved priority list, or one derived from the provider order when none is saved. */
export function resolvePriorityOrder(
  saved: readonly PriorityEntry[] | undefined,
  providers: readonly ProviderConfig[],
): PriorityEntry[] {
  if (saved && saved.length > 0) return [...saved];
  return pinAlwaysOnRows(
    FORMATS.flatMap((format) =>
      providers
        .filter((p) => hasFormat(p.id, format))
        .map((p) => ({ provider: p.id, format })),
    ),
  );
}
