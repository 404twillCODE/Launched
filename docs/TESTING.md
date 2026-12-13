# Testing and benchmarks

All numbers below were measured on the development machine (Windows 11, release build, integrated into the shipped exe) and can be reproduced with the commands shown.

## Automated tests

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

57 tests in `launched-core` pass, covering: VDF / manifest parsing (including malformed input), fixture tests for the Steam, Epic, EA, Battle.net, Riot, Xbox and emulator detectors (the GOG, Amazon, Rockstar, Ubisoft, itch.io, registry and shortcut detectors have no unit tests), classifier scoring and the review threshold, deduplication across platforms and re-scans, multiple installs per game, tombstoning removed games, database schema, corrupt-database quarantine, backup and restore validation, session recording, deep scan (cancel, pause, exclusions, junction loops, cache hits), launch command validation and URI allow-list, the process tracker lifecycle against a real spawned process, metadata text handling, and path normalisation.

CI (`.github/workflows/ci.yml`) runs format, clippy with warnings denied, tests and a release build on `windows-latest` for every push and pull request.

## Real-machine verification

Quick scan on the development machine found over a hundred games across Steam (two library folders on two drives), Ubisoft Connect, Riot Games and standalone / itch folders in about 0.5 to 10 seconds depending on cache warmth. Launcher executables and tools (Steam client, Epic launcher, Riot Client, Vanguard, Rockstar launcher) were initially false positives and are now hard negatives in the classifier, covered by tests. Four uncertain finds correctly went to the review queue.

## Stress and performance

Libraries of different sizes are seeded with `cargo run --release -p launched-core --example seed -- <N>` (isolated through `LAUNCHED_DATA`, no network, no scans). The UI cost per frame is measured inside the app (`LAUNCHED_BENCH`), over 5 s of continuous redraw on each page. Idle CPU and memory are sampled over 20 s from a normal launch.

| Games | DB load | Library frame (mean / p95) | Home frame (mean / p95) | Idle CPU | Memory |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | 0.5 ms | 0.08 / 0.10 ms | 0.09 / 0.11 ms | 0.47 % of one core | 91 MB |
| 500 | 1.8 ms | 0.11 / 0.14 ms | 0.15 / 0.17 ms | n/m | n/m |
| 1,000 | 2.6 ms | 0.10 / 0.13 ms | 0.17 / 0.22 ms | 0.39 % | 93 MB |
| 5,000 | 12.8 ms | 0.21 / 0.31 ms | 0.68 / 0.96 ms | 0.23 % | 104 MB |

Library views are virtualised, so frame cost barely grows with library size. "Frame" is the time spent in the UI update function (layout and painting commands); GPU time is additional. Idle CPU is the process CPU time over 20 s with the window open and nothing happening (n/m = not measured).

## Installer

The installer was built with Inno Setup, installed silently into a scratch folder, the installed executable was started and exercised, and the uninstaller removed every installed file (user data in `%APPDATA%\Launched` is deliberately kept).

## Not covered

Pointer and keyboard flows were verified through rendered screenshots of every page and the automated tests, not through a scripted GUI driver. Gamepad input and tray-icon clicks were not exercised on this machine. See [Supported platforms](SUPPORTED_PLATFORMS.md) for launchers that could only be fixture-tested.
