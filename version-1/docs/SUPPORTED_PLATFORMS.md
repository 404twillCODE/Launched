# Supported platforms and test status

"Verified on real data" means the detector ran against a live install on the development machine (Windows 11) and its results were checked by hand. "Fixture-tested" means it is covered by unit tests built from the documented on-disk format, but no real install of that launcher was available. "Untested" means the detector is written from the documented format of the launcher and has neither a unit test nor a real install behind it; expect to hit bugs and please report them.

| Platform | How it is detected | Launch method | Status |
| --- | --- | --- | --- |
| Steam | `libraryfolders.vdf` (all library folders, including secondary drives), `appmanifest_*.acf`, local library cache for artwork and playtime | `steam://rungameid/<appid>` | Verified on real data (two libraries) |
| Epic Games Store | `%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests\*.item` | `com.epicgames.launcher://apps/...` | Fixture-tested; the Epic launcher is installed here but had no manifests |
| GOG Galaxy / GOG installs | Registry `GOG.com\Games`; `goggame-*.info` also feeds the classifier | Game executable | Untested |
| Xbox / Game Pass / Microsoft Store | `MicrosoftGame.config` / `appxmanifest.xml` under `XboxGames\*\Content` | AppX activation (`shell:AppsFolder`) | Fixture-tested. Packaged apps without a GDK config are not enumerated (limitation) |
| Ubisoft Connect | Registry `Ubisoft\Launcher\Installs` | `uplay://launch/<id>/0` | Verified on real data |
| EA app / Origin | Registry install records and `__Installer\installerdata.xml` | Game executable | Fixture-tested |
| Battle.net | Registry uninstall entries | `battlenet://<product>` when the product code is known, else the game executable | Fixture-tested. `product.db` (protobuf) is not read |
| Rockstar Games Launcher | Registry `Rockstar Games` keys | Game executable | Untested |
| Riot Games | `RiotClientInstalls.json` and `ProgramData\Riot Games\Metadata` | `RiotClientServices.exe --launch-product=... --launch-patchline=...` | Verified on real data (VALORANT) |
| Amazon Games | `GameInstallInfo.sqlite` | Game executable | Untested |
| itch.io | `butler.db` and the itch app library folder | Game executable | Folder detection verified on real data; the app database was not present |
| Standalone / portable | Classifier over Start Menu, Desktop shortcuts, uninstall registry, watched folders, deep scan | Game executable | Verified on real data |
| Tarkov / Tarkov Arena (standalone entries) | Existing registry, shortcut and folder discovery | Opens Battlestate Games Launcher; select the game and press Play there | Redirect logic unit-tested; live game launch needs manual verification |
| Emulators and ROM libraries | User-configured emulator, ROM folder, extensions and argument template | Emulator executable with ROM argument | Unit-tested; no emulator configured on the dev machine |

Platforms that could not be tested against a real install on the development machine are marked above. Reports with a sample manifest are welcome as issues.
