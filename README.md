# Lyrics Embedder 4

Windows desktop studio for finding, editing, and embedding multi-layer synced and word-by-word lyrics into your local music library.

Built with Tauri v2 + Rust on the backend and React 19 + TypeScript + Tailwind CSS v4 on the frontend. It scans local folders, searches several lyric sources at once, lets you edit primary / translation / romanization layers while the track plays, and writes Poweramp-compatible lyrics tags or `.lrc` sidecars.

Repository: https://github.com/Sadaragavan/lyrics-embedder-rust

## Features

- **Library** — add folders, scan `.flac`, `.opus`, `.m4a`, `.mp3`, and `.wav` files, rescan or full-rescan, and browse tracks with their existing lyric state.
- **Discover** — run all enabled providers for a track, watch per-provider status chips update live, inspect each candidate's layers, link a YouTube Music video for better matching, and pick up a sibling `.lrc` sidecar when one exists.
- **Studio** — four views over the same document:
  - **Stage** — playback view with the active line anchored in place, inactive lines dimmed, and word-level lift for word-timed lyrics.
  - **Timeline** — row-by-row grid for editing line and word timings.
  - **Source** — raw LRC text editor.
  - **Discover** — provider search for the selected track.
- **Alignment Workbench** — align a candidate's translation or romanization rows against the primary layer before applying it. Applying is a single undoable step, and the workbench can be reopened from a column header.
- **Batch** — fetch and save lyrics across many tracks with progress and cancellation.
- **Removed lyrics** — blacklist bad candidates per track, review them, and restore them individually or all at once.
- **AI assistant** — translate or romanize lines through any OpenAI-compatible endpoint (base URL, model, and target language are configurable).
- **Drafts** — edits autosave as drafts per track, so nothing is lost before you write to the file.

## Providers

Providers are ordered by priority and can be toggled in Settings. Chips in Discover show live state, including a neutral "skipped" state when a provider was intentionally not dispatched.

| Provider | Enabled by default | Requirements |
| --- | --- | --- |
| `limusic` | No | A confirmed YouTube Music video ID linked to the track. Lookups are GET-only and send the video ID, title, artist, and length. |
| `netease` | No | NetEase sign-in (the stored `MUSIC_U` cookie is forwarded when present). |
| `qqmusic` | No | None. |
| `lyricsplus` | Yes | None. Uses multiple mirrors with failover. |
| `boidu` | Yes | Optional API key; base URL is configurable (defaults to `https://api.betterlyrics.org`). |
| `kugou` | Yes | None. |
| `musixmatch` | Yes | A token from Settings sign-in. Without one the provider is skipped neutrally instead of failing. |
| `unison` | Yes | None. |
| `lrclib` | Yes | None. |
| `ytmusic-lyrics` | Yes | YouTube Music sign-in. |
| `ytmusic-search` | No | YouTube Music sign-in. Used only to match videos, never as a lyric candidate source. |

Unreachable hosts fail fast: after a DNS, TCP connect, TLS, or timeout failure the adapter reports the error instead of cascading through secondary endpoints. Successful searches are cached for 12 hours; transient errors and neutral skips are never cached.

## Saving and tagging

- `.flac`, `.opus`, `.m4a`, and `.mp3` receive an embedded, Poweramp-compatible `LYRICS` tag written with `lofty`.
- `.wav` is never modified; lyrics are saved as a UTF-8 `.lrc` sidecar next to the file.
- Save modes: embedded, sidecar, or both.
- Word timestamps can be kept or dropped, and secondary `USLT` / freeform `LYRICS*` atoms can be stripped on write.
- An optional `.bak` backup can be created before overwriting.

Every save follows the same pipeline: authorize the path, check writability, unload the file from the player, copy to a temp file, write, re-read to verify, back up if enabled, rename atomically, restore `atime`/`mtime`, delete the draft, and update the stored layer record.

## Security

- API keys, tokens, and cookies stay in the Rust backend, encrypted with Windows DPAPI. The UI only ever receives boolean "has a secret" flags — plaintext secrets never reach the webview.
- Every audio path is authorized against the folders you added (canonicalized containment, extension allowlist, temp-file rejection) before it is read or written.
- Tauri v2 capability ACLs and a strict CSP are configured in `src-tauri/capabilities/default.json` and `src-tauri/tauri.conf.json`.
- YouTube Music sign-in opens a native WebView2 window; no remote debugging port is opened and no Google security checks are bypassed.

## Requirements

- Windows 10 or 11 with the WebView2 runtime
- Node.js 22.13 or newer (use a supported LTS release)
- pnpm for the Tauri build hooks
- Rust stable toolchain with the MSVC build tools

## Getting started

```bash
pnpm import
pnpm install
pnpm tauri dev
```

Build a release binary without bundling:

```bash
pnpm tauri:build
```

Build the NSIS installer:

```bash
pnpm tauri:bundle
```

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl`/`Cmd` + `K` | Toggle the command palette |
| `Esc` | Close the command palette |
| `Ctrl`/`Cmd` + `S` | Save lyrics for the selected track |
| `Ctrl`/`Cmd` + `Z` | Undo |
| `Ctrl`/`Cmd` + `Shift` + `Z` or `Ctrl`/`Cmd` + `Y` | Redo |
| `Space` | Play / pause |

Undo and redo are scoped to the Alignment Workbench while it is open.

## Verification

```bash
pnpm rust:clippy     # cargo clippy --all-targets -- -D warnings
pnpm rust:test       # cargo test
pnpm typecheck       # tsc --noEmit (app + node configs)
pnpm lint            # eslint
pnpm test            # vitest run
pnpm tauri build --no-bundle -- --offline
```

The Rust suite runs fully offline using loopback mock servers, closed ports, and temp folders; no test makes a real network call.

## Project layout

```
src-tauri/          Rust backend
  src/audio/        path authorization, save pipeline, tagging, media protocol
  src/auth/         WebView2 sign-in flows (YouTube Music, Musixmatch, NetEase)
  src/library/      folder scanning
  src/lyrics/       parsing, layer building, TTML, matching
  src/persistence/  atomic writes, DPAPI secrets, settings, drafts, layer records
  src/providers/    HTTP client, orchestrator, search cache, provider adapters
  src/services/     batch and AI services
src/renderer/       React app (features, stores, services, styles)
src/shared/         Types and pure logic shared by renderer and tests
tests/              Vitest suites for renderer and shared code
```

## License

MIT, as declared in `package.json`.
