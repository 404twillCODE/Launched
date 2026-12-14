# Launcher artwork and recorded hours

Launched uses real game artwork. Steam's current asset API provides the hashed portrait URLs and their larger variants. Epic Launcher Preview and Xbox app caches provide original publisher poster URLs. Posters retain their complete image; a landscape image is fitted instead of being enlarged into a cropped portrait. On first opening 0.1.2, existing small images and banners are revisited automatically. Settings → Artwork → Refresh original game covers runs that lookup again. Custom cover choices remain separate.

## Account sign-in and syncing

Open Settings → Launchers, choose **Open launcher / sign in**, and sign in normally in the official launcher. Open its library or the game's statistics, then choose **Sync recorded hours** in Launched. Launched does not collect passwords or open the launcher's authentication storage. It imports history that the signed-in launcher has saved on this Windows account.

| Launcher | Automatic local source | Availability |
| --- | --- | --- |
| Steam | `userdata/*/config/localconfig.vdf` | Existing Steam import, refreshed by scans and playtime sync |
| Epic Launcher Preview | `%LOCALAPPDATA%/com.epicgames.eglv2/cache/prod/account/*/playtime-cache.json`, matched to its library and installation journal | Real `totalTime` seconds; the most recently refreshed account cache is used |
| Xbox / Game Pass | GamingApp `LocalState/AsyncCache.db`, `achievements` → `MinutesPlayed`, matched through Xbox title IDs | Only statistics with an actual value are imported. Not all games publish it, and opening a game's statistics may be needed to populate the cache |
| GOG Galaxy | `%PROGRAMDATA%/GOG.com/Galaxy/storage/galaxy-2.0.db`, `GameTimes.minutesInGame` | Minutes converted to seconds; provider IDs are matched to existing library games |
| Other supported launchers / older launcher versions | JSON or CSV history file | Import recorded totals exported or transcribed from that launcher; no automatic historical total is claimed when its data is unavailable |

These caches are read-only. Missing values stay unavailable, rather than being treated as zero. Cached history may lag behind the service until the official launcher refreshes it. This is not a direct background cloud login to Epic or Xbox.

## Playtime file format

Choose **Import playtime file** under Settings → Launchers. Use UTF-8 JSON or CSV, with `platform`, `title` (or `external_id`), and exactly one unit column: `seconds`, `minutes`, or `hours`. Fractional hours are accepted. Platform names include `steam`, `epic`, `xbox`, `gog`, `ea`, `ubisoft`, `battlenet`, `rockstar`, `amazon`, `riot`, `itch`, and the other platform identifiers Launched supports.

```csv
platform,title,hours
epic,Example game,12.5
xbox,Another example,4.25
```

```json
{
  "games": [
    {"platform": "epic", "title": "Example game", "hours": 12.5},
    {"platform": "gog", "external_id": "1234567890", "minutes": 120}
  ]
}
```

Files are limited to 16 MB and 10,000 records. Invalid rows, ambiguous units, negative/non-finite values, and durations above 100 years are rejected before import. Matches use a provider ID first, then an unambiguous exact normalized title. Unmatched records do not add uninstalled games to the library. Re-importing the same history keeps the maximum reported total per launcher and does not add that duration again.

Game Details lists each launcher separately. Because services can report overlapping cross-platform history, the existing overall imported figure retains the highest reported total, rather than adding source totals blindly. Launched-recorded sessions remain a separate figure. Native library exports and database backups preserve the source breakdown.
