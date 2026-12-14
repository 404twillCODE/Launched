//! The Free up space screen: which installed games to suggest removing, how much each
//! drive could gain, and games installed twice.

use crate::paths;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const DAY: i64 = 86_400;

/// An installed game as this screen needs it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Installed {
    pub id: i64,
    pub title: String,
    pub platform: String,
    /// Where it really lives: [`crate::size::real_location`] of
    /// [`crate::uninstall::GameRef::space_path`], so a junction counts on the drive it
    /// points to.
    pub path: Option<PathBuf>,
    pub bytes: Option<u64>,
    /// False when part of the folder could not be read, so `bytes` is a lower bound.
    pub complete: bool,
    pub last_played: Option<i64>,
    pub added_at: Option<i64>,
    /// Installs the library already knows are one game (Launched 1's game id), if kept.
    pub group: Option<i64>,
    /// Launched can hand it to an uninstaller (its plan is not "remove from Launched").
    pub uninstallable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Unix seconds.
    pub now: i64,
    /// Games played (or, if never played, added) more recently than this are not suggested.
    pub idle_days: i64,
    /// Games smaller than this are not suggested.
    pub min_bytes: u64,
}

impl Options {
    pub fn new(now: i64) -> Options {
        Options {
            now,
            idle_days: 60,
            min_bytes: 1 << 30,
        }
    }
}

/// A game suggested for removal.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub id: i64,
    pub title: String,
    pub platform: String,
    pub drive: Option<char>,
    pub bytes: u64,
    /// At least this many bytes (part of the folder could not be read).
    pub partial: bool,
    /// Days since last played; if no play was ever recorded, days since Launched added
    /// it. `None` if unknown.
    pub idle_days: Option<i64>,
    /// No play recorded: shown as "no play recorded", since Launched may simply not have
    /// seen it played (it was added recently, or its store reports no play time).
    pub never_played: bool,
    pub uninstallable: bool,
    /// Higher first: size in GiB times idle years (capped at two).
    pub score: f64,
}

struct Placed<'a> {
    game: &'a Installed,
    key: String,
}

/// Games with a measurable place on disk, keeping one per folder and leaving out
/// folders that hold other games (or a whole drive), which are not one game's space.
fn placed(games: &[Installed]) -> (Vec<Placed<'_>>, Vec<usize>) {
    let mut list: Vec<(usize, Placed)> = games
        .iter()
        .enumerate()
        .filter_map(|(i, g)| {
            let key = paths::path_key(g.path.as_ref()?)?;
            (!paths::is_drive_root(&key)).then_some((i, Placed { game: g, key }))
        })
        .collect();
    list.sort_by(|a, b| a.1.key.cmp(&b.1.key).then(a.1.game.id.cmp(&b.1.game.id)));
    list.dedup_by(|b, a| a.1.key == b.1.key);
    let keys: Vec<String> = list.iter().map(|(_, p)| p.key.clone()).collect();
    let mut outer = Vec::new();
    let kept = list
        .into_iter()
        .filter(|(i, p)| {
            let holds = keys.iter().any(|k| k != &p.key && paths::within(k, &p.key));
            if holds {
                outer.push(*i);
            }
            !holds
        })
        .map(|(_, p)| p)
        .collect();
    (kept, outer)
}

fn idle(g: &Installed, now: i64) -> Option<i64> {
    g.last_played
        .or(g.added_at)
        .filter(|&t| t > 0)
        .map(|t| (now.saturating_sub(t) / DAY).max(0))
}

/// Ranks games that take the most room and have gone unplayed the longest.
pub fn suggest(games: &[Installed], o: &Options) -> Vec<Suggestion> {
    let (kept, _) = placed(games);
    let mut out: Vec<Suggestion> = kept
        .into_iter()
        .filter_map(|p| {
            let g = p.game;
            let bytes = g.bytes?;
            if bytes < o.min_bytes {
                return None;
            }
            let idle_days = idle(g, o.now);
            let never_played = g.last_played.is_none();
            // recently played games are left alone; games with no play recorded are
            // listed, weighted as if idle for at least the threshold
            if !never_played && idle_days.is_some_and(|d| d < o.idle_days) {
                return None;
            }
            let years = idle_days
                .unwrap_or(o.idle_days)
                .max(if never_played { o.idle_days } else { 0 })
                .min(730) as f64
                / 365.0;
            Some(Suggestion {
                id: g.id,
                title: g.title.clone(),
                platform: g.platform.clone(),
                drive: paths::drive(&p.key),
                bytes,
                partial: !g.complete,
                idle_days,
                never_played,
                uninstallable: g.uninstallable,
                score: bytes as f64 / GIB * years,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.bytes.cmp(&a.bytes))
            .then(a.id.cmp(&b.id))
    });
    out
}

/// A drive's size and free space, from [`crate::system::disk_space`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disk {
    pub letter: char,
    pub total: u64,
    pub free: u64,
}

/// One drive on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveSummary {
    pub letter: char,
    pub total: Option<u64>,
    pub free: Option<u64>,
    /// Room taken by the library's games on this drive (each folder counted once).
    pub games_bytes: u64,
    pub games: usize,
    /// Some sizes on this drive are unknown or incomplete.
    pub partial: bool,
    /// What the suggestions on this drive that Launched can uninstall would free.
    pub suggested_bytes: u64,
    pub suggested: usize,
}

/// Per-drive totals, for every drive that has games or is listed in `disks`.
pub fn drives(
    games: &[Installed],
    suggestions: &[Suggestion],
    disks: &[Disk],
) -> Vec<DriveSummary> {
    let mut map: BTreeMap<char, DriveSummary> = BTreeMap::new();
    let blank = |letter: char| DriveSummary {
        letter,
        total: None,
        free: None,
        games_bytes: 0,
        games: 0,
        partial: false,
        suggested_bytes: 0,
        suggested: 0,
    };
    for d in disks {
        let s = map
            .entry(d.letter.to_ascii_uppercase())
            .or_insert_with(|| blank(d.letter.to_ascii_uppercase()));
        s.total = Some(d.total);
        s.free = Some(d.free);
    }
    let (kept, _) = placed(games);
    for p in kept {
        let Some(letter) = paths::drive(&p.key) else {
            continue;
        };
        let s = map.entry(letter).or_insert_with(|| blank(letter));
        s.games += 1;
        match p.game.bytes {
            Some(b) => s.games_bytes += b,
            None => s.partial = true,
        }
        if !p.game.complete {
            s.partial = true;
        }
    }
    for sug in suggestions {
        if !sug.uninstallable {
            continue;
        }
        if let Some(s) = sug.drive.and_then(|l| map.get_mut(&l)) {
            s.suggested += 1;
            s.suggested_bytes += sug.bytes;
        }
    }
    map.into_values().collect()
}

/// One copy of a game installed more than once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub id: i64,
    pub platform: String,
    pub bytes: Option<u64>,
    pub drive: Option<char>,
    pub last_played: Option<i64>,
}

/// The same game installed from more than one store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    pub title: String,
    /// Largest first.
    pub copies: Vec<Copy>,
}

/// The title as compared for duplicates: case, trademark signs, punctuation and spacing
/// are ignored; words are not, so sequels, demos, editions and tools stay apart.
pub fn title_key(title: &str) -> String {
    let mut s = String::with_capacity(title.len());
    for c in title.chars() {
        match c {
            '™' | '®' | '©' => {}
            '&' => s.push_str(" and "),
            c if c.is_alphanumeric() => s.extend(c.to_lowercase()),
            _ => s.push(' '),
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Games installed more than once, each copy from a different store and in its own
/// folder. Only exact title matches (see [`title_key`]) or installs the library already
/// grouped count; anything looser would pair sequels, demos or editions.
pub fn duplicates(games: &[Installed]) -> Vec<Duplicate> {
    let mut groups: HashMap<String, Vec<(&Installed, String)>> = HashMap::new();
    for g in games {
        if g.platform == "emulator" {
            continue;
        }
        let Some(key) = g.path.as_ref().and_then(|p| paths::path_key(p)) else {
            continue;
        };
        if paths::is_drive_root(&key) {
            continue;
        }
        let name = match g.group {
            Some(id) => format!("#group {id}"),
            None => title_key(&g.title),
        };
        if name.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
            continue;
        }
        groups.entry(name).or_default().push((g, key.clone()));
        // a grouped install is also compared by title with ungrouped ones
        if g.group.is_some() {
            groups
                .entry(title_key(&g.title))
                .or_default()
                .push((g, key));
        }
    }
    let mut out = Vec::new();
    let mut reported: Vec<Vec<i64>> = Vec::new();
    for (_, copies) in groups {
        if copies.len() < 2 {
            continue;
        }
        // each store once: several from one store are builds or versions, not duplicates
        let mut stores: Vec<&str> = copies.iter().map(|(g, _)| g.platform.as_str()).collect();
        stores.sort_unstable();
        let n = stores.len();
        stores.dedup();
        if stores.len() != n {
            continue;
        }
        // separate folders: one inside another is one install listed twice
        let separate = copies.iter().enumerate().all(|(i, (_, a))| {
            copies
                .iter()
                .skip(i + 1)
                .all(|(_, b)| !paths::within(a, b) && !paths::within(b, a))
        });
        if !separate {
            continue;
        }
        let mut ids: Vec<i64> = copies.iter().map(|(g, _)| g.id).collect();
        ids.sort_unstable();
        if reported.contains(&ids) {
            continue;
        }
        reported.push(ids);
        let mut list: Vec<Copy> = copies
            .iter()
            .map(|(g, key)| Copy {
                id: g.id,
                platform: g.platform.clone(),
                bytes: g.bytes,
                drive: paths::drive(key),
                last_played: g.last_played,
            })
            .collect();
        list.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.id.cmp(&b.id)));
        out.push(Duplicate {
            title: copies[0].0.title.clone(),
            copies: list,
        });
    }
    out.sort_by(|a, b| {
        let total = |d: &Duplicate| d.copies.iter().filter_map(|c| c.bytes).sum::<u64>();
        total(b).cmp(&total(a)).then(a.title.cmp(&b.title))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const GB: u64 = 1 << 30;

    fn g(
        id: i64,
        title: &str,
        platform: &str,
        path: &str,
        gib: u64,
        played_days_ago: Option<i64>,
    ) -> Installed {
        Installed {
            id,
            title: title.into(),
            platform: platform.into(),
            path: Some(PathBuf::from(path)),
            bytes: Some(gib * GB),
            complete: true,
            last_played: played_days_ago.map(|d| NOW - d * DAY),
            added_at: Some(NOW - 1000 * DAY),
            group: None,
            uninstallable: true,
        }
    }

    #[test]
    fn big_long_unplayed_games_rank_first() {
        let games = [
            g(1, "Big recent", "steam", "D:\\Lib\\big", 100, Some(3)),
            g(2, "Big old", "steam", "D:\\Lib\\old", 80, Some(400)),
            g(3, "Small old", "epic", "C:\\Games\\small", 5, Some(700)),
            g(4, "Never played", "xbox", "D:\\Apps\\never", 40, None),
            g(5, "Tiny", "manual", "C:\\Games\\tiny", 0, Some(900)),
        ];
        let s = suggest(&games, &Options::new(NOW));
        let ids: Vec<i64> = s.iter().map(|x| x.id).collect();
        // never played: idle counted from when it was added (1000 days, capped at two years)
        assert_eq!(ids, [2, 4, 3]);
        assert_eq!(s[0].drive, Some('D'));
        assert_eq!(s[0].idle_days, Some(400));
        assert!(s[1].never_played);
        assert!(s.iter().all(|x| x.id != 1 && x.id != 5));
    }

    #[test]
    fn games_with_no_play_recorded_are_listed_even_when_added_recently() {
        let mut fresh = g(1, "Just added", "xbox", "D:\\Apps\\fresh", 200, None);
        fresh.added_at = Some(NOW - 3 * DAY);
        let old = g(2, "Old", "steam", "D:\\Lib\\old", 100, Some(400));
        let s = suggest(&[fresh, old], &Options::new(NOW));
        // 200 GiB weighted as 60 idle days ranks below 100 GiB idle for 400 days
        assert_eq!(s.iter().map(|x| x.id).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(s[1].idle_days, Some(3));
        assert!(s[1].never_played);
    }

    #[test]
    fn drive_totals_count_only_what_launched_can_uninstall() {
        let mut loose = g(1, "Loose files", "standalone", "D:\\Loose", 50, Some(400));
        loose.uninstallable = false;
        let games = [
            loose,
            g(2, "Store game", "steam", "D:\\Lib\\s", 20, Some(400)),
        ];
        let s = suggest(&games, &Options::new(NOW));
        assert_eq!(s.len(), 2);
        assert!(!s[0].uninstallable);
        let d = drives(&games, &s, &[]);
        assert_eq!((d[0].suggested, d[0].suggested_bytes), (1, 20 * GB));
        assert_eq!(d[0].games_bytes, 70 * GB);
    }

    #[test]
    fn shared_folders_and_drive_roots_are_not_counted() {
        let mut root = g(1, "Whole drive", "standalone", "D:\\", 3000, Some(500));
        root.complete = false;
        let games = [
            root,
            g(2, "Container", "standalone", "D:\\Games", 500, Some(500)),
            g(3, "Inner A", "standalone", "D:\\Games\\A", 10, Some(500)),
            g(4, "Inner B", "standalone", "D:\\Games\\B", 20, Some(500)),
            g(
                5,
                "Same folder",
                "standalone",
                "D:\\Games\\B\\",
                20,
                Some(500),
            ),
        ];
        let s = suggest(&games, &Options::new(NOW));
        let ids: Vec<i64> = s.iter().map(|x| x.id).collect();
        assert_eq!(ids, [4, 3]);
        let d = drives(
            &games,
            &s,
            &[Disk {
                letter: 'd',
                total: 4000 * GB,
                free: 300 * GB,
            }],
        );
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].letter, 'D');
        assert_eq!(d[0].games, 2);
        assert_eq!(d[0].games_bytes, 30 * GB);
        assert_eq!(d[0].suggested_bytes, 30 * GB);
        assert_eq!(d[0].free, Some(300 * GB));
        assert!(!d[0].partial);
    }

    #[test]
    fn drives_list_unknown_sizes_as_partial_and_include_empty_disks() {
        let mut unknown = g(1, "Unknown", "steam", "E:\\x", 0, Some(500));
        unknown.bytes = None;
        let d = drives(
            &[unknown],
            &[],
            &[Disk {
                letter: 'C',
                total: 10,
                free: 5,
            }],
        );
        assert_eq!(d.iter().map(|s| s.letter).collect::<String>(), "CE");
        assert!(d[1].partial);
        assert_eq!(d[0].games, 0);
    }

    #[test]
    fn the_same_game_from_two_stores_is_found() {
        let games = [
            g(
                1,
                "Star Field Runner™",
                "steam",
                "D:\\Lib\\steamapps\\common\\SFR",
                60,
                Some(10),
            ),
            g(
                2,
                "Star Field Runner",
                "xbox",
                "D:\\Apps\\SFR",
                55,
                Some(300),
            ),
            g(3, "Star Field Runner 2", "epic", "D:\\Epic\\SFR2", 70, None),
            g(
                4,
                "Star Field Runner Demo",
                "standalone",
                "D:\\Demo",
                2,
                None,
            ),
            g(
                5,
                "Star Field Runner: Deluxe Edition",
                "epic",
                "D:\\Epic\\SFRD",
                61,
                None,
            ),
        ];
        let d = duplicates(&games);
        assert_eq!(d.len(), 1);
        let ids: Vec<i64> = d[0].copies.iter().map(|c| c.id).collect();
        assert_eq!(ids, [1, 2]);
        assert_eq!(d[0].copies[0].platform, "steam");
        assert_eq!(d[0].copies[1].bytes, Some(55 * GB));
    }

    #[test]
    fn builds_from_one_store_rom_pairs_and_one_folder_twice_are_not_duplicates() {
        let mut rom_a = g(5, "Pocket Quest", "emulator", "D:\\Roms\\a.zip", 1, None);
        rom_a.platform = "emulator".into();
        let rom_b = Installed {
            id: 6,
            path: Some(PathBuf::from("D:\\Roms\\b.zip")),
            ..rom_a.clone()
        };
        let games = [
            g(1, "Dev Build", "standalone", "C:\\Dev\\Build1", 1, None),
            g(2, "Dev Build", "standalone", "C:\\Dev\\Build2", 1, None),
            g(3, "Twice Listed", "steam", "D:\\Twice", 9, None),
            g(4, "Twice Listed", "standalone", "D:\\Twice\\Bin", 9, None),
            rom_a,
            rom_b,
            g(7, "A", "steam", "D:\\A", 1, None),
            g(8, "A", "epic", "D:\\A2", 1, None),
        ];
        assert!(duplicates(&games).is_empty());
    }

    #[test]
    fn installs_the_library_grouped_count_even_with_different_titles() {
        let mut a = g(1, "Alpha Saga", "steam", "D:\\S\\Alpha", 30, None);
        let mut b = g(
            2,
            "ALPHA SAGA - Store Edition",
            "xbox",
            "D:\\X\\Alpha",
            31,
            None,
        );
        a.group = Some(77);
        b.group = Some(77);
        let d = duplicates(&[a, b]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].copies[0].id, 2);
    }

    #[test]
    fn titles_compare_without_marks_or_punctuation_only() {
        assert_eq!(title_key("Some  Game™: Part-One"), "some game part one");
        assert_eq!(title_key("Rock & Roll"), "rock and roll");
        assert_ne!(title_key("Game II"), title_key("Game 2"));
    }
}
