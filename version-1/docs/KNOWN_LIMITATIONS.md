# Known limitations

* **Packaged Store apps without a GDK config** (older UWP games) are not enumerated; GDK/Xbox-app games are.
* **Battle.net**: games are found through the registry and folders; the launcher's `product.db` is not parsed, so some installs may need a deep scan.
* **Playtime** is recorded only for sessions started and tracked while Launched runs. Totals imported from launchers (currently Steam) are shown separately and never mixed into the "recorded" figures.
* **Artwork** uses real Steam/Epic/Xbox publisher images and optional SteamGridDB. Unknown titles may still lack a provider match; their tiles explicitly say artwork is unavailable. No generated filler art is used. Use *Customise* to choose your own cover.
* **Historical playtime** depends on the service exposing a value and the official launcher caching it. Epic's automatic cache adapter targets Launcher Preview; Xbox may omit MinutesPlayed or require the game's statistics to be opened first. Other services can use the JSON/CSV import. See [launcher data](LAUNCHER_DATA.md).
* **Tarkov / Tarkov Arena** direct executable entries open the official Battlestate Games Launcher. Select the intended game and press Play there so authentication and BattlEye initialize correctly. Launched tracks the game process, not time spent in the launcher. If the same error occurs when launching from Battlestate directly, repair the game/anti-cheat through its official launcher.
* **Controller**: Big Picture supports D-pad, A, B, X, Start and bumpers. Remapping is not available. The rest of the app is mouse / keyboard.
* **Accessibility**: egui exposes basic AccessKit information; full screen-reader support is not a goal of this release.
* **Windows on Arm and 32-bit** are not built or tested; the release is x64.
* **Code signing**: binaries are unsigned, so SmartScreen may warn on first run.
* **App updates** use stable GitHub releases with the matching Windows executable and `SHA256SUMS.txt`. Commits alone do not create an app update. Downloads and restarts require your click; updates wait for the app to close and preserve library data. A folder without write permission or another open copy can prevent replacement; the helper reports the failure. Administrator-only installs may need their installer instead.
* **Light theme** is a first-class palette but received less visual polish than the dark theme.
* **Removing a game that a launcher manages** (Steam, Epic, ...) hides it permanently, because a rescan would otherwise re-add it. There is no undo button yet; manually added games are deleted from the database outright. Files on disk are never touched either way.
* **Restoring a backup** replaces the library; desktop shortcuts created earlier (`--launch <id>`) and in-flight artwork lookups refer to the old game ids and may point at the wrong game afterwards. Restore is refused while a game is running.
* **Network-path blocking** for manually added executables does not cover every UNC spelling or mapped drive letters.
* **Force quit** uses the process id seen at the last poll (at most 1.5 s old); in the unlikely event of id reuse in that window an unrelated process could be targeted.
* **Desktop shortcuts** are placed in `%USERPROFILE%\Desktop`, which is wrong when OneDrive redirects the Desktop folder.
