//! Deciding how a game is uninstalled, and noticing when it is gone.
//!
//! Launched never deletes game files. [`plan`] picks the uninstaller that the game's
//! launcher, or the game's own installer, registered with Windows, and returns it as a
//! [`Plan`]: the app shows it in a confirm step and only then starts it (directly, with
//! an argument list, never through a command shell). This module starts nothing.
//!
//! Routes, in order:
//! 1. **Launcher entry.** Steam, the Epic Games Launcher, Ubisoft Connect and the Riot
//!    Client each register a Windows uninstall entry per game, under a key named after the
//!    game's id (Battle.net's key name is the id Launched 1 stores). Its command opens
//!    that launcher's own uninstall flow for the game.
//! 2. **Launcher link.** Steam's entries run `steam.exe steam://uninstall/<id>`, and
//!    `steam.exe` is also the registered `steam` link handler. When a Steam game has no
//!    entry (older games), that link is opened instead.
//! 3. **Folder entry.** For any other game (including ones added by hand), an entry whose
//!    install folder is exactly the game's folder; or whose uninstaller sits directly in
//!    it; or, further away, one that also carries the game's name. The folder must not
//!    hold a launcher or another game.
//! 4. **Installed apps.** Store (packaged) apps have no uninstall entries, and a
//!    launcher's game without a usable entry may still be listed there; Windows'
//!    Installed apps page is opened with the name to look for.
//! 5. A game nothing installed (`manual`, `standalone`) with no matching entry can only
//!    be removed from Launched.

use crate::command::{self, Command, CommandError};
use crate::entries::{self, Hive, UninstallEntry};
use crate::paths;
use std::path::{Path, PathBuf};

/// Windows' Installed apps page.
pub const INSTALLED_APPS: &str = "ms-settings:appsfeatures";

/// What Launched stores about a game that matters here (the app's `ManageRow`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameRef {
    pub title: String,
    pub platform: String,
    pub install_dir: Option<String>,
    pub launch_kind: String,
    pub launch_target: String,
    /// The platform's id: Steam app id, Epic `AppName`, Ubisoft id, Riot
    /// `product.patchline`, Store package family name, or an emulated game's file.
    pub external_id: Option<String>,
    pub steam_appid: Option<i64>,
}

impl GameRef {
    /// The game's folder: its install folder, else the folder of the program it starts.
    /// Emulated games have none (their program is the shared emulator).
    pub fn folder_key(&self) -> Option<String> {
        if self.platform == "emulator" {
            return None;
        }
        if let Some(k) = self.install_dir.as_deref().and_then(paths::key) {
            return Some(k);
        }
        if self.launch_kind == "exe" {
            return paths::key(&self.launch_target).and_then(|k| paths::parent(&k));
        }
        None
    }

    /// What takes up space on disk for this game: its folder, or the file of an
    /// emulated game.
    pub fn space_path(&self) -> Option<PathBuf> {
        if self.platform == "emulator" {
            return self
                .external_id
                .as_deref()
                .and_then(paths::key)
                .map(PathBuf::from);
        }
        self.folder_key().map(PathBuf::from)
    }

    pub fn steam_id(&self) -> Option<u32> {
        let ok = |n: u64| u32::try_from(n).ok().filter(|&n| n > 0);
        if let Some(id) = self
            .steam_appid
            .and_then(|n| u64::try_from(n).ok())
            .and_then(ok)
        {
            return Some(id);
        }
        if let Some(id) = self
            .external_id
            .as_deref()
            .and_then(|s| s.trim().parse().ok())
            .and_then(ok)
        {
            return Some(id);
        }
        let rest = self
            .launch_target
            .to_ascii_lowercase()
            .strip_prefix("steam://rungameid/")?
            .to_string();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok().and_then(ok)
    }

    fn ubisoft_id(&self) -> Option<u32> {
        let ok = |n: u64| u32::try_from(n).ok().filter(|&n| n > 0);
        if let Some(id) = self
            .external_id
            .as_deref()
            .and_then(|s| s.trim().parse().ok())
            .and_then(ok)
        {
            return Some(id);
        }
        let rest = self
            .launch_target
            .to_ascii_lowercase()
            .strip_prefix("uplay://launch/")?
            .to_string();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok().and_then(ok)
    }

    /// A Store app's package family name (`Name_PublisherId`).
    pub fn package_family(&self) -> Option<String> {
        let from_target = || {
            let t = self.launch_target.trim();
            let lower = t.to_ascii_lowercase();
            let rest = lower.strip_prefix("shell:appsfolder\\")?;
            let end = rest.find('!').unwrap_or(rest.len());
            Some(t["shell:appsfolder\\".len().."shell:appsfolder\\".len() + end].to_string())
        };
        let pfn = self
            .external_id
            .clone()
            .filter(|s| s.contains('_'))
            .or_else(from_target)?;
        let ok = !pfn.is_empty()
            && pfn.len() <= 128
            && pfn.contains('_')
            && pfn
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        ok.then_some(pfn)
    }
}

/// The registry entry a plan relies on, so the confirm step can say what will run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRef {
    pub hive: Option<Hive>,
    pub key: String,
    pub name: Option<String>,
}

impl EntryRef {
    fn of(e: &UninstallEntry) -> EntryRef {
        EntryRef {
            hive: e.hive,
            key: e.key.clone(),
            name: e.display_name.clone(),
        }
    }
}

/// How the uninstaller was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// The launcher's own per-game entry, found by the game's id.
    LauncherEntry,
    /// The launcher's uninstall link, built from the game's id.
    LauncherLink,
    /// An entry that matches the game's folder.
    FolderEntry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// An emulated game: its "install" is a file an emulator opens.
    Emulated,
    /// Added by hand or found on disk, and no Windows entry clearly belongs to it.
    NoEntry,
    /// Several entries could belong to its folder, so none is trusted.
    Ambiguous(usize),
    /// The folder also holds other games or a launcher, so no entry is matched to it.
    SharedFolder,
    /// The registered uninstaller cannot be started safely.
    Unsafe(CommandError),
    /// A Store app: Windows itself removes those.
    PackagedApp,
    /// A launcher's game with no entry of its own (it may already be gone).
    LauncherEntryMissing,
}

impl Reason {
    pub fn explain(&self) -> String {
        match self {
            Reason::Emulated => "This is a file opened by an emulator; nothing installed it.".into(),
            Reason::NoEntry => "No uninstaller registered with Windows matches this game's folder.".into(),
            Reason::Ambiguous(n) => format!("{n} uninstallers registered with Windows could belong to this folder, so Launched does not pick one."),
            Reason::SharedFolder => "This game's folder also holds other games or a launcher, so Launched does not pick an uninstaller for it.".into(),
            Reason::Unsafe(e) => format!("The registered uninstaller was not used: {e}."),
            Reason::PackagedApp => "Store apps are uninstalled from Windows' Installed apps page.".into(),
            Reason::LauncherEntryMissing => "Its launcher has no uninstall entry for it; it may already be uninstalled.".into(),
        }
    }
}

/// What uninstalling a game would do. The app confirms it with the user, then carries it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Start this program directly with these arguments. It is the uninstaller the
    /// launcher or the game registered with Windows; it asks for its own confirmation.
    Run {
        command: Command,
        /// Who does the uninstalling, for the confirm step ("Steam", "its own uninstaller").
        via: String,
        found: Found,
        entry: EntryRef,
    },
    /// Open this launcher link through its registered handler.
    OpenLink {
        link: String,
        via: &'static str,
        found: Found,
    },
    /// Open Windows' Installed apps page ([`INSTALLED_APPS`]); the user picks `search` there.
    InstalledApps { search: String, reason: Reason },
    /// Nothing to uninstall: the only action is to stop listing it in Launched.
    RemoveFromLaunched { reason: Reason },
}

impl Plan {
    /// The registry entry whose removal shows the uninstall finished, if there is one.
    pub fn entry(&self) -> Option<&EntryRef> {
        match self {
            Plan::Run { entry, .. } => Some(entry),
            _ => None,
        }
    }

    /// One line for the confirm step.
    pub fn describe(&self, title: &str) -> String {
        match self {
            Plan::Run { via, command, .. } => {
                format!(
                    "{via} will uninstall {title}. Launched will run: {}",
                    command.display()
                )
            }
            Plan::OpenLink { link, via, .. } => {
                format!("{via} will uninstall {title}. Launched will open: {link}")
            }
            Plan::InstalledApps { search, reason } => format!(
                "{} Launched will open Installed apps; look for \"{search}\".",
                reason.explain()
            ),
            Plan::RemoveFromLaunched { reason } => format!(
                "{} Launched can stop listing it; no files are touched.",
                reason.explain()
            ),
        }
    }
}

/// What the planner needs to know about this PC. Built by the app from [`crate::system`].
pub struct Facts<'a> {
    pub entries: &'a [UninstallEntry],
    /// Link schemes with a registered handler, lower-case (`steam`, `uplay`, …).
    pub link_schemes: &'a [String],
    /// Folders of the programs registered as link handlers (the launchers), as path keys.
    pub launcher_dirs: &'a [String],
    /// Folder keys of the library's other games (not this game's own installs), to tell
    /// when a folder is shared.
    pub other_folders: &'a [String],
    /// Windows' `System32` folder.
    pub system_dir: &'a Path,
    pub exists: &'a dyn Fn(&Path) -> bool,
}

struct Launcher {
    key: String,
    via: &'static str,
    link: Option<(&'static str, String)>,
}

fn launcher(g: &GameRef) -> Option<Launcher> {
    let plain = |s: &str| {
        !s.is_empty()
            && s.len() <= 128
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    match g.platform.as_str() {
        "steam" => g.steam_id().map(|id| Launcher {
            key: format!("Steam App {id}"),
            via: "Steam",
            link: Some(("steam", format!("steam://uninstall/{id}"))),
        }),
        // Ubisoft's entries run `upc.exe uplay://uninstall/<id>`, but the `uplay` link
        // handler is a different program, so the link alone is not used
        "ubisoft" => g.ubisoft_id().map(|id| Launcher {
            key: format!("Uplay Install {id}"),
            via: "Ubisoft Connect",
            link: None,
        }),
        // Launched 1 stores the uninstall key name itself as a Battle.net game's id
        "battlenet" => g
            .external_id
            .as_deref()
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 128
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
            })
            .map(|key| Launcher {
                key: key.to_string(),
                via: "Battle.net",
                link: None,
            }),
        "epic" => g
            .external_id
            .as_deref()
            .map(str::trim)
            .filter(|s| plain(s))
            .map(|app| Launcher {
                key: format!("EpicGames-{app}"),
                via: "Epic Games Launcher",
                link: None,
            }),
        "riot" => g
            .external_id
            .as_deref()
            .map(str::trim)
            .filter(|s| plain(s))
            .map(|id| Launcher {
                key: format!("Riot Game {id}"),
                via: "Riot Client",
                link: None,
            }),
        _ => None,
    }
}

fn run(e: &UninstallEntry, via: String, found: Found, f: &Facts) -> Result<Plan, CommandError> {
    let raw = e.uninstall_string.as_deref().unwrap_or_default();
    let command = command::parse(raw, f.system_dir, f.exists)?;
    Ok(Plan::Run {
        command,
        via,
        found,
        entry: EntryRef::of(e),
    })
}

/// Decides how `g` is uninstalled on this PC.
pub fn plan(g: &GameRef, f: &Facts) -> Plan {
    match g.platform.as_str() {
        "emulator" => {
            return Plan::RemoveFromLaunched {
                reason: Reason::Emulated,
            }
        }
        "xbox" => {
            return Plan::InstalledApps {
                search: g.title.clone(),
                reason: Reason::PackagedApp,
            }
        }
        _ => {}
    }
    let mut unsafe_err = None;
    if let Some(l) = launcher(g) {
        if let Some(e) = entries::find_key(f.entries, &l.key) {
            match run(e, l.via.to_string(), Found::LauncherEntry, f) {
                Ok(p) => return p,
                Err(err) => unsafe_err = Some(err),
            }
        }
        if let Some((scheme, link)) = l.link {
            if f.link_schemes.iter().any(|s| s == scheme) {
                return Plan::OpenLink {
                    link,
                    via: l.via,
                    found: Found::LauncherLink,
                };
            }
        }
    }
    let folder_reason = match folder_entry(g, f) {
        Ok(e) => match run(e, own_uninstaller(e), Found::FolderEntry, f) {
            Ok(p) => return p,
            Err(err) => Reason::Unsafe(err),
        },
        Err(r) => r,
    };
    let reason = match unsafe_err {
        Some(err) => Reason::Unsafe(err),
        None => folder_reason,
    };
    // only games nothing installed end at "remove from Launched"; a launcher's game
    // without a usable entry still goes to Installed apps, where the launcher may be
    let launcher_game = !matches!(g.platform.as_str(), "manual" | "standalone");
    match reason {
        Reason::NoEntry if launcher_game => Plan::InstalledApps {
            search: g.title.clone(),
            reason: Reason::LauncherEntryMissing,
        },
        r @ (Reason::SharedFolder | Reason::Ambiguous(_)) if launcher_game => Plan::InstalledApps {
            search: g.title.clone(),
            reason: r,
        },
        r @ Reason::Unsafe(_) => Plan::InstalledApps {
            search: g.title.clone(),
            reason: r,
        },
        reason => Plan::RemoveFromLaunched { reason },
    }
}

fn own_uninstaller(e: &UninstallEntry) -> String {
    match e.display_name.as_deref().map(str::trim) {
        Some(n) if !n.is_empty() => format!("Its own uninstaller (\"{n}\")"),
        _ => "The game's own uninstaller".into(),
    }
}

/// The one live entry that clearly belongs to the game's folder.
fn folder_entry<'a>(g: &GameRef, f: &'a Facts) -> Result<&'a UninstallEntry, Reason> {
    let folder = g.folder_key().ok_or(Reason::NoEntry)?;
    if paths::is_drive_root(&folder) {
        return Err(Reason::SharedFolder);
    }
    // a folder that holds a launcher, or other games, is not this game's alone
    let holds_launcher = f
        .launcher_dirs
        .iter()
        .any(|d| paths::within(d, &folder) || paths::within(&folder, d));
    let holds_others = f.other_folders.iter().any(|k| paths::within(k, &folder));
    if holds_launcher || holds_others {
        return Err(Reason::SharedFolder);
    }
    // away from the exact folder, the entry must also carry the game's name
    let named = |e: &UninstallEntry| {
        let want = crate::space::title_key(&g.title);
        !want.is_empty()
            && e.display_name
                .as_deref()
                .is_some_and(|n| crate::space::title_key(n) == want)
    };
    let mut exact: Vec<&UninstallEntry> = Vec::new();
    let mut inside: Vec<&UninstallEntry> = Vec::new();
    let mut above: Vec<&UninstallEntry> = Vec::new();
    for e in f
        .entries
        .iter()
        .filter(|e| e.is_live() && !e.system_component)
    {
        let loc = e.location_key();
        if loc.as_deref() == Some(folder.as_str()) {
            exact.push(e);
            continue;
        }
        // an uninstaller right in the game's folder (the usual installer layout), or
        // deeper inside it when the entry is named after the game
        let own_files = [e.uninstaller_key(), e.icon_key()]
            .into_iter()
            .flatten()
            .any(|p| {
                paths::parent(&p).as_deref() == Some(folder.as_str())
                    || (paths::within(&p, &folder) && named(e))
            });
        if own_files {
            inside.push(e);
            continue;
        }
        if let Some(loc) = loc {
            if !paths::is_drive_root(&loc)
                && paths::within(&folder, &loc)
                && named(e)
                && !f
                    .launcher_dirs
                    .iter()
                    .any(|d| paths::within(d, &loc) || paths::within(&loc, d))
                && !f.other_folders.iter().any(|k| {
                    paths::within(k, &loc)
                        && !paths::within(k, &folder)
                        && !paths::within(&folder, k)
                })
            {
                above.push(e);
            }
        }
    }
    for group in [exact, inside, above] {
        let mut keys: Vec<&str> = group.iter().map(|e| e.key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        match keys.len() {
            0 => continue,
            1 => return Ok(group[0]),
            n => return Err(Reason::Ambiguous(n)),
        }
    }
    Err(Reason::NoEntry)
}

/// Whether a game is still installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Installed,
    Gone(Gone),
    /// Cannot tell, for example because its drive is not connected.
    Unknown(Unknown),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    /// The uninstall entry the plan used is gone, or emptied (as Steam leaves it).
    EntryRemoved,
    /// Steam's `appmanifest_<id>.acf` for it is gone.
    ManifestRemoved,
    /// The Store package is no longer installed for this user.
    PackageRemoved,
    FolderRemoved,
    /// The folder is still there (often with saves or logs) but the game's program is not.
    ProgramRemoved,
    /// The emulated game's file is gone.
    FileRemoved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unknown {
    DriveMissing,
    NothingToCheck,
}

/// What [`presence`] looks at. Built by the app from [`crate::system`] and `std::fs`.
pub struct Probe<'a> {
    /// A fresh read of the uninstall entries.
    pub entries: &'a [UninstallEntry],
    /// Drive letters that are connected, upper-case.
    pub drives: &'a [char],
    pub is_dir: &'a dyn Fn(&Path) -> bool,
    pub is_file: &'a dyn Fn(&Path) -> bool,
    /// Whether a Store package family is installed for this user (`None`: cannot tell).
    pub package_installed: &'a dyn Fn(&str) -> Option<bool>,
}

/// Checks whether `g` is still installed. Use it before offering to uninstall (a game
/// that is already gone only needs removing from Launched) and, after handing a game to
/// its uninstaller, poll it every few seconds until it reports [`Presence::Gone`].
pub fn presence(g: &GameRef, plan: &Plan, p: &Probe) -> Presence {
    if let Some(e) = plan.entry() {
        if entries::find_key(p.entries, &e.key).is_none() {
            return Presence::Gone(Gone::EntryRemoved);
        }
    }
    let space = g.space_path().and_then(|s| paths::path_key(&s));
    if let Some(k) = &space {
        if paths::drive(k).is_some_and(|d| !p.drives.contains(&d)) {
            return Presence::Unknown(Unknown::DriveMissing);
        }
    }
    if g.platform == "xbox" {
        if let Some(pfn) = g.package_family() {
            match (p.package_installed)(&pfn) {
                Some(true) => return Presence::Installed,
                Some(false) => return Presence::Gone(Gone::PackageRemoved),
                None => {}
            }
        }
    }
    if g.platform == "emulator" {
        return match space {
            Some(k) if (p.is_file)(Path::new(&k)) => Presence::Installed,
            Some(_) => Presence::Gone(Gone::FileRemoved),
            None => Presence::Unknown(Unknown::NothingToCheck),
        };
    }
    let Some(folder) = space else {
        return Presence::Unknown(Unknown::NothingToCheck);
    };
    if g.platform == "steam" {
        if let (Some(id), Some(manifest)) = (g.steam_id(), steam_manifest(&folder)) {
            if !(p.is_file)(&manifest.join(format!("appmanifest_{id}.acf"))) {
                return Presence::Gone(Gone::ManifestRemoved);
            }
        }
    }
    if !(p.is_dir)(Path::new(&folder)) {
        return Presence::Gone(Gone::FolderRemoved);
    }
    if g.launch_kind == "exe" {
        if let Some(exe) = paths::key(&g.launch_target) {
            if paths::within(&exe, &folder) && !(p.is_file)(Path::new(&exe)) {
                return Presence::Gone(Gone::ProgramRemoved);
            }
        }
    }
    Presence::Installed
}

/// The `steamapps` folder for a game in `…\steamapps\common\<game>`.
fn steam_manifest(folder: &str) -> Option<PathBuf> {
    let common = paths::parent(folder)?;
    if !common.ends_with("\\steamapps\\common") {
        return None;
    }
    paths::parent(&common).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYS: &str = "C:\\Windows\\System32";
    const LAUNCHER: &str = "C:\\Launchers\\Steamish\\steam.exe";

    fn game(platform: &str, title: &str, dir: Option<&str>, target: &str) -> GameRef {
        GameRef {
            title: title.into(),
            platform: platform.into(),
            install_dir: dir.map(Into::into),
            launch_kind: if target.contains(':')
                && !target.contains("://")
                && !target.starts_with("shell:")
            {
                "exe"
            } else {
                "uri"
            }
            .into(),
            launch_target: target.into(),
            ..Default::default()
        }
    }

    fn entry(key: &str, loc: Option<&str>, un: Option<&str>) -> UninstallEntry {
        UninstallEntry {
            hive: Some(Hive::Machine64),
            key: key.into(),
            display_name: Some(format!("Name of {key}")),
            install_location: loc.map(Into::into),
            uninstall_string: un.map(Into::into),
            ..Default::default()
        }
    }

    fn named(name: &str, key: &str, loc: Option<&str>, un: Option<&str>) -> UninstallEntry {
        UninstallEntry {
            display_name: Some(name.into()),
            ..entry(key, loc, un)
        }
    }

    struct Pc {
        entries: Vec<UninstallEntry>,
        schemes: Vec<String>,
        launchers: Vec<String>,
        library: Vec<String>,
        files: Vec<String>,
    }

    impl Pc {
        fn new(entries: Vec<UninstallEntry>) -> Pc {
            Pc {
                entries,
                schemes: vec!["steam".into(), "uplay".into()],
                launchers: vec!["c:\\launchers\\steamish".into()],
                library: vec![],
                files: vec![
                    LAUNCHER.into(),
                    "C:\\Launchers\\Store\\store.exe".into(),
                    "D:\\Client\\client.exe".into(),
                    "C:\\Launchers\\Ubi\\upc.exe".into(),
                    "D:\\Games\\Alpha\\unins000.exe".into(),
                    "C:\\Program Files\\Common Files\\Maker\\Cleanup.exe".into(),
                ],
            }
        }

        fn plan(&self, g: &GameRef) -> Plan {
            let exists = |p: &Path| {
                self.files
                    .iter()
                    .any(|f| Path::new(f).as_os_str().eq_ignore_ascii_case(p.as_os_str()))
            };
            plan(
                g,
                &Facts {
                    entries: &self.entries,
                    link_schemes: &self.schemes,
                    launcher_dirs: &self.launchers,
                    other_folders: &self.library,
                    system_dir: Path::new(SYS),
                    exists: &exists,
                },
            )
        }
    }

    fn run_of(p: Plan) -> (Command, Found, String) {
        match p {
            Plan::Run {
                command,
                found,
                entry,
                ..
            } => (command, found, entry.key),
            other => panic!("expected Run, got {other:?}"),
        }
    }

    #[test]
    fn launcher_games_use_their_launchers_own_entry() {
        let pc = Pc::new(vec![
            entry(
                "Steam App 4242",
                Some("D:\\Lib\\steamapps\\common\\Alpha"),
                Some(&format!("\"{LAUNCHER}\" steam://uninstall/4242")),
            ),
            entry(
                "EpicGames-AppAlpha",
                Some("D:\\Beta"),
                Some("\"C:\\Launchers\\Store\\store.exe\" \"store://apps/ns:item:AppAlpha?action=uninstall\""),
            ),
            entry(
                "Uplay Install 77",
                Some("D:/Gamma/"),
                Some("\"C:\\Launchers\\Ubi\\upc.exe\" uplay://uninstall/77"),
            ),
            entry(
                "Riot Game alpha.live",
                Some("D:/Client/alpha/live"),
                Some("\"D:\\Client\\client.exe\" --uninstall-product=alpha --uninstall-patchline=live"),
            ),
        ]);
        let steam = game(
            "steam",
            "Alpha",
            Some("D:\\Lib\\steamapps\\common\\Alpha"),
            "steam://rungameid/4242",
        );
        let (c, found, key) = run_of(pc.plan(&steam));
        assert_eq!(
            (found, key.as_str()),
            (Found::LauncherEntry, "Steam App 4242")
        );
        assert_eq!(c.args, ["steam://uninstall/4242"]);

        let mut epic = game("epic", "Beta", Some("D:\\Beta"), "store://x");
        epic.external_id = Some("AppAlpha".into());
        let (c, _, key) = run_of(pc.plan(&epic));
        assert_eq!(key, "EpicGames-AppAlpha");
        assert_eq!(c.args, ["store://apps/ns:item:AppAlpha?action=uninstall"]);

        let ubi = game("ubisoft", "Gamma", Some("D:\\Gamma"), "uplay://launch/77/0");
        assert_eq!(run_of(pc.plan(&ubi)).2, "Uplay Install 77");

        let mut riot = game(
            "riot",
            "Delta",
            Some("D:\\Client\\alpha\\live"),
            "D:/Client/client.exe",
        );
        riot.external_id = Some("alpha.live".into());
        let (c, _, key) = run_of(pc.plan(&riot));
        assert_eq!(key, "Riot Game alpha.live");
        assert_eq!(c.program, PathBuf::from("D:\\Client\\client.exe"));
    }

    #[test]
    fn steam_and_ubisoft_fall_back_to_their_link_only_when_the_handler_is_registered() {
        let mut pc = Pc::new(vec![entry("Steam App 5", None, None)]);
        let g = game(
            "steam",
            "Alpha",
            Some("D:\\Lib\\steamapps\\common\\Alpha"),
            "steam://rungameid/5",
        );
        assert_eq!(
            pc.plan(&g),
            Plan::OpenLink {
                link: "steam://uninstall/5".into(),
                via: "Steam",
                found: Found::LauncherLink
            }
        );
        pc.schemes.clear();
        assert_eq!(
            pc.plan(&g),
            Plan::InstalledApps {
                search: "Alpha".into(),
                reason: Reason::LauncherEntryMissing
            }
        );
        // an id that cannot be trusted never reaches a link
        let mut odd = game("steam", "Odd", None, "steam://open/games");
        odd.steam_appid = Some(-1);
        odd.external_id = Some("4294967296".into());
        assert!(matches!(pc.plan(&odd), Plan::InstalledApps { .. }));
        // an Epic id with odd characters is never used to look up an entry
        let mut epic = game("epic", "E", None, "x://y");
        epic.external_id = Some("App\\..\\Other".into());
        assert!(matches!(pc.plan(&epic), Plan::InstalledApps { .. }));
    }

    #[test]
    fn a_launcher_entry_with_an_unsafe_command_is_not_run() {
        let pc = Pc::new(vec![entry(
            "Steam App 9",
            None,
            Some("C:\\Windows\\System32\\cmd.exe /c del x"),
        )]);
        let mut g = game("steam", "Alpha", None, "steam://rungameid/9");
        // the link fallback still works, because it never used the entry's command
        assert!(matches!(pc.plan(&g), Plan::OpenLink { .. }));
        g.platform = "riot".into();
        g.external_id = Some("x.live".into());
        let pc = Pc::new(vec![entry(
            "Riot Game x.live",
            None,
            Some("C:\\Windows\\System32\\cmd.exe /c del x"),
        )]);
        assert!(matches!(
            pc.plan(&g),
            Plan::InstalledApps {
                reason: Reason::Unsafe(CommandError::Refused(_)),
                ..
            }
        ));
    }

    #[test]
    fn hand_added_games_use_an_entry_only_when_it_clearly_matches_their_folder() {
        let pc = Pc::new(vec![
            entry(
                "{GUID-ALPHA}",
                None,
                Some("\"D:\\Games\\Alpha\\unins000.exe\""),
            ),
            named(
                "Beta",
                "{GUID-BETA}",
                Some("D:\\Beta Game\\"),
                Some("\"C:\\Program Files\\Common Files\\Maker\\Cleanup.exe\" uninstall_game -id beta"),
            ),
        ]);
        // the uninstaller lives in the game's folder
        let alpha = game("manual", "Alpha", None, "D:\\Games\\Alpha\\alpha.exe");
        let (_, found, key) = run_of(pc.plan(&alpha));
        assert_eq!((found, key.as_str()), (Found::FolderEntry, "{GUID-ALPHA}"));
        // install location is exactly the folder
        let beta = game(
            "standalone",
            "Beta",
            Some("D:\\Beta Game"),
            "D:\\Beta Game\\beta.exe",
        );
        let (c, _, key) = run_of(pc.plan(&beta));
        assert_eq!(key, "{GUID-BETA}");
        assert_eq!(c.args, ["uninstall_game", "-id", "beta"]);
        // a subfolder of the registered location, with nothing else of the library there
        let sub = game(
            "standalone",
            "Beta",
            None,
            "D:\\Beta Game\\Bin\\Win64\\beta.exe",
        );
        assert_eq!(run_of(pc.plan(&sub)).2, "{GUID-BETA}");
        // nothing matches
        let other = game(
            "manual",
            "Gamma",
            Some("D:\\Games\\Gamma"),
            "D:\\Games\\Gamma\\g.exe",
        );
        assert_eq!(
            pc.plan(&other),
            Plan::RemoveFromLaunched {
                reason: Reason::NoEntry
            }
        );
    }

    #[test]
    fn shared_folders_launcher_folders_and_drive_roots_never_match() {
        let mut pc = Pc::new(vec![
            entry(
                "Launcher",
                Some("C:\\Launchers\\Steamish"),
                Some(&format!("\"{LAUNCHER}\"")),
            ),
            entry(
                "Container",
                Some("D:\\Games"),
                Some("\"D:\\Games\\Alpha\\unins000.exe\""),
            ),
            entry(
                "Root",
                Some("D:\\"),
                Some("\"D:\\Games\\Alpha\\unins000.exe\""),
            ),
        ]);
        // a tool inside the launcher's folder must never get the launcher's uninstaller
        let tool = game(
            "standalone",
            "Tool",
            None,
            "C:\\Launchers\\Steamish\\bin\\tool.exe",
        );
        assert_eq!(
            pc.plan(&tool),
            Plan::RemoveFromLaunched {
                reason: Reason::SharedFolder
            }
        );
        // an entry for a parent folder that also holds other library games is not trusted
        pc.entries.remove(0);
        pc.entries[0].uninstall_string = Some(format!("\"{LAUNCHER}\""));
        pc.entries[1].uninstall_string = Some(format!("\"{LAUNCHER}\""));
        pc.library = vec!["d:\\games\\gamma".into(), "d:\\games\\delta".into()];
        let beta = game("standalone", "Beta", None, "D:\\Games\\Beta\\b.exe");
        assert_eq!(
            pc.plan(&beta),
            Plan::RemoveFromLaunched {
                reason: Reason::NoEntry
            }
        );
        // a game whose folder is a drive root, or holds other games, is never matched
        let root = game("standalone", "Root", Some("D:\\"), "D:\\x.exe");
        assert_eq!(
            pc.plan(&root),
            Plan::RemoveFromLaunched {
                reason: Reason::SharedFolder
            }
        );
        let parent = game(
            "standalone",
            "Parent",
            Some("D:\\Games"),
            "D:\\Games\\p.exe",
        );
        assert_eq!(
            pc.plan(&parent),
            Plan::RemoveFromLaunched {
                reason: Reason::SharedFolder
            }
        );
    }

    #[test]
    fn two_candidate_entries_are_ambiguous_and_hidden_or_empty_ones_ignored() {
        let mut hidden = entry(
            "Hidden",
            Some("D:\\Alpha"),
            Some("\"D:\\Games\\Alpha\\unins000.exe\""),
        );
        hidden.system_component = true;
        let pc = Pc::new(vec![
            entry(
                "One",
                Some("D:\\Alpha"),
                Some("\"D:\\Games\\Alpha\\unins000.exe\""),
            ),
            entry(
                "Two",
                Some("D:/Alpha/"),
                Some("\"D:\\Games\\Alpha\\unins000.exe\""),
            ),
            entry("Left behind", Some("D:\\Alpha"), None),
            hidden,
        ]);
        let g = game("manual", "Alpha", Some("D:\\Alpha"), "D:\\Alpha\\a.exe");
        assert_eq!(
            pc.plan(&g),
            Plan::RemoveFromLaunched {
                reason: Reason::Ambiguous(2)
            }
        );
    }

    #[test]
    fn every_launcher_platform_without_an_entry_goes_to_installed_apps() {
        let pc = Pc::new(vec![]);
        for p in [
            "steam",
            "epic",
            "ubisoft",
            "riot",
            "gog",
            "ea",
            "battlenet",
            "amazon",
            "itch",
            "rockstar",
            "something-new",
        ] {
            let mut g = game(p, "Alpha", Some("D:\\Some\\Alpha"), "x://y");
            g.external_id = Some("1".into());
            let want = if p == "steam" {
                // Steam's own link still works without an entry
                Plan::OpenLink {
                    link: "steam://uninstall/1".into(),
                    via: "Steam",
                    found: Found::LauncherLink,
                }
            } else {
                Plan::InstalledApps {
                    search: "Alpha".into(),
                    reason: Reason::LauncherEntryMissing,
                }
            };
            assert_eq!(pc.plan(&g), want, "{p}");
        }
        for p in ["manual", "standalone"] {
            let g = game(
                p,
                "Alpha",
                Some("D:\\Some\\Alpha"),
                "D:\\Some\\Alpha\\a.exe",
            );
            assert_eq!(
                pc.plan(&g),
                Plan::RemoveFromLaunched {
                    reason: Reason::NoEntry
                },
                "{p}"
            );
        }
    }

    #[test]
    fn battle_net_games_use_the_key_launched_1_found_them_by() {
        let pc = Pc::new(vec![entry(
            "Some Game",
            Some("C:\\Games\\Some Game"),
            Some("\"C:\\Launchers\\Store\\store.exe\" --uninstall --game=sg"),
        )]);
        let mut g = game(
            "battlenet",
            "Some Game",
            Some("C:\\Games\\Some Game"),
            "x://y",
        );
        g.external_id = Some("Some Game".into());
        let (c, found, key) = run_of(pc.plan(&g));
        assert_eq!((found, key.as_str()), (Found::LauncherEntry, "Some Game"));
        assert_eq!(c.args, ["--uninstall", "--game=sg"]);
    }

    #[test]
    fn unrelated_uninstallers_deeper_in_the_folder_need_the_games_name() {
        let un = "\"D:\\Tools\\Other\\unins000.exe\"";
        let pc = Pc::new(vec![named("Other Thing", "{OTHER}", None, Some(un))]);
        let mut pc = pc;
        pc.files.push("D:\\Tools\\Other\\unins000.exe".into());
        let g = game("manual", "Tool Game", None, "D:\\Tools\\game.exe");
        assert_eq!(
            pc.plan(&g),
            Plan::RemoveFromLaunched {
                reason: Reason::NoEntry
            }
        );
        pc.entries[0].display_name = Some("Tool Game™".into());
        assert_eq!(run_of(pc.plan(&g)).2, "{OTHER}");
    }

    #[test]
    fn an_emulator_suites_entry_is_not_given_to_a_game_inside_it() {
        let mut pc = Pc::new(vec![named(
            "Suite",
            "{SUITE}",
            Some("D:\\Suite"),
            Some("\"D:\\Games\\Alpha\\unins000.exe\""),
        )]);
        let g = game("manual", "Suite", None, "D:\\Suite\\Extra\\x.exe");
        assert_eq!(run_of(pc.plan(&g)).2, "{SUITE}");
        // the suite's emulated games are other games in that folder
        pc.library = vec!["d:\\suite\\roms\\a.zip".into()];
        assert_eq!(
            pc.plan(&g),
            Plan::RemoveFromLaunched {
                reason: Reason::NoEntry
            }
        );
    }

    #[test]
    fn store_apps_and_emulated_games() {
        let pc = Pc::new(vec![]);
        let x = game(
            "xbox",
            "Store Game",
            Some("C:\\Program Files\\WindowsApps\\Pub.Game_1.0.0.0_x64__abc"),
            "shell:AppsFolder\\Pub.Game_abc!App",
        );
        assert_eq!(
            pc.plan(&x),
            Plan::InstalledApps {
                search: "Store Game".into(),
                reason: Reason::PackagedApp
            }
        );
        assert_eq!(x.package_family().as_deref(), Some("Pub.Game_abc"));
        let mut rom = game("emulator", "Rom", None, "D:\\Emu\\emu.exe");
        rom.external_id = Some("D:\\Emu\\roms\\rom.zip".into());
        assert_eq!(
            pc.plan(&rom),
            Plan::RemoveFromLaunched {
                reason: Reason::Emulated
            }
        );
        assert_eq!(rom.folder_key(), None);
        assert_eq!(
            rom.space_path(),
            Some(PathBuf::from("d:\\emu\\roms\\rom.zip"))
        );
    }

    fn probe<'a>(
        entries: &'a [UninstallEntry],
        is_dir: &'a dyn Fn(&Path) -> bool,
        is_file: &'a dyn Fn(&Path) -> bool,
        pkg: &'a dyn Fn(&str) -> Option<bool>,
    ) -> Probe<'a> {
        Probe {
            entries,
            drives: &['C', 'D'],
            is_dir,
            is_file,
            package_installed: pkg,
        }
    }

    fn has(list: &[&str], p: &Path) -> bool {
        list.iter().any(|f| paths::key(f) == paths::path_key(p))
    }

    #[test]
    fn finished_uninstalls_are_noticed() {
        let un = format!("\"{LAUNCHER}\" steam://uninstall/4242");
        let live = vec![entry("Steam App 4242", None, Some(&un))];
        let dir = "D:\\Lib\\steamapps\\common\\Alpha";
        let g = game("steam", "Alpha", Some(dir), "steam://rungameid/4242");
        let pc = Pc::new(live.clone());
        let p = pc.plan(&g);

        let dirs = [dir];
        let files = ["D:\\Lib\\steamapps\\appmanifest_4242.acf"];
        let is_dir = |p: &Path| has(&dirs, p);
        let is_file = |p: &Path| has(&files, p);
        let no_pkg = |_: &str| None;
        assert_eq!(
            presence(&g, &p, &probe(&live, &is_dir, &is_file, &no_pkg)),
            Presence::Installed
        );
        // Steam empties the key rather than deleting it
        let emptied = vec![entry("Steam App 4242", None, None)];
        assert_eq!(
            presence(&g, &p, &probe(&emptied, &is_dir, &is_file, &no_pkg)),
            Presence::Gone(Gone::EntryRemoved)
        );
        // the manifest going away is enough even while the entry is still there
        let none = |_: &Path| false;
        assert_eq!(
            presence(&g, &p, &probe(&live, &is_dir, &none, &no_pkg)),
            Presence::Gone(Gone::ManifestRemoved)
        );
    }

    #[test]
    fn folders_programs_packages_and_missing_drives() {
        let no_pkg = |_: &str| None;
        let p = Plan::RemoveFromLaunched {
            reason: Reason::NoEntry,
        };
        let g = game("manual", "Alpha", Some("D:\\Alpha"), "D:\\Alpha\\a.exe");
        let dirs = ["D:\\Alpha"];
        let is_dir = |p: &Path| has(&dirs, p);
        let yes = |_: &Path| true;
        let no = |_: &Path| false;
        assert_eq!(
            presence(&g, &p, &probe(&[], &is_dir, &yes, &no_pkg)),
            Presence::Installed
        );
        // saves left behind in the folder, but the program is gone
        assert_eq!(
            presence(&g, &p, &probe(&[], &is_dir, &no, &no_pkg)),
            Presence::Gone(Gone::ProgramRemoved)
        );
        assert_eq!(
            presence(&g, &p, &probe(&[], &no, &no, &no_pkg)),
            Presence::Gone(Gone::FolderRemoved)
        );
        // an unplugged drive is not an uninstall
        let e = game("manual", "Ext", Some("E:\\Ext"), "E:\\Ext\\e.exe");
        assert_eq!(
            presence(&e, &p, &probe(&[], &no, &no, &no_pkg)),
            Presence::Unknown(Unknown::DriveMissing)
        );
        // Store apps are checked by package family, whatever their versioned folder says
        let x = game(
            "xbox",
            "Store",
            Some("C:\\Program Files\\WindowsApps\\Pub.Game_1.0.0.0_x64__abc"),
            "shell:AppsFolder\\Pub.Game_abc!App",
        );
        let installed = |f: &str| Some(f == "Pub.Game_abc");
        let removed = |_: &str| Some(false);
        assert_eq!(
            presence(&x, &p, &probe(&[], &no, &no, &installed)),
            Presence::Installed
        );
        assert_eq!(
            presence(&x, &p, &probe(&[], &yes, &yes, &removed)),
            Presence::Gone(Gone::PackageRemoved)
        );
        let mut rom = game("emulator", "Rom", None, "D:\\Emu\\emu.exe");
        rom.external_id = Some("D:\\Emu\\roms\\rom.zip".into());
        assert_eq!(
            presence(&rom, &p, &probe(&[], &no, &no, &no_pkg)),
            Presence::Gone(Gone::FileRemoved)
        );
        let nothing = game("steam", "Nowhere", None, "steam://rungameid/3");
        assert_eq!(
            presence(&nothing, &p, &probe(&[], &no, &no, &no_pkg)),
            Presence::Unknown(Unknown::NothingToCheck)
        );
    }

    #[test]
    fn plans_describe_what_will_run() {
        let pc = Pc::new(vec![entry(
            "Steam App 1",
            None,
            Some(&format!("\"{LAUNCHER}\" steam://uninstall/1")),
        )]);
        let g = game("steam", "Alpha", None, "steam://rungameid/1");
        let d = pc.plan(&g).describe("Alpha");
        assert!(d.starts_with("Steam will uninstall Alpha."), "{d}");
        assert!(d.contains("steam://uninstall/1"), "{d}");
    }
}
