# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [2.0.6] - 2026-12-28

### Added
- A program you add yourself now gets pictures and details: whatever the catalogues have for its name, and otherwise a cover and backdrop made from its own icon, with its maker as the developer. Programs already added are filled in the next time Launched starts.

### Fixed
- With the window maximised and the taskbar set to hide itself, the bottom row of pixels no longer shows what is behind Launched. (The Glass theme is see-through on purpose.)

## [2.0.5] - 2026-12-17

### Changed
- Launched looks for new games each time its window comes forward, not only when it first starts.

## [2.0.4] - 2026-12-14

### Changed
- A neater search window: the search field keeps its full height, and there is no scroll bar.

### Fixed
- Hours saved by your game launchers are read again once your games have been found, so a new install has them straight away.
- Steam is read wherever it is installed.
- In Play together, pressing Play leaves the group, so the group closes when everyone has started.

## [2.0.3] - 2026-12-14

### Fixed
- Spinning the scroll wheel fast on the home screen no longer skips notches, and the covers keep up.

## [2.0.2] - 2026-12-14

### Changed
- Removed the faint line above the keyboard hints on the home screen.

## [2.0.1] - 2026-12-14

### Fixed
- The game art behind the Play together room no longer disappears when the launcher refreshes underneath.

## [2.0.0] - 2026-12-14

Version 2 is the release now. Version 1 updates to it by itself, and the library, hours and artwork come across.

### Changed
- Play together opens as a small menu under its button. A group takes the whole window, with the game's artwork behind the table and your games shown as covers.

### Since version 1
- A new home screen, games found automatically, Play together, Free up space, Steam updates, Your week, For you and first-run setup.

## [1.9.1] - 2026-12-14

### Added
- Play together is on: make a group, friends join with a code, and a game you all have is picked.

### Fixed
- Background art is no longer blurred on wide windows.

## [1.9.0] - 2026-12-14

A preview of version 2.

### Changed
- Rebuilt with Rust and Tauri, with a new home screen. Version 1 moved to `version-1/`.
- Games are found automatically, with no scan options. A version 1 library comes across with its hours and artwork.

### Added
- First-run setup.
- Free up space, Steam updates, Your week, For you and a right-click menu with uninstall and hide.
- Play together, switched off until its server is set up.

## [0.1.27] - 2026-12-13

### Changed
- Home skips offscreen game cards and finishes its entrance animation sooner. Reduce Motion skips the entrance redraws.
- Windows now shows Launched in the executable description.
- New installations use the Launched data folder. Existing libraries and earlier exports remain readable.
- Build targets and release downloads now use Launched exclusively. Use LAUNCHED_DATA for custom data locations.

## [0.1.26] - 2026-12-13

### Changed
- "Close when you launch a game" (formerly "Hide when a game starts") now closes Launched to the tray as soon as you press Play, and is on by default for new installs. Playtime is still tracked.

## [0.1.25] - 2026-12-12

### Changed
- Add game dialog: the Title, Executable and launch-argument fields share one size and line up, the Browse button sits flush beside the Executable field, and there is a little more space between rows.

## [0.1.24] - 2026-12-12

### Fixed
- Automatic updates work again after the project's GitHub repository was renamed to Launched: downloads are accepted from the new address (and from the old one for older releases), and the update check uses the new address.

## [0.1.23] - 2026-12-12

### Fixed
- Launched could quit straight after opening when the PC had been switched on for less than an hour (a timer was set an hour into the past, which Windows rejects that soon after boot). It now starts normally at any time after boot.

## [0.1.22] - 2026-12-12

### Fixed
- "Hide when a game starts" no longer hides Launched the instant a game's process appears, before the game's own window or launcher has come up. It now waits a few seconds, only hides for games you started from Launched, and does nothing if the game has already closed.

## [0.1.21] - 2026-12-11

### Changed
- Scrolling follows the mouse wheel and trackpad directly. The easing that made pages trail behind the wheel is gone, so scrolling responds the instant you move.

## [0.1.20] - 2026-12-11

### Fixed
- Switching pages from the navigation bar no longer waits for the next mouse movement or timer before the page changes, which felt like lag.
- Notifications appear immediately after an action instead of waiting for the next redraw.

## [0.1.19] - 2026-12-11

### Changed
- Updates are automatic: Launched checks on startup, downloads a newer version in the background, verifies it, and installs it quietly when you close the app. The next time you open it, it is the new version. "Restart and install" in Settings still installs straight away.
- Notifications are smaller and cleaner, and now appear at the top left under the logo. They fade after a few seconds.
- Quick scans no longer show a notification.

## [0.1.18] - 2026-12-11

### Changed
- Settings is centred: the title, the tab row and the settings cards sit in the middle of the window.
- Smoother scrolling: frames are now paced on an even schedule instead of sleeping a variable amount, which removes the uneven stepping at high refresh rates.

## [0.1.17] - 2026-12-11

### Changed
- The frame rate cap now follows the fastest monitor you have connected (for example 240 Hz) instead of a fixed 60, so scrolling and animations are as smooth as your best screen. Idle is still event-driven and costs next to nothing.

## [0.1.16] - 2026-12-11

### Changed
- Much lighter on the machine: drawing is capped at 60 frames a second (it could run at several hundred while scrolling, which cost up to 20% GPU). Scrolling now uses a few percent of one CPU core and well under 1% GPU.
- Library cards use smaller cover images, cutting graphics memory by about three quarters and removing re-loading while scrolling; images are prepared off the UI thread.
- Home no longer redraws continuously while idle.
- Developer smoke test: `LAUNCHED_SMOKE=<file>` tours every page and setting while an outside script scrolls and samples CPU, GPU and memory.

## [0.1.15] - 2026-12-11

### Added
- ROM games are now detected, whichever way you play them. Launched finds RetroBat installs (registry, running processes, common folders and your scan roots) and imports every ROM under `roms\<system>`, using `gamelist.xml` names and the box art in RetroBat's media folders. Each game is tagged with its console (NES, SNES, N64, PS1, PS2, GameCube, Wii, Dreamcast, GBA, DS and more) and launches through RetroBat.
- ROMs outside RetroBat are found too: any folder of console-named folders, and loose ROMs with unambiguous extensions in your scan roots. They launch with the emulator installed for that console (Dolphin, PCSX2, DuckStation, mGBA, melonDS, PPSSPP, Flycast, Cemu, Ryujinx and others) or a RetroArch core.
- BIOS files, info text files and PC or port folders are skipped, and region or version tags such as "(USA)" or "[!]" are cleaned from titles.

## [0.1.14] - 2026-12-11

### Changed
- Give the featured game more clearance below the navigation, center the Home stats vertically, and move Continue playing to the bottom of the first screen.
- Distribute extra height between the hero sections so Recently played follows after a short gap.

## [0.1.13] - 2026-12-11

### Changed
- Center the featured game's title and the focus of its artwork on Home. The artwork starts behind the top bar and fades into Continue playing.
- Keep Recently played below the initial Home viewport.
- Give the Library's Add game button a flat finish.

## [0.1.12] - 2026-12-11

### Fixed
- The drive scan no longer lists folders like "Content", "Build" or "Windows-v0.7.2" as games: it names the game after the real parent folder, drops version suffixes and merges builds of the same game.
- Launcher helpers and system files (EA Destager, Steam drivers, anti-cheat stubs, browser caches, files at a drive root) are no longer picked up. Games already listed by Steam, Epic or Xbox are not duplicated by the drive scan.
- Existing entries are tidied once on first start.

### Added
- Games without portrait art now search harder: demos borrow their full game's cover, near title matches are tried, and as a last resort the game's own icon is used.
- Landscape art and icons fill the card with a soft backdrop instead of showing a small strip.

## [0.1.11] - 2026-12-11

### Changed
- Home: the featured game's artwork now spreads across the top of the page and fades into the background; the small time-of-day label is gone.
- The Search pill drops the Ctrl K hint and centres its label.
- Library toolbar controls (dropdowns, buttons, chips) share one compact style.
- Scroll bars are hidden everywhere; the mouse wheel and trackpad still scroll, and the top-right corner is free for the close button.

## [0.1.10] - 2026-12-11

### Fixed
- List and Compact library views no longer leave a blank band at the end or jump while scrolling; grid row spacing is exact too.
- Tray Quit and Quick scan now work while the window is hidden in the tray.
- Window position restore accounts for display scaling when checking the saved spot is on screen.
- Very long game titles are cut off with an ellipsis on the Details and Big Picture screens instead of overflowing.

### Changed
- Statistics and Discovery reuse recent database reads instead of querying on every frame.
- The game process tracker checks every 3 seconds instead of 1.5 while a game is running.

## [0.1.9] - 2026-12-11

### Added
- Customize and save the Library platform order beside the platform filter. The default starts with Steam, Epic Games, Xbox / Game Pass, and Standalone. Games are still alphabetical within each platform.

## [0.1.8] - 2026-12-11

### Added
- Remember the window position, size and maximised state between launches.
- Library card size slider; the grid now fits as many cards as the window allows.
- Full colour picker for a custom accent colour, and a shared look for text boxes in Settings.

### Changed
- Closing is possible by flicking the mouse into the top-right corner when maximised or full screen.
- Pages open at the top instead of inheriting the previous page's scroll; dragging with the mouse no longer scrolls.
- The scan screen keeps a fixed layout however long the folder path is.
- The search box text is centred in a fixed-height row.
- Lower idle CPU and memory: calmer idle animation, smaller cover textures and one library reload per frame.
- Escape now closes dialogs, shortcuts are ignored during first-run setup, and the Add game dialog only closes on an outside click when nothing was typed.

### Fixed
- Saving launch options no longer shows the old values afterwards.

### Removed
- Discord Rich Presence.

## [0.1.7] - 2026-12-11

### Changed
- Move platform selection into an All platforms dropdown beside the Library sorting controls and remove the separate platform tabs.
- Add Platform sorting to keep each default launcher's games together, with A–Z ordering within each platform. Filtering and existing sort options still work independently, and multi-launcher games remain single library entries.

## [0.1.6] - 2026-12-11

### Changed
- Show the featured game's real artwork behind a plain title on Home, with readable controls and a neutral fallback when art is unavailable.
- Remove the oversized outlined text behind the greeting and tighten the Home spacing.
- Compact the top navigation clearance and Library controls. Wide windows show platform tabs beside the heading; narrower windows retain a short separate row so more games fit on screen.

## [0.1.5] - 2026-12-11

### Changed
- Fit more library cards on wide windows and add an adjustable card-size slider to the Library.

## [0.1.4] - 2026-12-11

### Changed
- Rename the app to Launched throughout its interface, Windows product information, installer, downloads and documentation. The current icon stays in place while new logo concepts are reviewed separately.
- Preserve the existing library location, portable data, export format and installer identity. Old installations can still find updates under the legacy executable asset name.

## [0.1.3] - 2026-12-11

### Added
- New look: a floating bottom dock replaces the side rail, and Ctrl+K opens a command palette (Enter plays, Tab opens details, Ctrl+Enter shows every match in the library).
- Dark and Light themes redesigned, plus a new Glass theme with a clarity slider for how see-through the window is (Settings -> Appearance).
- First-run setup page: pick a look, then Launched scans your launchers and every fixed drive for games. Settings -> Appearance -> Run setup again repeats it.

### Changed
- Discovery moved to a button in the title bar with a review badge.
- Default accent colour is now blue.

## [0.1.2] - 2026-12-11

### Fixed
- Retrieve original high-resolution Steam portraits through the current hashed asset API. Revisit old cached banners and small thumbnails automatically.
- Fit complete cover images into library tiles instead of cropping landscape photos into blurry portraits. Remove generated landscape filler art.
- Detect installations managed by the new Epic Games Launcher Preview, including journal updates, removed installs and child/DLC filtering.

### Added
- Real publisher-supplied cover art from Epic and Xbox's local catalogs, plus the genuine Epic poster for Tarkov Arena.
- Historical playtime from Epic Preview, Xbox cached MinutesPlayed, and GOG Galaxy alongside Steam. Missing statistics remain unavailable.
- Settings → Launchers: open official launchers for account sign-in, sync recorded hours, and import JSON/CSV history from other supported launchers.
- Per-launcher playtime in game details and library exports. Repeated imports update totals instead of accumulating duplicate hours.
- Settings → Artwork can refresh original game covers while retaining custom image choices.

## [0.1.1] - 2026-12-10

### Added
- Optional startup update checks, enabled by default, with an update notification.
- In-app download progress, SHA-256 verification, and Restart and install for installed and portable copies. A native Rust helper waits for Launched to close, replaces the executable, preserves library data, and restarts the app.
- Release builds now run formatting, strict lint checks and tests, and reject tags that do not match the Rust package version.

### Fixed
- Existing standalone Tarkov and Tarkov Arena entries open the official Battlestate Games Launcher to prepare authentication and BattlEye; the UI explains that Play must be pressed there.
- Steam artwork lookup supports both flat and nested library caches, PNG/WebP covers, and library header images.
- Missing or unreadable custom covers fall back to provider artwork and available backgrounds. Replaced artwork at the same path is reloaded.

### Added
- Every library tile has an immediate offline cover with landscape artwork and its game title while official artwork is missing or loading.
- Windows CI builds are available as downloadable executable artifacts for seven days.

## [0.1.0] - 2026-12-10

### Added
- Detection for Steam, Epic, GOG, Xbox / Game Pass, Ubisoft Connect, EA, Battle.net, Rockstar, Riot, Amazon, itch.io, standalone and portable games, and configured emulator ROM libraries.
- Confidence-scored classifier with a review queue; quick scan and pausable, cancellable deep scan with live progress and caching.
- Library with grid / list / compact views, search, filters, sorting, favourites, collections, tags, hide / rename / remove, multiple installs per game.
- Artwork and details from Steam (local cache and public store) and optional SteamGridDB; custom artwork.
- Launching with state tracking from the real game process, session-based playtime, statistics.
- Home, Game Details, Platforms, Discovery, Statistics and Settings pages; Big Picture mode with controller support; tray icon; optional Discord Rich Presence.
- Drive disconnect / reconnect handling, file-system watcher, automatic backups, import / export, portable mode, installer.
