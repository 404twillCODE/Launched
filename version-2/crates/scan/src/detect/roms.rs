//! ROM libraries. Finds RetroBat installs and other ROM folders (a folder whose sub-folders are
//! named for consoles), finds installed emulators, and builds each ROM's launch command:
//! RetroBat's launcher for ROMs inside a RetroBat install, otherwise a standalone emulator or
//! RetroArch with a matching core. Loose ROMs in the user's own folders are found by extension.

use super::systems::{self, System};
use super::{retrobat, Ctx};
use crate::classify;
use crate::model::{dir_key, key_within, Install, Launch, Platform, SizeSource, Source};
use crate::{titles, util};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

/// Upper bound on folders the emulator / ROM-folder search opens.
const SEARCH_BUDGET: usize = 6000;
/// Upper bound on folders opened below one console folder.
const SYSTEM_BUDGET: usize = 3000;

/// Folders inside ROM trees that hold media, saves or firmware rather than games.
const NOT_ROM_DIRS: &[&str] = &[
    "media",
    "images",
    "videos",
    "manuals",
    "music",
    "downloaded_images",
    "downloaded_media",
    "screenshots",
    "saves",
    "save",
    "savestates",
    "states",
    "bios",
    "cheats",
    "shaders",
    "overlays",
    "themes",
    "cores",
    "logs",
    "cache",
    "thumbnails",
    "boxart",
    "covers",
    "marquees",
    "snaps",
    "wheel",
    "fanart",
];

/// Folder-name fragments worth searching below a drive root.
const HINTS: &[&str] = &[
    "emu",
    "retro",
    "rom",
    "game",
    "console",
    "arcade",
    "nintendo",
    "sega",
    "playstation",
    "dolphin",
    "pcsx",
    "mame",
    "launchbox",
    "batocera",
    "program files",
    "apps",
    "portable",
];

fn hinted(name: &str) -> bool {
    HINTS.iter().any(|h| name.contains(h))
}

/// A folder whose children are console folders.
fn is_rom_root(subdir_names: &[String]) -> bool {
    let consoles: Vec<&String> = subdir_names
        .iter()
        .filter(|n| systems::for_folder(n).is_some())
        .collect();
    // two console folders, or one whose name is too specific to be a coincidence ("gamecube")
    consoles.len() >= 2 || consoles.iter().any(|n| systems::fold(n).len() >= 6)
}

#[derive(Default)]
struct Found {
    tools: Vec<PathBuf>,
    rom_roots: Vec<PathBuf>,
    retrobat: Vec<PathBuf>,
}

/// Breadth-first search below `bases` (each with its own depth budget).
fn search(cx: &Ctx, bases: &[(PathBuf, usize, bool)], found: &mut Found) {
    let patterns = systems::tool_patterns();
    let mut seen = HashSet::new();
    let mut q: VecDeque<(PathBuf, usize, bool)> = VecDeque::new();
    for b in bases {
        if b.0.is_dir() && seen.insert(dir_key(&b.0)) {
            q.push_back(b.clone());
        }
    }
    let mut opened = 0;
    while let Some((dir, left, picky)) = q.pop_front() {
        if opened >= SEARCH_BUDGET || cx.cancelled() {
            break;
        }
        opened += 1;
        let entries = util::list_dir(&dir);
        let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
        for e in entries {
            if e.is_dir {
                subdirs.push((e.name, e.path));
            } else if e.name == "retrobat.exe" {
                found.retrobat.push(dir.clone());
            } else if e.name.ends_with(".exe")
                && patterns.iter().any(|p| systems::exe_matches(p, &e.name))
            {
                found.tools.push(e.path);
            }
        }
        let names: Vec<String> = subdirs.iter().map(|(n, _)| n.clone()).collect();
        if is_rom_root(&names) {
            found.rom_roots.push(dir.clone());
            continue;
        }
        if left == 0 {
            continue;
        }
        for (name, path) in subdirs {
            if NOT_ROM_DIRS.contains(&name.as_str())
                || name.starts_with('$')
                || name.starts_with('.')
                || classify::is_blocked(&path)
            {
                continue;
            }
            // below a drive root only promising names are followed; deeper, everything
            let hint = hinted(&name);
            if picky && !hint {
                continue;
            }
            if seen.insert(dir_key(&path)) {
                q.push_back((path, left - 1, false));
            }
        }
    }
    cx.control.visited(opened as u64);
}

fn tool(tools: &[PathBuf], patterns: &[&str]) -> Option<PathBuf> {
    patterns.iter().find_map(|p| {
        tools
            .iter()
            .find(|t| systems::exe_matches(p, &util::file_name_lower(t)))
            .cloned()
    })
}

/// Executable and argument template for running `sys` outside RetroBat.
fn standalone(sys: &System, tools: &[PathBuf]) -> Option<(PathBuf, String)> {
    for e in sys.emulators {
        if let Some(exe) = tool(tools, e.exes) {
            return Some((exe, e.args.to_string()));
        }
    }
    let ra = tool(tools, &[systems::RETROARCH])?;
    let cores = ra.parent()?.join("cores");
    sys.cores.iter().find_map(|c| {
        let core = cores.join(format!("{c}_libretro.dll"));
        core.is_file()
            .then(|| (ra.clone(), format!("-L \"{}\" {{rom}}", core.display())))
    })
}

fn is_bios(name_lower: &str) -> bool {
    name_lower.contains("bios")
        || name_lower.starts_with("scph")
        || name_lower.starts_with("[bios]")
}

/// ROM files below a console folder: playlists first, then images, raw tracks, archives.
fn rom_files(dir: &Path, accepts: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let rank = |p: &PathBuf| match util::ext_lower(p).as_str() {
        "m3u" => 0,
        "cue" | "gdi" | "ccd" => 1,
        "bin" | "img" => 3,
        // an archive is only picked when the game has no unpacked copy beside it
        "zip" | "7z" => 4,
        _ => 2,
    };
    let mut files = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    let mut opened = 0;
    while let Some((d, depth)) = stack.pop() {
        opened += 1;
        if opened > SYSTEM_BUDGET {
            break;
        }
        for e in util::list_dir(&d) {
            if e.is_dir {
                if depth < 3 && !NOT_ROM_DIRS.contains(&e.name.as_str()) && !e.name.starts_with('.')
                {
                    stack.push((e.path, depth + 1));
                }
            } else if accepts(&util::ext_lower(&e.path))
                && !e.name.starts_with('.')
                && !is_bios(&e.name)
            {
                files.push(e.path);
            }
        }
    }
    files.sort_by_cached_key(|p| (rank(p), dir_key(p)));
    files
}

/// How the ROMs of one console folder are started.
struct Runner<'a> {
    exe: &'a Path,
    /// Argument template with `{rom}`.
    args: &'a str,
    tag: &'a str,
    source: Source,
}

struct Out {
    installs: Vec<Install>,
    seen_files: HashSet<String>,
    /// (console tag, normalised title): one entry per game, not per disc or track
    seen_titles: HashSet<(String, String)>,
}

fn add_roms(out: &mut Out, sys_dir: &Path, files: Vec<PathBuf>, r: &Runner) {
    if files.is_empty() || !r.exe.is_file() {
        return;
    }
    let listed = retrobat::gamelist(sys_dir);
    for rom in files {
        if !out.seen_files.insert(dir_key(&rom)) {
            continue;
        }
        let rel = rom
            .strip_prefix(sys_dir)
            .map(|p| retrobat::rel_key(&p.to_string_lossy()))
            .unwrap_or_default();
        let entry = listed.get(&rel);
        if entry.is_some_and(|e| e.hidden) {
            continue;
        }
        let stem = rom
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let title = entry
            .and_then(|e| e.name.clone())
            .unwrap_or_else(|| titles::rom_title(&stem));
        if title.trim().is_empty()
            || !out
                .seen_titles
                .insert((r.tag.to_string(), titles::normalize(&title)))
        {
            continue;
        }
        let quoted = format!("\"{}\"", rom.display());
        let size = std::fs::metadata(&rom).ok().map(|m| m.len());
        let mut i = Install::new(
            Platform::Emulator,
            title,
            Launch::exe(r.exe, r.args.replace("{rom}", &quoted)),
            r.source,
        )
        .with_id(dir_key(&rom))
        .with_exe(Some(r.exe.to_path_buf()))
        .with_size(size, SizeSource::File);
        i.tags = vec![r.tag.to_string()];
        i.cover = retrobat::cover(sys_dir, &stem, entry.and_then(|e| e.thumbnail.as_deref()));
        out.installs.push(i);
    }
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let env = cx.env;
    // where to look: drive roots (promising names only), the user's usual folders, program folders
    let mut bases: Vec<(PathBuf, usize, bool)> =
        env.drives.iter().map(|d| (d.clone(), 3, true)).collect();
    if let Some(u) = &env.user_profile {
        bases.extend(["Desktop", "Documents", "Downloads", "Games"].map(|s| (u.join(s), 3, false)));
    }
    if let Some(la) = &env.local_app_data {
        bases.push((la.join("Programs"), 2, false));
    }
    bases.extend(cx.opts.folders.iter().map(|f| (f.clone(), 3, false)));
    let mut found = Found::default();
    search(cx, &bases, &mut found);

    // RetroBat installs and the emulators they bundle
    let mut rb_roots: Vec<PathBuf> = Vec::new();
    let mut rb_seen = HashSet::new();
    for c in retrobat::candidates(cx)
        .into_iter()
        .chain(found.retrobat.iter().cloned())
    {
        if retrobat::is_root(&c) && rb_seen.insert(dir_key(&c)) {
            rb_roots.push(c);
        }
    }
    let mut tools = std::mem::take(&mut found.tools);
    for rb in &rb_roots {
        let mut more = Found::default();
        search(cx, &[(rb.join("emulators"), 3, false)], &mut more);
        tools.extend(more.tools);
    }

    let mut out = Out {
        installs: Vec::new(),
        seen_files: HashSet::new(),
        seen_titles: HashSet::new(),
    };

    // ROM folders that belong to a RetroBat install
    let mut done_roots: HashSet<String> = HashSet::new();
    for rb in &rb_roots {
        let Some(launcher) = retrobat::launcher(rb) else {
            continue;
        };
        let roms = retrobat::roms_dir(rb);
        if !done_roots.insert(dir_key(&roms)) {
            continue;
        }
        let es = retrobat::systems(rb);
        for sys_dir in util::subdirs(&roms) {
            if cx.cancelled() {
                return out.installs;
            }
            let folder = sys_dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let args = format!("-system {folder} -rom {{rom}}");
            let (files, tag) = match (es.get(&folder), systems::for_folder(&folder)) {
                (Some(e), known) => {
                    let files = rom_files(&sys_dir, &|x| e.exts.iter().any(|y| y == x));
                    (
                        files,
                        known.map_or(e.fullname.clone(), |s| s.name.to_string()),
                    )
                }
                (None, Some(s)) => (rom_files(&sys_dir, &|x| s.accepts(x)), s.name.to_string()),
                (None, None) => continue,
            };
            let r = Runner {
                exe: &launcher,
                args: &args,
                tag: &tag,
                source: Source::RetrobatRom,
            };
            add_roms(&mut out, &sys_dir, files, &r);
        }
    }

    // other ROM folders, run with standalone emulators
    let mut resolved: HashMap<&'static str, Option<(PathBuf, String)>> = HashMap::new();
    let rb_keys: Vec<String> = rb_roots.iter().map(|r| dir_key(r)).collect();
    for root in &found.rom_roots {
        let k = dir_key(root);
        if done_roots.contains(&k) || rb_keys.iter().any(|r| key_within(&k, r)) {
            continue;
        }
        for sys_dir in util::subdirs(root) {
            if cx.cancelled() {
                return out.installs;
            }
            let Some(sys) =
                systems::for_folder(&sys_dir.file_name().unwrap_or_default().to_string_lossy())
            else {
                continue;
            };
            let Some((exe, args)) = resolved
                .entry(sys.id)
                .or_insert_with(|| standalone(sys, &tools))
                .clone()
            else {
                continue; // no emulator for this console is installed
            };
            let files = rom_files(&sys_dir, &|x| sys.accepts(x));
            let r = Runner {
                exe: &exe,
                args: &args,
                tag: sys.name,
                source: Source::EmulatorRom,
            };
            add_roms(&mut out, &sys_dir, files, &r);
        }
    }

    // loose ROMs in the user's folders, recognised by unambiguous extensions
    for f in &cx.opts.folders {
        let mut by_sys: HashMap<&'static str, Vec<PathBuf>> = HashMap::new();
        for rom in rom_files(f, &|x| systems::for_extension(x).is_some()) {
            if let Some(s) = systems::for_extension(&util::ext_lower(&rom)) {
                by_sys.entry(s.id).or_default().push(rom);
            }
        }
        for sys in systems::SYSTEMS {
            let Some(files) = by_sys.remove(sys.id) else {
                continue;
            };
            let Some((exe, args)) = resolved
                .entry(sys.id)
                .or_insert_with(|| standalone(sys, &tools))
                .clone()
            else {
                continue;
            };
            for rom in files {
                let dir = rom.parent().unwrap_or(f).to_path_buf();
                let r = Runner {
                    exe: &exe,
                    args: &args,
                    tag: sys.name,
                    source: Source::EmulatorRom,
                };
                add_roms(&mut out, &dir, vec![rom], &r);
            }
        }
    }
    out.installs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testing;
    use crate::sys::MemRegistry;
    use crate::ScanOptions;

    #[test]
    fn retrobat_install() {
        let t = tempfile::tempdir().unwrap();
        let drive = t.path().join("drive");
        let rb = drive.join("RetroBat");
        testing::write(&rb.join("retrobat.exe"), "x");
        testing::write(
            &rb.join("emulationstation").join("emulatorLauncher.exe"),
            "x",
        );
        testing::write(
            &rb.join("emulationstation")
                .join(".emulationstation")
                .join("es_systems.cfg"),
            include_str!("../../tests/fixtures/retrobat/es_systems.cfg"),
        );
        let gb = rb.join("roms").join("gb");
        testing::write(
            &gb.join("gamelist.xml"),
            include_str!("../../tests/fixtures/retrobat/gamelist.xml"),
        );
        testing::write(&gb.join("Quest, The - Part II (Europe).zip"), "rom");
        testing::write(&gb.join("Hidden Thing (USA).zip"), "rom");
        testing::write(&gb.join("Plain Game (USA) (Rev 1).gb"), "rom");
        testing::write(
            &gb.join("media")
                .join("box2dfront")
                .join("Quest, The - Part II (Europe).png"),
            "img",
        );
        testing::write(
            &gb.join("manuals").join("Plain Game (USA) (Rev 1).gb"),
            "not a rom",
        );
        testing::write(
            &rb.join("roms").join("oddconsole").join("Strange.odd"),
            "rom",
        );
        testing::write(&rb.join("roms").join("windows").join("Game.lnk"), "x");
        let mut env = testing::env(t.path(), MemRegistry::new());
        env.drives = vec![drive];
        let mut found = testing::run(&env, &ScanOptions::default(), detect);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Plain Game", "Strange", "The Quest: Part II"]);
        let q = &found[2];
        assert_eq!(q.source, Source::RetrobatRom);
        assert_eq!(q.tags, ["Game Boy"]);
        assert!(
            q.launch.args.starts_with("-system gb -rom \""),
            "{}",
            q.launch.args
        );
        assert!(q.cover.is_some());
        assert_eq!(q.size_bytes, Some(3));
        assert_eq!(found[1].tags, ["Odd Console"]);
    }

    #[test]
    fn standalone_emulators_and_loose_roms() {
        let t = tempfile::tempdir().unwrap();
        let drive = t.path().join("drive");
        testing::write(&drive.join("Emulators").join("mGBA").join("mGBA.exe"), "x");
        testing::write(
            &drive.join("Emulators").join("Dolphin").join("Dolphin.exe"),
            "x",
        );
        let roms = drive.join("Games").join("ROMs");
        testing::write(&roms.join("GBA").join("Sky Kingdom (USA).gba"), "rom");
        testing::write(&roms.join("GameCube").join("Island Party (USA).rvz"), "rom");
        testing::write(&roms.join("PS2").join("Unrunnable (USA).iso"), "rom");
        let mine = t.path().join("Mine");
        testing::write(&mine.join("stuff").join("Pocket Hero.gba"), "rom");
        testing::write(&mine.join("stuff").join("disc.iso"), "not identifiable");
        let mut env = testing::env(t.path(), MemRegistry::new());
        env.drives = vec![drive.clone()];
        let opts = ScanOptions {
            folders: vec![mine],
            ..Default::default()
        };
        let mut found = testing::run(&env, &opts, detect);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Island Party", "Pocket Hero", "Sky Kingdom"]);
        assert!(found[0]
            .launch
            .target
            .to_lowercase()
            .ends_with("dolphin.exe"));
        assert!(found[0].launch.args.starts_with("-b -e \""));
        assert!(found[2].launch.args.starts_with("-f \""));
    }

    #[test]
    fn multi_disc_games_appear_once() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("psx");
        for f in [
            "Long Saga (USA).m3u",
            "Long Saga (USA) (Disc 1).cue",
            "Long Saga (USA) (Disc 1).bin",
            "Long Saga (USA) (Disc 2).cue",
        ] {
            testing::write(&d.join(f), "x");
        }
        let sys = systems::for_id("psx").unwrap();
        let files = rom_files(&d, &|x| sys.accepts(x));
        assert_eq!(util::ext_lower(&files[0]), "m3u");
        let mut out = Out {
            installs: Vec::new(),
            seen_files: HashSet::new(),
            seen_titles: HashSet::new(),
        };
        let exe = t.path().join("emu.exe");
        testing::write(&exe, "x");
        let r = Runner {
            exe: &exe,
            args: "{rom}",
            tag: "PlayStation",
            source: Source::EmulatorRom,
        };
        add_roms(&mut out, &d, files, &r);
        assert_eq!(out.installs.len(), 1);
    }
}
