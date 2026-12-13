//! ROM games, however they are run. Finds ROM folders (RetroBat's `roms\<system>` tree or any
//! folder named for a console, plus unambiguous ROM extensions in user scan roots), finds the
//! installed emulators, and builds the right launch command per system:
//! RetroBat's `emulatorLauncher.exe` when the ROM lives in a RetroBat install, otherwise a
//! standalone emulator (Dolphin, PCSX2, DuckStation, mGBA, ...) or a RetroArch core.

use super::retrobat;
use super::systems::{self, System};
use crate::classify;
use crate::detect::emulator::clean_rom_title;
use crate::model::*;
use crate::util;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

const MAX_DIRS: usize = 20_000;
const DEFAULT_DEPTH: usize = 3;

/// Folders never descended into (saves, art, BIOS, caches...).
const SKIP_DIRS: &[&str] = &[
    "windows",
    "$recycle.bin",
    "system volume information",
    "steamapps",
    "node_modules",
    ".git",
    "saves",
    "save",
    "savestates",
    "states",
    "screenshots",
    "bios",
    "cores",
    "shaders",
    "overlays",
    "themes",
    "manuals",
    "media",
    "images",
    "videos",
    "music",
    "cheats",
    "thumbnails",
    "logs",
    "cache",
    "downloaded_images",
    "downloaded_media",
];

/// Folder-name fragments that suggest emulation content; their subtrees get a full search.
const HINTS: &[&str] = &[
    "emu",
    "retro",
    "rom",
    "game",
    "console",
    "arcade",
    "nintendo",
    "sega",
    "sony",
    "playstation",
    "dolphin",
    "pcsx",
    "mame",
    "launchbox",
    "batocera",
    "program files",
    "programs",
    "apps",
    "software",
];

pub struct Search {
    /// Places to search for emulators, RetroBat installs and ROM folders.
    pub bases: Vec<PathBuf>,
    /// User scan roots (also searched for loose ROMs by extension).
    pub extra_roots: Vec<PathBuf>,
    /// Folders that may be RetroBat installs (registry, running processes, common paths).
    pub retrobat_hints: Vec<PathBuf>,
    /// Emulator executables already known (running processes, App Paths).
    pub known_tools: Vec<PathBuf>,
}

pub fn detect(drives: &[PathBuf], extra_roots: &[PathBuf]) -> Vec<Discovered> {
    let mut bases: Vec<PathBuf> = drives.to_vec();
    bases.extend(extra_roots.iter().cloned());
    for var in ["LOCALAPPDATA", "APPDATA", "USERPROFILE"] {
        if let Some(p) = std::env::var_os(var).map(PathBuf::from) {
            if var == "LOCALAPPDATA" {
                bases.push(p.join("Programs"));
            }
            if var == "USERPROFILE" {
                bases.extend(["Desktop", "Documents", "Downloads", "Games"].map(|d| p.join(d)));
            }
            bases.push(p);
        }
    }
    detect_in(&Search {
        bases,
        extra_roots: extra_roots.to_vec(),
        retrobat_hints: retrobat::candidate_roots(drives, extra_roots),
        known_tools: system_tools(),
    })
}

/// Emulators the system already knows about: running processes and `App Paths`.
fn system_tools() -> Vec<PathBuf> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    use winreg::enums::*;
    let pats = systems::all_tool_patterns();
    let mut out = Vec::new();
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    for p in sys.processes().values() {
        if let Some(exe) = p.exe() {
            let n = file_lower(exe);
            if pats.iter().any(|pt| systems::exe_matches(pt, &n)) {
                out.push(exe.to_path_buf());
            }
        }
    }
    for pat in pats.iter().filter(|p| !p.ends_with('*')) {
        for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let sub = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{pat}");
            if let Ok(k) = winreg::RegKey::predef(hive).open_subkey(sub) {
                if let Ok(v) = k.get_value::<String, _>("") {
                    let p = PathBuf::from(v.trim_matches('"'));
                    if p.is_file() {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

fn file_lower(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase().replace('/', "\\")
}

fn hinted(name_lower: &str) -> bool {
    HINTS.iter().any(|h| name_lower.contains(h))
}

#[derive(Default)]
struct Found {
    tools: Vec<PathBuf>,
    roots: Vec<PathBuf>,
    retrobat_dirs: Vec<PathBuf>,
}

/// Breadth-first search for emulator executables, `retrobat.exe` and ROM roots (folders
/// whose children are named for consoles).
fn explore(bases: &[PathBuf]) -> Found {
    let pats = systems::all_tool_patterns();
    let mut f = Found::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut q: VecDeque<(PathBuf, usize)> = VecDeque::new();
    for b in bases {
        if b.is_dir() && seen.insert(key(b)) {
            q.push_back((b.clone(), DEFAULT_DEPTH));
        }
    }
    let mut visited = 0usize;
    while let Some((dir, left)) = q.pop_front() {
        visited += 1;
        if visited > MAX_DIRS {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let at_drive_root = dir.parent().is_none();
        let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if util::is_reparse(&md) {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            if md.is_dir() {
                subdirs.push((name, e.path()));
            } else if name == "retrobat.exe" {
                f.retrobat_dirs.push(dir.clone());
            } else if pats.iter().any(|p| systems::exe_matches(p, &name)) {
                f.tools.push(e.path());
            }
        }
        let aliased = subdirs
            .iter()
            .filter(|(n, _)| systems::system_for_folder(n).is_some())
            .count();
        let long = subdirs.iter().any(|(n, _)| {
            systems::system_for_folder(n).is_some() && systems::normalize(n).len() >= 3
        });
        if long || aliased >= 2 {
            f.roots.push(dir.clone());
            continue; // system folders hold ROMs, not tools
        }
        for (name, path) in subdirs {
            if SKIP_DIRS.contains(&name.as_str()) || classify::is_blocked_path(&path) {
                continue;
            }
            let hint = hinted(&name);
            if at_drive_root && !hint {
                continue;
            }
            if left == 0 && !hint {
                continue;
            }
            if seen.insert(key(&path)) {
                let child_left = if hint {
                    DEFAULT_DEPTH.max(left.saturating_sub(1))
                } else {
                    left - 1
                };
                q.push_back((path, child_left));
            }
        }
    }
    tracing::debug!("ROM search visited {visited} folders");
    f
}

fn find_tool(tools: &[PathBuf], patterns: &[&str]) -> Option<PathBuf> {
    patterns.iter().find_map(|pat| {
        tools
            .iter()
            .find(|t| systems::exe_matches(pat, &file_lower(t)))
            .cloned()
    })
}

/// Executable and argument template for running `sys` standalone.
fn resolve_standalone(sys: &System, tools: &[PathBuf]) -> Option<(PathBuf, String)> {
    for e in sys.emus {
        if let Some(exe) = find_tool(tools, e.exes) {
            return Some((exe, e.args.to_string()));
        }
    }
    let ra = find_tool(tools, &[systems::RETROARCH_EXE])?;
    let cores = ra.parent()?.join("cores");
    sys.cores.iter().find_map(|c| {
        let core = cores.join(format!("{c}_libretro.dll"));
        core.is_file()
            .then(|| (ra.clone(), format!("-f -L \"{}\" {{rom}}", core.display())))
    })
}

struct Root {
    path: PathBuf,
    /// `emulatorLauncher.exe` when this is a RetroBat ROM folder.
    launcher: Option<PathBuf>,
    /// RetroBat's own system list, for consoles missing from our table.
    es: HashMap<String, retrobat::EsSystem>,
}

pub fn detect_in(s: &Search) -> Vec<Discovered> {
    let mut found = explore(&s.bases);
    let mut tools: Vec<PathBuf> = s.known_tools.clone();
    tools.append(&mut found.tools);

    // RetroBat installs: hints first, then any retrobat.exe the search turned up.
    let mut rb_roots: Vec<PathBuf> = Vec::new();
    let mut seen = HashSet::new();
    for c in s.retrobat_hints.iter().chain(found.retrobat_dirs.iter()) {
        if retrobat::is_retrobat_root(c) && seen.insert(key(c)) {
            rb_roots.push(c.clone());
        }
    }
    let mut roots: Vec<Root> = Vec::new();
    let mut root_keys = HashSet::new();
    for rb in &rb_roots {
        // RetroBat bundles its own emulators; they are usable standalone too.
        let emus = rb.join("emulators");
        if emus.is_dir() {
            tools.extend(explore(std::slice::from_ref(&emus)).tools);
        }
        let launcher = retrobat::launcher(rb);
        let dir = retrobat::roms_dir(rb);
        if root_keys.insert(key(&dir)) {
            roots.push(Root {
                path: dir,
                launcher,
                es: retrobat::read_systems(rb),
            });
        }
    }
    for r in &found.roots {
        if root_keys.insert(key(r)) {
            let rb = rb_roots.iter().find(|rb| key(r).starts_with(&key(rb)));
            roots.push(Root {
                path: r.clone(),
                launcher: rb.and_then(|rb| retrobat::launcher(rb)),
                es: rb.map(|rb| retrobat::read_systems(rb)).unwrap_or_default(),
            });
        }
    }

    let mut out: Vec<Discovered> = Vec::new();
    let mut seen_roms: HashSet<String> = HashSet::new();
    let mut resolved: HashMap<&'static str, Option<(PathBuf, String)>> = HashMap::new();
    let mut ctx = Ctx {
        tools: &tools,
        resolved: &mut resolved,
        seen_roms: &mut seen_roms,
        out: &mut out,
        titles: HashSet::new(),
    };
    for root in &roots {
        let Ok(rd) = std::fs::read_dir(&root.path) else {
            continue;
        };
        let mut dirs: Vec<(String, PathBuf)> = rd
            .flatten()
            .filter(|e| {
                e.metadata()
                    .is_ok_and(|m| m.is_dir() && !util::is_reparse(&m))
            })
            .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
            .collect();
        dirs.sort();
        for (name, path) in dirs {
            if let Some(sys) = systems::system_for_folder(&name) {
                scan_system(&mut ctx, &path, &name, sys, root);
            } else if let (Some(l), Some(es)) = (&root.launcher, root.es.get(&name.to_lowercase()))
            {
                let files = rom_files(&path, &|e| es.exts.iter().any(|x| x == e));
                let tpl = format!("-system {} -rom {{rom}}", name.to_lowercase());
                import(
                    &mut ctx,
                    &path,
                    files,
                    &name.to_lowercase(),
                    &es.fullname,
                    (l, &tpl),
                    true,
                );
            }
        }
    }
    // User scan roots: a root that is itself a system folder, or loose ROMs by extension.
    for r in &s.extra_roots {
        if let Some(sys) = r
            .file_name()
            .and_then(|n| systems::system_for_folder(&n.to_string_lossy()))
        {
            let root = Root {
                path: r.clone(),
                launcher: None,
                es: HashMap::new(),
            };
            let name = r.file_name().unwrap().to_string_lossy().to_string();
            scan_system(&mut ctx, r, &name, sys, &root);
        }
        scan_loose(&mut ctx, r);
    }
    out
}

struct Ctx<'a> {
    tools: &'a [PathBuf],
    resolved: &'a mut HashMap<&'static str, Option<(PathBuf, String)>>,
    seen_roms: &'a mut HashSet<String>,
    out: &'a mut Vec<Discovered>,
    /// (system id, lower-case title) already imported.
    titles: HashSet<(String, String)>,
}

fn quote(p: &Path) -> String {
    format!("\"{}\"", p.display())
}

fn ext_of(p: &Path) -> String {
    p.extension()
        .and_then(|x| x.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default()
}

/// BIOS dumps share extensions with games (`scph1001.bin`, `bios.iso`...).
fn is_bios(name_lower: &str) -> bool {
    name_lower.contains("bios") || name_lower.starts_with("scph") || name_lower.starts_with("ps2-")
}

fn ext_rank(ext: &str) -> u8 {
    match ext {
        "m3u" => 0,
        "bin" | "img" => 2,
        _ => 1,
    }
}

/// ROM files below a system folder (three levels), without art / saves / BIOS folders.
fn rom_files(dir: &Path, accepts: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut visited = 0;
    while let Some((d, depth)) = stack.pop() {
        visited += 1;
        if visited > 5000 {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if util::is_reparse(&md) {
                continue;
            }
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if md.is_dir() {
                if depth < 3 && !SKIP_DIRS.contains(&name.as_str()) && !name.starts_with('.') {
                    stack.push((p, depth + 1));
                }
                continue;
            }
            let ext = ext_of(&p);
            let ok = accepts(&ext);
            if ok && !name.starts_with('.') && !is_bios(&name) {
                files.push(p);
            }
        }
    }
    files.sort_by_key(|a| (ext_rank(&ext_of(a)), key(a)));
    files
}

fn scan_system(ctx: &mut Ctx, dir: &Path, folder: &str, sys: &'static System, root: &Root) {
    let files = rom_files(dir, &|e| sys.accepts(e));
    if files.is_empty() {
        return;
    }
    let launch: Option<(PathBuf, String)> = match &root.launcher {
        Some(l) => Some((
            l.clone(),
            format!("-system {} -rom {{rom}}", folder.to_lowercase()),
        )),
        None => ctx
            .resolved
            .entry(sys.id)
            .or_insert_with(|| resolve_standalone(sys, ctx.tools))
            .clone(),
    };
    let Some((exe, tpl)) = launch else {
        tracing::info!(
            "found {} {} ROMs in {} but no emulator for them is installed",
            files.len(),
            sys.name,
            dir.display()
        );
        return;
    };
    import(
        ctx,
        dir,
        files,
        sys.id,
        sys.name,
        (&exe, &tpl),
        root.launcher.is_some(),
    );
}

/// Turns the ROM files of one system folder into discoveries.
fn import(
    ctx: &mut Ctx,
    dir: &Path,
    files: Vec<PathBuf>,
    id: &str,
    name: &str,
    (exe, tpl): (&Path, &str),
    via_retrobat: bool,
) {
    if files.is_empty() || util::validate_exe_path(exe).is_err() {
        return;
    }
    let gamelist = retrobat::read_gamelist(dir);
    for rom in files {
        let who = Who { id, name, exe, tpl };
        add_rom(ctx, dir, &rom, &who, &gamelist, via_retrobat);
    }
}

struct Who<'a> {
    id: &'a str,
    name: &'a str,
    exe: &'a Path,
    tpl: &'a str,
}

fn add_rom(
    ctx: &mut Ctx,
    sys_dir: &Path,
    rom: &Path,
    who: &Who,
    gamelist: &HashMap<String, retrobat::GameEntry>,
    via_retrobat: bool,
) {
    if !ctx.seen_roms.insert(key(rom)) {
        return;
    }
    let rel = rom
        .strip_prefix(sys_dir)
        .map(|r| retrobat::rel_key(&r.to_string_lossy()))
        .unwrap_or_default();
    let entry = gamelist.get(&rel);
    if entry.is_some_and(|e| e.hidden) {
        return;
    }
    let stem = rom
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let title = entry
        .and_then(|e| e.name.clone())
        .unwrap_or_else(|| clean_rom_title(&stem));
    if title.trim().is_empty()
        || !ctx
            .titles
            .insert((who.id.to_string(), title.to_lowercase()))
    {
        return;
    }
    let md = std::fs::metadata(rom).ok();
    let mut d = Discovered::new(
        Platform::Emulator,
        title,
        Launch::Exe(who.exe.to_path_buf()),
        if via_retrobat {
            "retrobat-rom"
        } else {
            "emulator-rom"
        },
    );
    d.args = who.tpl.replace("{rom}", &quote(rom));
    d.external_id = Some(key(rom));
    d.exe = Some(who.exe.to_path_buf());
    d.size_bytes = md.as_ref().map(|m| m.len());
    d.installed_at = util::ctime_secs(rom);
    d.tags = vec![who.name.to_string()];
    d.cover = retrobat::find_cover(sys_dir, &stem, entry.and_then(|e| e.thumb.as_deref()));
    ctx.out.push(d);
}

/// Loose ROMs in a user scan root, recognised only by extensions that name one system.
fn scan_loose(ctx: &mut Ctx, root: &Path) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut visited = 0;
    let mut by_sys: HashMap<&'static str, Vec<PathBuf>> = HashMap::new();
    while let Some((d, depth)) = stack.pop() {
        visited += 1;
        if visited > MAX_DIRS {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if util::is_reparse(&md) {
                continue;
            }
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if md.is_dir() {
                if depth < 6
                    && !SKIP_DIRS.contains(&name.as_str())
                    && !classify::is_blocked_path(&p)
                {
                    stack.push((p, depth + 1));
                }
            } else if let Some(sys) = systems::system_for_ext(&ext_of(&p)) {
                if !is_bios(&name) && !ctx.seen_roms.contains(&key(&p)) {
                    by_sys.entry(sys.id).or_default().push(p);
                }
            }
        }
    }
    for sys in systems::SYSTEMS {
        let Some(mut roms) = by_sys.remove(sys.id) else {
            continue;
        };
        let Some((exe, tpl)) = ctx
            .resolved
            .entry(sys.id)
            .or_insert_with(|| resolve_standalone(sys, ctx.tools))
            .clone()
        else {
            continue;
        };
        if util::validate_exe_path(&exe).is_err() {
            continue;
        }
        roms.sort_by_key(|p| key(p));
        for rom in roms {
            let dir = rom.parent().unwrap_or(root).to_path_buf();
            let who = Who {
                id: sys.id,
                name: sys.name,
                exe: &exe,
                tpl: &tpl,
            };
            add_rom(ctx, &dir, &rom, &who, &HashMap::new(), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tmp;
    use std::fs;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"MZ-or-rom").unwrap();
    }

    fn search(base: &Path) -> Search {
        Search {
            bases: vec![base.to_path_buf()],
            extra_roots: vec![],
            retrobat_hints: vec![],
            known_tools: vec![],
        }
    }

    fn fake_retrobat(base: &Path) -> PathBuf {
        let rb = base.join("RetroBat");
        touch(&rb.join("retrobat.exe"));
        touch(&rb.join("emulationstation\\emulatorLauncher.exe"));
        touch(&rb.join("roms\\snes\\Super Metroid (USA) [!].sfc"));
        touch(&rb.join("roms\\snes\\Legend of Zelda, The - A Link to the Past (Europe).zip"));
        touch(&rb.join("roms\\snes\\notes.txt"));
        touch(&rb.join("roms\\snes\\images\\Super Metroid (USA) [!]-image.png"));
        touch(&rb.join("roms\\snes\\images\\Super Metroid (USA) [!]-thumb.png"));
        touch(&rb.join("roms\\psx\\Final Fantasy VII (Disc 1).cue"));
        touch(&rb.join("roms\\psx\\Final Fantasy VII (Disc 1).bin"));
        touch(&rb.join("roms\\psx\\_info.txt"));
        touch(&rb.join("roms\\psx\\scph1001.bin"));
        touch(&rb.join("roms\\bios\\scph1001.bin"));
        touch(&rb.join("roms\\gba\\Metroid Fusion.gba"));
        touch(&rb.join("roms\\random\\thing.sfc"));
        touch(&rb.join("roms\\atari5200\\Missile Command.a52"));
        touch(&rb.join("roms\\ports\\Doom.libretro"));
        fs::create_dir_all(rb.join("emulationstation\\.emulationstation")).unwrap();
        fs::write(rb.join("emulationstation\\.emulationstation\\es_systems.cfg"), "<systemList><system><name>atari5200</name><fullname>Atari 5200</fullname><extension>.a52 .zip</extension></system><system><name>ports</name><extension>.libretro</extension></system></systemList>").unwrap();
        fs::write(
            rb.join("roms\\gba\\gamelist.xml"),
            "<gameList><game id=\"1\"><path>./Metroid Fusion.gba</path><name>Metroid: Fusion &amp; Co</name><thumbnail>./media/fusion.png</thumbnail></game></gameList>",
        )
        .unwrap();
        touch(&rb.join("roms\\gba\\media\\fusion.png"));
        rb
    }

    #[test]
    fn retrobat_roms_launch_through_emulator_launcher() {
        let t = tmp().unwrap();
        let rb = fake_retrobat(t.path());
        let found = detect_in(&search(t.path()));
        let titles: HashSet<String> = found.iter().map(|d| d.title.clone()).collect();
        assert!(titles.contains("Super Metroid"), "{titles:?}");
        assert!(
            titles.contains("The Legend of Zelda - A Link to the Past"),
            "{titles:?}"
        );
        assert!(titles.contains("Metroid: Fusion & Co"), "{titles:?}");
        assert!(titles.contains("Final Fantasy VII"), "{titles:?}");
        // BIOS, info text and unknown system folders are skipped; cue wins over bin
        assert_eq!(found.len(), 5, "{titles:?}");
        let a5 = found.iter().find(|d| d.title == "Missile Command").unwrap();
        assert_eq!(a5.tags, vec!["Atari 5200".to_string()]);
        let sm = found.iter().find(|d| d.title == "Super Metroid").unwrap();
        assert_eq!(sm.tags, vec!["SNES".to_string()]);
        assert!(sm.args.starts_with("-system snes -rom \""));
        assert_eq!(sm.source, "retrobat-rom");
        assert!(matches!(&sm.launch, Launch::Exe(p) if p.ends_with("emulatorLauncher.exe")));
        assert!(sm
            .cover
            .as_ref()
            .unwrap()
            .ends_with("Super Metroid (USA) [!]-thumb.png"));
        let ff = found
            .iter()
            .find(|d| d.title == "Final Fantasy VII")
            .unwrap();
        assert_eq!(ff.tags, vec!["PS1".to_string()]);
        let gba = found.iter().find(|d| d.tags[0] == "GBA").unwrap();
        assert!(gba.cover.as_ref().unwrap().ends_with("fusion.png"));
        assert!(rb.exists());
    }

    #[test]
    fn hinted_retrobat_in_unusual_place() {
        let t = tmp().unwrap();
        let rb = t.path().join("whatever\\deep\\RB");
        touch(&rb.join("retrobat.exe"));
        touch(&rb.join("roms\\n64\\Mario 64.z64"));
        let mut s = search(t.path());
        s.retrobat_hints = vec![rb.clone()];
        let found = detect_in(&s);
        // launcher missing -> no standalone emulator either -> skipped, not a crash
        assert!(found.is_empty());
        touch(&rb.join("emulationstation\\emulatorLauncher.exe"));
        let found = detect_in(&s);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].tags, vec!["N64".to_string()]);
    }

    #[test]
    fn standalone_dolphin_and_loose_roms() {
        let t = tmp().unwrap();
        touch(&t.path().join("Emulators\\Dolphin-x64\\Dolphin.exe"));
        touch(&t.path().join("Emulators\\mGBA\\mGBA.exe"));
        touch(&t.path().join("Games\\Wii\\Mario Kart Wii (USA).wbfs"));
        touch(&t.path().join("Games\\GameCube\\Melee (USA).iso"));
        touch(&t.path().join("Games\\GameCube\\bios.iso"));
        touch(&t.path().join("Downloads\\Advance Wars.gba"));
        let mut s = search(t.path());
        s.extra_roots = vec![t.path().join("Downloads")];
        let found = detect_in(&s);
        let by: HashMap<String, &Discovered> = found.iter().map(|d| (d.title.clone(), d)).collect();
        assert_eq!(found.len(), 3, "{:?}", by.keys());
        let mk = by["Mario Kart Wii"];
        assert_eq!(mk.tags, vec!["Wii".to_string()]);
        assert!(matches!(&mk.launch, Launch::Exe(p) if p.ends_with("Dolphin.exe")));
        assert!(mk.args.starts_with("-b -e \""));
        assert_eq!(by["Melee"].tags, vec!["GameCube".to_string()]);
        let aw = by["Advance Wars"];
        assert!(matches!(&aw.launch, Launch::Exe(p) if p.ends_with("mGBA.exe")));
        assert!(aw.args.starts_with("-f \""));
    }

    #[test]
    fn retroarch_core_fallback() {
        let t = tmp().unwrap();
        touch(&t.path().join("Emulation\\RetroArch\\retroarch.exe"));
        touch(
            &t.path()
                .join("Emulation\\RetroArch\\cores\\snes9x_libretro.dll"),
        );
        touch(&t.path().join("Emulation\\roms\\snes\\Kirby.sfc"));
        touch(&t.path().join("Emulation\\roms\\gba\\Kirby GBA.gba"));
        let found = detect_in(&search(t.path()));
        assert_eq!(found.len(), 1, "gba has no installed core");
        assert!(found[0].args.starts_with("-f -L \""));
        assert!(found[0].args.contains("snes9x_libretro.dll"));
    }
}
