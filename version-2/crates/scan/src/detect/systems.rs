//! Consoles a ROM can belong to: the folder names that mean them, their file extensions, and the
//! standalone emulators (or RetroArch cores) that run them.

/// A standalone emulator: executable patterns (lower case; a trailing `*` matches a prefix)
/// and its command line, where `{rom}` becomes the quoted ROM path.
pub struct Emulator {
    pub exes: &'static [&'static str],
    pub args: &'static str,
}

pub struct System {
    /// Short id, the same as EmulationStation / RetroBat folder names where one exists.
    pub id: &'static str,
    /// Console name used as a tag.
    pub name: &'static str,
    /// Folder names meaning this console (compared after [`fold`]).
    pub folders: &'static [&'static str],
    /// Extensions that identify the console anywhere.
    pub own_exts: &'static [&'static str],
    /// Extensions that only count inside a folder named for the console (disc images, archives).
    pub shared_exts: &'static [&'static str],
    pub emulators: &'static [Emulator],
    /// RetroArch cores (file name without `_libretro.dll`), tried after the standalone emulators.
    pub cores: &'static [&'static str],
}

impl System {
    pub fn accepts(&self, ext: &str) -> bool {
        self.own_exts.contains(&ext) || self.shared_exts.contains(&ext)
    }
}

const ARCHIVES: &[&str] = &["zip", "7z"];

const fn emu(exes: &'static [&'static str], args: &'static str) -> Emulator {
    Emulator { exes, args }
}

const MESEN: Emulator = emu(&["mesen.exe", "mesen2.exe"], "{rom}");
const FCEUX: Emulator = emu(&["fceux.exe", "fceux64.exe"], "{rom}");
const SNES9X: Emulator = emu(&["snes9x*"], "{rom}");
const BSNES: Emulator = emu(&["bsnes.exe", "ares.exe"], "{rom}");
const PROJECT64: Emulator = emu(&["project64.exe"], "{rom}");
const SIMPLE64: Emulator = emu(&["simple64-gui.exe", "rmg.exe"], "{rom}");
const MGBA: Emulator = emu(&["mgba.exe", "mgba-qt.exe"], "-f {rom}");
const MELONDS: Emulator = emu(&["melonds.exe"], "{rom}");
const DESMUME: Emulator = emu(&["desmume*"], "{rom}");
const AZAHAR: Emulator = emu(&["azahar.exe", "citra-qt.exe", "lime3ds-gui.exe"], "{rom}");
const DOLPHIN: Emulator = emu(&["dolphin.exe"], "-b -e {rom}");
const CEMU: Emulator = emu(&["cemu.exe"], "-f -g {rom}");
const SWITCH_EMUS: Emulator = emu(
    &[
        "ryujinx.exe",
        "eden.exe",
        "citron.exe",
        "sudachi.exe",
        "yuzu.exe",
        "suyu.exe",
    ],
    "{rom}",
);
const DUCKSTATION: Emulator = emu(
    &["duckstation-qt*", "duckstation-nogui*"],
    "-batch -- {rom}",
);
const PCSX2: Emulator = emu(&["pcsx2-qt*", "pcsx2*"], "-batch -- {rom}");
const PPSSPP: Emulator = emu(&["ppssppwindows64.exe", "ppssppwindows.exe"], "{rom}");
const FLYCAST: Emulator = emu(&["flycast.exe"], "{rom}");
const MEDNAFEN: Emulator = emu(&["mednafen.exe"], "{rom}");
const BLASTEM: Emulator = emu(&["blastem.exe"], "{rom}");

pub const RETROARCH: &str = "retroarch.exe";

pub static SYSTEMS: &[System] = &[
    System {
        id: "nes",
        name: "NES",
        folders: &["nes", "famicom", "fc", "nintendoentertainmentsystem"],
        own_exts: &["nes", "unf", "unif", "fds"],
        shared_exts: ARCHIVES,
        emulators: &[MESEN, FCEUX],
        cores: &["mesen", "nestopia", "fceumm"],
    },
    System {
        id: "snes",
        name: "SNES",
        folders: &["snes", "sfc", "superfamicom", "supernintendo", "supernes"],
        own_exts: &["sfc", "smc", "swc", "fig"],
        shared_exts: ARCHIVES,
        emulators: &[SNES9X, BSNES, MESEN],
        cores: &["snes9x", "bsnes"],
    },
    System {
        id: "n64",
        name: "N64",
        folders: &["n64", "nintendo64"],
        own_exts: &["n64", "z64", "v64"],
        shared_exts: ARCHIVES,
        emulators: &[SIMPLE64, PROJECT64],
        cores: &["mupen64plus_next", "parallel_n64"],
    },
    System {
        id: "gb",
        name: "Game Boy",
        folders: &["gb", "gameboy"],
        own_exts: &["gb"],
        shared_exts: ARCHIVES,
        emulators: &[MGBA, MESEN],
        cores: &["gambatte", "sameboy", "mgba"],
    },
    System {
        id: "gbc",
        name: "Game Boy Color",
        folders: &["gbc", "gameboycolor", "gameboycolour"],
        own_exts: &["gbc"],
        shared_exts: ARCHIVES,
        emulators: &[MGBA, MESEN],
        cores: &["gambatte", "sameboy", "mgba"],
    },
    System {
        id: "gba",
        name: "Game Boy Advance",
        folders: &["gba", "gameboyadvance"],
        own_exts: &["gba"],
        shared_exts: ARCHIVES,
        emulators: &[MGBA],
        cores: &["mgba", "vbam"],
    },
    System {
        id: "nds",
        name: "Nintendo DS",
        folders: &["nds", "ds", "nintendods"],
        own_exts: &["nds", "dsi"],
        shared_exts: ARCHIVES,
        emulators: &[MELONDS, DESMUME],
        cores: &["melondsds", "melonds", "desmume"],
    },
    System {
        id: "3ds",
        name: "Nintendo 3DS",
        folders: &["3ds", "n3ds", "nintendo3ds"],
        own_exts: &["3ds", "cci", "cxi", "3dsx"],
        shared_exts: &["cia", "zip"],
        emulators: &[AZAHAR],
        cores: &["citra"],
    },
    System {
        id: "gamecube",
        name: "GameCube",
        folders: &["gc", "gamecube", "ngc", "nintendogamecube"],
        own_exts: &["gcm"],
        shared_exts: &["iso", "rvz", "gcz", "ciso", "wia"],
        emulators: &[DOLPHIN],
        cores: &["dolphin"],
    },
    System {
        id: "wii",
        name: "Wii",
        folders: &["wii", "nintendowii"],
        own_exts: &["wbfs"],
        shared_exts: &["iso", "rvz", "wia", "wad", "ciso", "gcz"],
        emulators: &[DOLPHIN],
        cores: &["dolphin"],
    },
    System {
        id: "wiiu",
        name: "Wii U",
        folders: &["wiiu", "nintendowiiu"],
        own_exts: &["wua", "wux", "wud", "rpx"],
        shared_exts: &[],
        emulators: &[CEMU],
        cores: &[],
    },
    System {
        id: "switch",
        name: "Switch",
        folders: &["switch", "nintendoswitch", "nsw"],
        own_exts: &["nsp", "xci"],
        shared_exts: &[],
        emulators: &[SWITCH_EMUS],
        cores: &[],
    },
    System {
        id: "psx",
        name: "PlayStation",
        folders: &[
            "psx",
            "ps1",
            "playstation",
            "playstation1",
            "sonyplaystation",
        ],
        own_exts: &[],
        shared_exts: &[
            "chd", "cue", "pbp", "m3u", "iso", "bin", "img", "ccd", "ecm",
        ],
        emulators: &[DUCKSTATION, MEDNAFEN],
        cores: &["swanstation", "pcsx_rearmed", "mednafen_psx_hw"],
    },
    System {
        id: "ps2",
        name: "PlayStation 2",
        folders: &["ps2", "playstation2", "sonyplaystation2"],
        own_exts: &[],
        shared_exts: &["iso", "chd", "cso", "bin", "m3u", "cue", "zso"],
        emulators: &[PCSX2],
        cores: &["pcsx2"],
    },
    System {
        id: "psp",
        name: "PSP",
        folders: &["psp", "playstationportable"],
        own_exts: &["cso"],
        shared_exts: &["iso", "pbp", "chd"],
        emulators: &[PPSSPP],
        cores: &["ppsspp"],
    },
    System {
        id: "dreamcast",
        name: "Dreamcast",
        folders: &["dreamcast", "dc", "segadreamcast"],
        own_exts: &["gdi", "cdi"],
        shared_exts: &["chd", "cue", "m3u", "iso", "bin"],
        emulators: &[FLYCAST],
        cores: &["flycast"],
    },
    System {
        id: "megadrive",
        name: "Mega Drive",
        folders: &["megadrive", "genesis", "md", "segagenesis", "segamegadrive"],
        own_exts: &["gen", "smd"],
        shared_exts: &["md", "bin", "zip", "7z"],
        emulators: &[BLASTEM],
        cores: &["genesis_plus_gx", "picodrive"],
    },
    System {
        id: "mastersystem",
        name: "Master System",
        folders: &["mastersystem", "sms", "segamastersystem"],
        own_exts: &["sms"],
        shared_exts: ARCHIVES,
        emulators: &[MEDNAFEN],
        cores: &["genesis_plus_gx", "picodrive"],
    },
    System {
        id: "gamegear",
        name: "Game Gear",
        folders: &["gamegear", "gg", "segagamegear"],
        own_exts: &["gg"],
        shared_exts: ARCHIVES,
        emulators: &[MEDNAFEN],
        cores: &["genesis_plus_gx"],
    },
    System {
        id: "segacd",
        name: "Sega CD",
        folders: &["segacd", "megacd", "segamegacd"],
        own_exts: &[],
        shared_exts: &["chd", "cue", "iso", "bin", "m3u"],
        emulators: &[],
        cores: &["genesis_plus_gx", "picodrive"],
    },
    System {
        id: "sega32x",
        name: "32X",
        folders: &["sega32x", "32x"],
        own_exts: &["32x"],
        shared_exts: &["bin", "zip", "7z"],
        emulators: &[],
        cores: &["picodrive"],
    },
    System {
        id: "saturn",
        name: "Saturn",
        folders: &["saturn", "segasaturn"],
        own_exts: &[],
        shared_exts: &["chd", "cue", "iso", "bin", "m3u", "mdf"],
        emulators: &[MEDNAFEN],
        cores: &["mednafen_saturn", "kronos"],
    },
    System {
        id: "pcengine",
        name: "PC Engine",
        folders: &[
            "pcengine",
            "pce",
            "tg16",
            "turbografx16",
            "turbografx",
            "pcenginecd",
        ],
        own_exts: &["pce", "sgx"],
        shared_exts: &["zip", "7z", "cue", "chd"],
        emulators: &[MEDNAFEN],
        cores: &["mednafen_pce", "mednafen_pce_fast"],
    },
    System {
        id: "atari2600",
        name: "Atari 2600",
        folders: &["atari2600", "a2600"],
        own_exts: &["a26"],
        shared_exts: &["bin", "zip", "7z"],
        emulators: &[],
        cores: &["stella"],
    },
    System {
        id: "atari7800",
        name: "Atari 7800",
        folders: &["atari7800", "a7800"],
        own_exts: &["a78"],
        shared_exts: ARCHIVES,
        emulators: &[],
        cores: &["prosystem"],
    },
    System {
        id: "lynx",
        name: "Lynx",
        folders: &["lynx", "atarilynx"],
        own_exts: &["lnx"],
        shared_exts: ARCHIVES,
        emulators: &[MEDNAFEN],
        cores: &["handy", "mednafen_lynx"],
    },
    System {
        id: "virtualboy",
        name: "Virtual Boy",
        folders: &["virtualboy", "vb"],
        own_exts: &["vb", "vboy"],
        shared_exts: ARCHIVES,
        emulators: &[MEDNAFEN],
        cores: &["mednafen_vb"],
    },
    System {
        id: "ngp",
        name: "Neo Geo Pocket",
        folders: &["ngp", "ngpc", "neogeopocket", "neogeopocketcolor"],
        own_exts: &["ngp"],
        shared_exts: &["ngc", "zip", "7z"],
        emulators: &[MEDNAFEN],
        cores: &["mednafen_ngp"],
    },
    System {
        id: "wonderswan",
        name: "WonderSwan",
        folders: &["wonderswan", "wonderswancolor", "ws", "wsc"],
        own_exts: &["ws", "wsc"],
        shared_exts: ARCHIVES,
        emulators: &[MEDNAFEN],
        cores: &["mednafen_wswan"],
    },
    System {
        id: "neogeo",
        name: "Neo Geo",
        folders: &["neogeo"],
        own_exts: &[],
        shared_exts: ARCHIVES,
        emulators: &[],
        cores: &["fbneo"],
    },
    System {
        id: "arcade",
        name: "Arcade",
        folders: &["arcade", "mame", "fbneo", "fba", "cps1", "cps2", "cps3"],
        own_exts: &[],
        shared_exts: ARCHIVES,
        emulators: &[],
        cores: &["fbneo", "mame"],
    },
];

/// Lower-case ASCII letters and digits only: "Super Nintendo" -> "supernintendo".
pub fn fold(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub fn for_folder(name: &str) -> Option<&'static System> {
    let n = fold(name);
    (!n.is_empty())
        .then(|| SYSTEMS.iter().find(|s| s.folders.contains(&n.as_str())))
        .flatten()
}

#[cfg(test)]
pub fn for_id(id: &str) -> Option<&'static System> {
    SYSTEMS.iter().find(|s| s.id.eq_ignore_ascii_case(id))
}

/// The console an extension names on its own (no folder needed).
pub fn for_extension(ext: &str) -> Option<&'static System> {
    SYSTEMS.iter().find(|s| s.own_exts.contains(&ext))
}

pub fn exe_matches(pattern: &str, file_lower: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => file_lower.starts_with(prefix) && file_lower.ends_with(".exe"),
        None => file_lower == pattern,
    }
}

/// Every executable pattern worth noticing while searching folders.
pub fn tool_patterns() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SYSTEMS
        .iter()
        .flat_map(|s| s.emulators.iter().flat_map(|e| e.exes.iter().copied()))
        .collect();
    v.push(RETROARCH);
    v.sort_unstable();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups() {
        assert_eq!(for_folder("Super Nintendo").unwrap().id, "snes");
        assert_eq!(for_folder("GameCube").unwrap().id, "gamecube");
        assert!(for_folder("Documents").is_none());
        assert_eq!(for_extension("gba").unwrap().id, "gba");
        assert!(
            for_extension("iso").is_none(),
            "disc images need a folder hint"
        );
        assert!(for_id("psx").unwrap().accepts("chd"));
        assert!(exe_matches("snes9x*", "snes9x-x64.exe"));
        assert!(!exe_matches("snes9x*", "snes9x.txt"));
    }

    #[test]
    fn ids_and_folders_are_unique() {
        let mut ids = std::collections::HashSet::new();
        let mut folders = std::collections::HashSet::new();
        for s in SYSTEMS {
            assert!(ids.insert(s.id), "{}", s.id);
            for f in s.folders {
                assert!(folders.insert(*f), "{f}");
                assert_eq!(fold(f), *f);
            }
        }
    }
}
