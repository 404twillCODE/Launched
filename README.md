<p align="center"><img src="version-1/assets/logo.png" width="96" alt=""></p>

<h1 align="center">Launched</h1>

<p align="center"><b>Every game on your PC, one Play button away.</b><br>
A fast, private game launcher for Windows. No account, no telemetry, no price.</p>

<p align="center"><a href="https://github.com/404twillCODE/Launched/releases/latest"><b>Download for Windows</b></a></p>

![Launched 2 home screen with a demo library](website/img/home.jpg)

<p align="center"><sub>Version 2, in development, shown with a made-up demo library.</sub></p>

## Two versions

| | Version 1 | Version 2 |
| --- | --- | --- |
| Status | **Stable** | Preview, released as 1.9 |
| Built with | Rust and egui | Rust and Tauri |
| Code | [`version-1/`](version-1) | [`version-2/`](version-2) |

Get either one from the [releases page](https://github.com/404twillCODE/Launched/releases). Version 1 does not update itself to a preview.

## What version 2 does

* **Finds your games by itself.** It searches once, then quietly picks up new ones each launch.
* **A home screen for playing:** full-screen art, one row of covers, your hours at a glance, and Surprise me.
* **Right-click any game** to play, favourite, open its folder, uninstall or hide it.
* **Free up space:** the big games you have not touched, with real sizes per drive.
* **Updates:** shows Steam games with an update waiting. Other stores cannot be checked and say so.
* **Your week:** what you played over the last seven days.
* **For you:** games you might like, with prices. Off until you turn it on.
* **Also:** first-run setup, themes, Big Picture with controller support, emulators, artwork downloads, tray quick launch, backups and in-app updates.

**Play together:** make a group, friends join with a code, and a game you all have is picked at random.

![Right-click menu on a game](website/img/menu.jpg)

## What version 1 does

* **Finds your games** from Steam, Epic, GOG, Xbox / Game Pass, Ubisoft Connect, EA, Battle.net, Rockstar, Riot, Amazon, itch.io, portable games and emulator ROM folders.
* **Organises them** with grid, list and compact views, search, favourites, collections, tags and filters.
* **Launches them** the right way for each platform and counts your hours.
* **Also:** Big Picture mode with controller support, tray quick launch, automatic backups and in-app updates.

## Install

The version 2 preview is on the [releases page](https://github.com/404twillCODE/Launched/releases): run the setup program, which brings your version 1 library with it, or unzip the portable zip and run `launched.exe` for a copy that keeps to itself.

Get version 1 from the [latest release](https://github.com/404twillCODE/Launched/releases/latest):

| File | What it is |
| --- | --- |
| `Launched-<version>-setup-x64.exe` | Installer. Per-user, no admin needed |
| `Launched-<version>-portable-x64.zip` | Unzip anywhere and run. Data stays beside the app |
| `launched-<version>-x64.exe` | Just the program |

The builds are not code-signed, so Windows may show a SmartScreen warning. Checksums are in `SHA256SUMS.txt`.

## Build from source

You need Windows 10 or 11, Rust with the MSVC toolchain, and the Visual Studio Build Tools. Version 2 also needs Microsoft's WebView2 runtime, which Windows 11 already has.

```powershell
git clone https://github.com/404twillCODE/Launched.git
```

Version 1:

```powershell
cd Launched\version-1; cargo run --release -p launched-app
```

Version 2 (on the `rebuild/version-2` branch until it is merged):

```powershell
cd Launched\version-2; cargo run --release
```

## Privacy and safety

* Your library stays on your PC. There is no telemetry.
* Launched never deletes or changes game files. Uninstalling goes through the store or Windows.
* Games are never launched through a shell.
* Version 1 goes online only for artwork, update checks and downloads you choose.
* Version 2 goes online for artwork, update checks, and For you (off until you turn it on).
* Version 2 opens a copy of the version 1 library, never the original.

## Documentation

* [Architecture](version-1/docs/ARCHITECTURE.md)
* [Supported platforms](version-1/docs/SUPPORTED_PLATFORMS.md)
* [Playtime and launcher data](version-1/docs/LAUNCHER_DATA.md)
* [Testing and benchmarks](version-1/docs/TESTING.md)
* [Known limitations](version-1/docs/KNOWN_LIMITATIONS.md)
* [Changelog](CHANGELOG.md)

Releases are built by GitHub Actions when a version tag is pushed: `v1.9.x` and `v2.x.y` from `version-2/`, older lines from `version-1/`.

## License

[MIT](LICENSE)
