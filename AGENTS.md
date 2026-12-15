# Agent Rules — Lyrics Embedder 4 (Rust + Tauri v2)

Tauri v2 + Rust + React 19 + TypeScript + Tailwind CSS v4 Windows desktop application that scans local music, searches synced and word-by-word lyrics across multiple sources, signs in cleanly to YouTube Music via Microsoft Edge WebView2, edits multi-layer lyrics during playback, and embeds Poweramp-compatible lyrics tags (`lofty`) or UTF-8 `.lrc` sidecars.

## Git

- Agents may commit and push their work, on a new branch if needed, without asking first.
- Never merge, reset, stash, force-push, or switch to another existing branch unless the user explicitly asks.

## Security

- Never print, log, or commit API keys, tokens, or cookies.
- Secrets and layer-role metadata stay in the Rust backend encrypted with Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`), and plaintext secrets never reach the React webview.
- Validate all Tauri command inputs and authorize every audio file path cleanly against user-added folders (`canonicalize` containment, extension allowlist, temp-pattern rejection).
- Keep strict Tauri v2 capability ACLs (`src-tauri/capabilities/default.json`) and hardened CSP (`src-tauri/tauri.conf.json`).
- YouTube Music Sign-In uses a native Tauri v2 `WebviewWindowBuilder` window on Edge WebView2 (`accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F`) with no remote debugging port and no Google security-check bypasses.

## Testing & Code Hygiene

- Never delete, skip, or weaken a test to make it pass.
- Never make real network calls in tests; use offline stubs, loopback mock servers, and temp folders only.
- Never add sleeps or reloads to hide a failure. Remove debug logs before finishing.
- Write all code in your own words.
- Keep `src/renderer/src/styles/theme.css` as the single color token source (no hex/rgb/hsl literals in renderer `.tsx` files).

## Audio, Saving & Tagging Rules

- Embed Poweramp-compatible `LYRICS` tags for `.flac`, `.opus`, `.m4a`, and `.mp3` (`lofty`), strip secondary `USLT` / freeform `LYRICS*` atoms when `removeExtraLyricTags` is enabled, and save `.wav` strictly as UTF-8 sibling `.lrc` sidecars without altering `.wav` audio bytes.
- Save pipeline order: path authorization -> writability check -> emit unload event -> temp copy -> write -> fresh re-read verification -> optional `.bak` backup -> atomic rename -> restore `atime`/`mtime` -> delete draft -> update encrypted layer record.

## Lyric Model, Stage & Alignment Rules

- Canonical role ordering: `primary`, `translation`, `romanization`, `extra`.
- Alignment engine margins: trailing words move down when `startMs - lagMs >= next.primaryTimeMs - 150`; leading words move up only when `startMs - lagMs < row.primaryTimeMs - 500`; median-lag compensation; default tolerance `300 ms`.
- The Alignment Workbench always opens before applying a candidate as `translation` or `romanization`, even for a perfect match (`"Looks right, apply"`), and is reopenable via column header `"Align"`. Applying is one undoable step.
- Stage view follows the Better Lyrics / `ytm-rs` layout: left-aligned, bold, line-height `1.333`, inactive lines opacity `0.3`, scale `0.95` + blur, active line anchored at `37%` height, romanization ~`53%` & translation ~`67%`, `♪` break markers, sung word lift/glow respecting `prefers-reduced-motion` and Look settings.
- Limusic lookups are GET-only (`LyricsEmbedder4/0.1.0 (lookup-only)`), enabled and ranked first within each lyric format by default (the user can switch it off or reorder it), require a valid YouTube video ID (`[A-Za-z0-9_-]{1,32}`) that the user confirmed or that batch matched (`lyrics/video_match.rs`; only sure matches are saved to the track, unsure ones go to Limusic alone and are held for review), and Settings must note `"needs a YouTube Music match"` and what each lookup sends (`video ID, title, artist, and length`).

## Reference Repository Rules

- Reference repositories (`limusic`, `ytm-rs`, `SongLyrics/*`) are strictly read-only. Never edit, build, run, or commit inside them.
- Learn protocols, wire formats, and Windows WebView2 behavior cleanly without copying code, comments, or names.
