<p align="center"><img src="assets/logo.png" width="96" alt="Launched"></p>

# Launched

A fast, private, universal game launcher for Windows 11. Launched finds the games already installed on your PC (Steam, Epic, GOG, Xbox / Game Pass, Ubisoft Connect, EA, Battle.net, Rockstar, Riot, Amazon, itch.io, portable and standalone games, emulator ROM libraries) and puts them in one quick, good-looking library. It is written in Rust with a GPU-rendered UI, keeps everything in a local SQLite database, needs no account and no paid service, and **never deletes or modifies your game files**.

![Home](docs/screenshots/home.png)

## Features

* **Detection** from launcher manifests, the registry, Start Menu and Desktop shortcuts, executable metadata and a confidence-scored classifier. Low-confidence finds go to a **review queue** instead of cluttering your library.
* **Quick scan** (seconds) and **Deep scan** of any drives or folders: live progress, folders checked, ETA, pause / resume / cancel, junction-loop safe, cached between runs.
* **Library** with grid, list and compact views; search; favourites; recently played; collections; tags; platform, genre and availability filters; six sort keys; multiple installs of one game with a chooser; hide, rename, remove (files are never touched).
* **Real game artwork** from Steam's local cache and current portrait-asset API, Epic and Xbox catalogs, and optional SteamGridDB. Full posters stay visible instead of being cropped from small banners; existing low-resolution covers are revisited. Custom covers, backgrounds and logos are supported. Missing art is labeled as unavailable, never replaced by invented game artwork.
* **Launching** the right way for each platform, with launch arguments and working directory, and state tracking (Launching, Running, Closing, Not running, Unavailable) based on the real game process. Clear error messages; no DRM tricks.
* **Statistics** with recorded playtime kept separate from launcher totals. Import Steam, Epic Launcher Preview, Xbox and GOG Galaxy history; view each source in game details. Open launchers to sign in and sync their cached history, or import recorded JSON/CSV totals from other launchers. See [launcher data and playtime](docs/LAUNCHER_DATA.md) for formats and availability.
* **Big Picture** mode with controller support, tray icon with quick launch, optional Discord Rich Presence, start with Windows, desktop shortcuts, automatic database backups, import / export.
* **Drive awareness:** unplug an external drive and its games are flagged *Unavailable* (not deleted); plug it back in and they return.
* Dark and light themes, accent colours, interface scaling, and a **reduce motion** switch.
* **App updates** checked on startup (optional) or from Settings → General. Download a verified release, then choose **Restart and install update**. Installed and portable copies update in place and keep their library, artwork and settings.

| Library | Details |
| --- | --- |
| ![Library](docs/screenshots/library.png) | ![Details](docs/screenshots/details.png) |
| **Discovery** | **Statistics** |
| ![Discovery](docs/screenshots/discovery.png) | ![Statistics](docs/screenshots/stats.png) |
| **Platforms** | **Big Picture** |
| ![Platforms](docs/screenshots/platforms.png) | ![Big Picture](docs/screenshots/bigpicture.png) |

(Screenshots were captured by the app itself from a demo library with made-up titles and show the original placeholder style. Current builds retrieve real provider artwork; missing artwork is explicitly labeled as unavailable.)

## Install

Download from the [latest release](https://github.com/404twillCODE/Launched/releases/latest):

* **`Launched-<version>-setup-x64.exe`**: installer (per-user, no admin needed; optional desktop shortcut and start-with-Windows).
* **`Launched-<version>-portable-x64.zip`**: unzip anywhere and run `launched.exe`. The zip contains a `portable.flag` file, so all data stays in a `data` folder beside the exe.
* **`launched-<version>-x64.exe`**: the bare executable.

Windows may show a SmartScreen warning because the binaries are not code-signed. Checksums are in `SHA256SUMS.txt`.

**First launch:** Launched runs a quick scan automatically. Open **Discovery** to review uncertain finds, add folders, or run a deep scan. Press **Ctrl+K** to search, **F10** for Big Picture.

## Build from source

Requirements: Windows 10/11, Rust (stable, MSVC toolchain) and the Visual Studio Build Tools.

```powershell
git clone https://github.com/404twillCODE/Launched.git
cd stowaway
cargo build --release -p stowaway-app      # target\release\launched.exe
cargo test --workspace
cargo run --release -p stowaway-app
```

To build the installer, install [Inno Setup](https://jrsoftware.org/isinfo.php) and run `ISCC /DAppVersion=0.1.25 installer\stowaway.iss`. Set the workspace version in `Cargo.toml`, commit and push, then push the matching tag (for example `v0.1.8`) to test, build and publish the installer, portable zip and checksums through GitHub Actions. Apps discover published releases, not individual commits or CI artifacts.

Launched was previously named Stowaway. Existing library data stays in the same Stowaway data folder, and old library exports still import normally. `LAUNCHED_DATA` can override the data root; the legacy `STOWAWAY_DATA` override also remains supported. Rust crate names and this repository's URL remain unchanged. Releases include a legacy executable filename so existing installations can update in place. New logo concepts are reviewed separately; this rename keeps the current icon.

## Documentation

* [Architecture](docs/ARCHITECTURE.md): framework evaluation, threading, detection, persistence
* [Supported platforms](docs/SUPPORTED_PLATFORMS.md): how each is detected and what was verified on real installs
* [Testing and benchmarks](docs/TESTING.md): test suite, stress tests, measured performance
* [Known limitations](docs/KNOWN_LIMITATIONS.md)
* [Changelog](CHANGELOG.md)

## Privacy and safety

Launched keeps its library on your machine. Network traffic is optional artwork lookup (Steam, Epic/Microsoft image CDNs, and SteamGridDB if you add your own key), startup/manual checks for GitHub releases, and update downloads you choose. Launcher history is read locally; passwords, authentication files and session cookies are never opened. Sign-in stays with the official launcher. Startup update checks can be disabled in Settings → General. Downloads are verified against the release's SHA-256 checksums before installation. No telemetry. Scans only read. Removing a game removes a database row, never a file. Launch targets are validated and never run through a shell.

## License

MIT, see [LICENSE](LICENSE).
