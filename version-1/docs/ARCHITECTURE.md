# Architecture

Launched is a Cargo workspace with two crates.

| Crate | Role |
| --- | --- |
| `launched-core` | Everything that is not drawing: database, detection, classification, deep scan, launching, process tracking, metadata, file watching. No UI dependency, fully unit-tested. |
| `launched-app` | The `launched.exe` binary: egui/eframe UI, window chrome, tray, gamepad, Discord presence, and the glue between UI and `launched-core`. |

## UI framework evaluation

The brief asked for a modern, GPU-accelerated, Rust-native toolkit chosen after evaluation.

| Toolkit | Verdict |
| --- | --- |
| **egui / eframe (glow)** | **Chosen.** Immediate-mode, GPU-rendered through OpenGL, pure Rust, small dependency footprint, trivially custom-painted (poster cards, gradients, animated progress, custom title bar). A repaint is only requested when something changes, so idle CPU stays near zero. Weakness: no native widgets or screen-reader integration beyond AccessKit basics. |
| iced | Retained, Elm-style, also GPU-rendered (wgpu). Pleasant architecture, but virtualised lists with custom-painted rows and per-frame animation need more scaffolding, and the dependency tree is heavier. |
| Slint | Declarative with its own DSL. Excellent for conventional forms; the DSL and licensing (GPL / royalty-free / commercial) add friction for an MIT project whose UI is mostly custom-drawn. |
| GPUI | Very fast, but tied to the Zed ecosystem, git-only dependencies and a moving API; not suitable for a project that must build reliably on CI. |

egui is pinned to `0.31.1` and `tray-icon` to `0.27.0` so that releases build reproducibly.

## Threads and data flow

```
 UI thread (egui)  <----  crossbeam channel (Msg)  <----  worker threads
        |                                                   |- quick scan (detectors run in parallel)
        |  Action queue, applied at end of frame            |- deep scan + flusher (ingests every 400 ms)
        v                                                   |- process tracker (polls 1.5 s active / 6 s idle)
   SQLite (UI thread connection)                            |- metadata service (throttled, backs off offline)
                                                            |- file watcher (notify, 4 s debounce) + drive poll
                                                            |- art decoder pool (3 threads)
                                                            `- gamepad (gilrs), tray, Discord IPC
```

* No async runtime: the workloads are blocking I/O on a handful of long-lived threads, so plain threads and channels are simpler and lighter than tokio.
* The UI never blocks on disk or network. Images are decoded on a worker pool and uploaded when ready, with LRU caps per artwork kind.
* Pages push `Action` values; they are applied after the frame, which keeps borrow scopes simple and makes every user-visible operation a single, testable function.
* Each worker opens its own SQLite connection (WAL mode), so scans and metadata never stall the UI.
* The window can be hidden to the tray, and eframe stops calling `update` for a hidden window. Everything that must keep working then (process tracking, session recording, scans, tray menu) lives on worker threads; the tray uses Win32 `ShowWindow` to bring the window back.

## Detection pipeline

1. **Quick scan.** One detector per platform (Steam, Epic, GOG, Xbox, Ubisoft, EA, Battle.net, Rockstar, Riot, Amazon, itch.io, emulator ROM folders) plus generic registry (uninstall keys), Start Menu / Desktop shortcut and watched-folder detectors. Detectors run in parallel inside `catch_unwind`, so a malformed manifest in one cannot take down the scan.
2. **Classifier.** Every non-platform candidate is scored (engine signatures such as Unity / Unreal / GOG info files / Ren'Py, publisher metadata, executable size, location, negative signals such as installers and launcher executables). `>= 0.70` is added, `0.40 - 0.70` goes to the **review queue**, below that is dropped.
3. **Deep scan.** Walks chosen drives or folders on a worker pool: skips reparse points (junction-loop safe), system and launcher-library folders, user exclusions and already-known game roots; caches per-directory results by path and modification time so repeat scans are fast; honours pause and cancel; reports folders checked, candidates, cache hits, elapsed and an ETA derived from top-level-folder progress.
4. **Deduplication.** (platform, external id) first, then same install directory, then same executable. A genuinely separate install of the same title (for example Steam and Epic) is attached to one game entry as a second install with a chooser, never merged destructively. Games the user removed stay removed.

## Persistence

SQLite (bundled, WAL). Schema v1: `games`, `installs`, `tags`, `collections`, `collection_games`, `sessions`, `scans`, `exclusions`, `scan_roots`, `scan_cache`, `meta_cache`, `settings`. A database that fails its integrity check is moved aside as `library.db.corrupt-<timestamp>` and a fresh one is created. Backups use `VACUUM INTO` and are validated before restore.

## Launching and tracking

* Platform games launch through their own protocol URI (`steam://rungameid/…`, `com.epicgames.launcher://…`, `battlenet://…`, AppX activation) or launcher executable; standalone games start their executable directly. Elevation is requested only if Windows reports the program requires it.
* All URIs pass a protocol allow-list and all paths are validated before any launch.
* The tracker matches running processes against the install directory / executable (and descendants), so state follows the actual game process, not the launcher: Launching, Running, Closing, Not running. Sessions shorter than five seconds are ignored.

## Metadata

Local first (Steam's own library cache, no network), then Steam's public store API and CDN, then SteamGridDB only if the user supplies a key. Non-Steam titles need an exact normalised-title match. Everything is cached, throttled (one request per 1.3 s) and paused for two minutes after a network failure; the queue refills from the database afterwards. Nothing is fabricated: games without a match keep a neutral placeholder cover and no description.

## Security posture

* Never deletes or modifies game files; removal only edits Launched's own database.
* Runs as the current user; no service, no admin requirement.
* The SteamGridDB key is stored locally and is excluded from exports. The only outbound HTTP User-Agent is the generic `Launched-GameLauncher`.
* Launch commands come from the database, are validated, and are never passed through a shell.
