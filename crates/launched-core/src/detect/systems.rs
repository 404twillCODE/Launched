//! Console / system table for ROM detection: folder names, file extensions and the
//! standalone emulators (and RetroArch cores) that can run each system.

/// A standalone emulator: executable name patterns (lower case, trailing `*` = prefix match)
/// and a command line template where `{rom}` becomes the quoted ROM path.
pub struct Emu {
    pub exes: &'static [&'static str],
    pub args: &'static str,
}

pub struct System {
    /// Canonical id (matches RetroBat / EmulationStation names where possible).
    pub id: &'static str,
    /// Short console name used as the game tag.
    pub name: &'static str,
    /// Folder names (normalised: lower case letters and digits only) that mean this system.
    pub aliases: &'static [&'static str],
    /// Extensions that identify the system anywhere on disk.
    pub exts: &'static [&'static str],
    /// Extensions that only count inside a folder named for the system.
    pub folder_exts: &'static [&'static str],
    pub emus: &'static [Emu],
    /// RetroArch cores (file stem without `_libretro`) as a fallback.
    pub cores: &'static [&'static str],
}

const fn emu(exes: &'static [&'static str], args: &'static str) -> Emu {
    Emu { exes, args }
}

const MESEN: Emu = emu(&["mesen.exe", "mesen2.exe"], "{rom}");
const NESTOPIA: Emu = emu(&["nestopia.exe"], "{rom}");
const FCEUX: Emu = emu(&["fceux.exe", "fceux64.exe"], "{rom}");
const SNES9X: Emu = emu(&["snes9x*"], "{rom}");
const BSNES: Emu = emu(&["bsnes.exe", "higan.exe"], "{rom}");
const PROJECT64: Emu = emu(&["project64.exe"], "{rom}");
const SIMPLE64: Emu = emu(&["simple64-gui.exe"], "{rom}");
const MGBA: Emu = emu(&["mgba.exe", "mgba-qt.exe"], "-f {rom}");
const VBAM: Emu = emu(&["visualboyadvance-m.exe"], "{rom}");
const MELONDS: Emu = emu(&["melonds.exe"], "{rom}");
const DESMUME: Emu = emu(&["desmume*"], "{rom}");
const CITRA: Emu = emu(
    &[
        "citra-qt.exe",
        "lime3ds-gui.exe",
        "lime-qt.exe",
        "azahar.exe",
        "azahar-qt.exe",
    ],
    "{rom}",
);
const DOLPHIN: Emu = emu(&["dolphin.exe"], "-b -e {rom}");
const DUCK: Emu = emu(
    &["duckstation-qt*", "duckstation-nogui*"],
    "-batch -- {rom}",
);
const MEDNAFEN: Emu = emu(&["mednafen.exe"], "{rom}");
const PCSX2: Emu = emu(&["pcsx2-qt*", "pcsx2x64*", "pcsx2.exe"], "-batch -- {rom}");
const PPSSPP: Emu = emu(
    &["ppssppwindows64.exe", "ppssppwindows.exe", "ppssppqt.exe"],
    "{rom}",
);
const FLYCAST: Emu = emu(&["flycast.exe"], "{rom}");
const REDREAM: Emu = emu(&["redream.exe"], "{rom}");
const CEMU: Emu = emu(&["cemu.exe"], "-f -g {rom}");
const RYUJINX: Emu = emu(&["ryujinx.exe"], "{rom}");
const YUZU: Emu = emu(
    &["yuzu.exe", "eden.exe", "suyu.exe", "sudachi.exe"],
    "-f -g {rom}",
);
const BLASTEM: Emu = emu(&["blastem.exe"], "{rom}");

/// RetroArch itself; arguments are built per system from the first installed core.
pub const RETROARCH_EXE: &str = "retroarch.exe";

macro_rules! sys {
    ($id:expr, $name:expr, [$($a:expr),*], [$($e:expr),*], [$($f:expr),*], [$($m:expr),*], [$($c:expr),*]) => {
        System { id: $id, name: $name, aliases: &[$($a),*], exts: &[$($e),*],
            folder_exts: &[$($f),*], emus: &[$($m),*], cores: &[$($c),*] }
    };
}

pub static SYSTEMS: &[System] = &[
    sys!(
        "nes",
        "NES",
        ["nes", "famicom", "fc", "nintendoentertainmentsystem"],
        ["nes", "unf", "unif"],
        ["zip", "7z"],
        [MESEN, NESTOPIA, FCEUX],
        ["mesen", "nestopia", "fceumm", "quicknes"]
    ),
    sys!(
        "snes",
        "SNES",
        ["snes", "sfc", "superfamicom", "supernintendo", "supernes"],
        ["sfc", "smc", "swc", "fig"],
        ["zip", "7z"],
        [SNES9X, BSNES, MESEN],
        ["snes9x", "bsnes", "bsnes_hd_beta", "mesen-s"]
    ),
    sys!(
        "n64",
        "N64",
        ["n64", "nintendo64"],
        ["n64", "z64", "v64"],
        ["zip", "7z"],
        [PROJECT64, SIMPLE64],
        ["mupen64plus_next", "parallel_n64"]
    ),
    sys!(
        "gb",
        "Game Boy",
        ["gb", "gameboy"],
        ["gb"],
        ["zip", "7z"],
        [MGBA, VBAM, MESEN],
        ["gambatte", "sameboy", "mgba"]
    ),
    sys!(
        "gbc",
        "Game Boy Color",
        ["gbc", "gameboycolor", "gameboycolour"],
        ["gbc"],
        ["zip", "7z"],
        [MGBA, VBAM, MESEN],
        ["gambatte", "sameboy", "mgba"]
    ),
    sys!(
        "gba",
        "GBA",
        ["gba", "gameboyadvance"],
        ["gba"],
        ["zip", "7z"],
        [MGBA, VBAM],
        ["mgba", "vba_next", "vbam"]
    ),
    sys!(
        "nds",
        "DS",
        ["nds", "ds", "nintendods"],
        ["nds", "dsi"],
        ["zip", "7z"],
        [MELONDS, DESMUME],
        ["melonds", "melondsds", "desmume"]
    ),
    sys!(
        "3ds",
        "3DS",
        ["3ds", "n3ds", "nintendo3ds"],
        ["3ds", "cci", "cxi", "cia"],
        ["zip", "7z"],
        [CITRA],
        ["citra"]
    ),
    sys!(
        "gamecube",
        "GameCube",
        ["gc", "gamecube", "ngc", "nintendogamecube"],
        ["gcm"],
        ["iso", "rvz", "gcz", "ciso", "wia"],
        [DOLPHIN],
        ["dolphin"]
    ),
    sys!(
        "wii",
        "Wii",
        ["wii", "nintendowii"],
        ["wbfs"],
        ["iso", "rvz", "wia", "wad", "ciso", "gcz"],
        [DOLPHIN],
        ["dolphin"]
    ),
    sys!(
        "wiiu",
        "Wii U",
        ["wiiu", "nintendowiiu"],
        ["wua", "wux", "wud", "rpx"],
        [],
        [CEMU],
        []
    ),
    sys!(
        "switch",
        "Switch",
        ["switch", "nswitch", "nintendoswitch"],
        ["nsp", "xci"],
        [],
        [YUZU, RYUJINX],
        []
    ),
    sys!(
        "psx",
        "PS1",
        [
            "psx",
            "ps1",
            "playstation",
            "sonyplaystation",
            "playstation1"
        ],
        [],
        ["cue", "chd", "pbp", "m3u", "iso", "bin", "img", "ecm", "ccd"],
        [DUCK, MEDNAFEN],
        [
            "swanstation",
            "pcsx_rearmed",
            "mednafen_psx_hw",
            "mednafen_psx"
        ]
    ),
    sys!(
        "ps2",
        "PS2",
        ["ps2", "playstation2", "sonyplaystation2"],
        [],
        ["iso", "chd", "cso", "bin", "m3u", "cue"],
        [PCSX2],
        ["pcsx2", "lrps2"]
    ),
    sys!(
        "psp",
        "PSP",
        ["psp", "playstationportable", "sonypsp"],
        ["cso"],
        ["iso", "pbp", "chd"],
        [PPSSPP],
        ["ppsspp"]
    ),
    sys!(
        "dreamcast",
        "Dreamcast",
        ["dreamcast", "dc", "segadreamcast"],
        ["gdi", "cdi"],
        ["chd", "cue", "m3u", "iso", "bin"],
        [FLYCAST, REDREAM],
        ["flycast"]
    ),
    sys!(
        "megadrive",
        "Genesis",
        ["megadrive", "genesis", "md", "segagenesis", "segamegadrive"],
        ["gen", "smd"],
        ["md", "bin", "zip", "7z"],
        [BLASTEM],
        ["genesis_plus_gx", "picodrive", "blastem"]
    ),
    sys!(
        "mastersystem",
        "Master System",
        ["mastersystem", "sms", "segamastersystem"],
        ["sms"],
        ["zip", "7z"],
        [MEDNAFEN],
        ["genesis_plus_gx", "picodrive", "smsplus"]
    ),
    sys!(
        "gamegear",
        "Game Gear",
        ["gamegear", "gg", "segagamegear"],
        ["gg"],
        ["zip", "7z"],
        [MEDNAFEN],
        ["genesis_plus_gx", "picodrive", "smsplus"]
    ),
    sys!(
        "segacd",
        "Sega CD",
        ["segacd", "megacd", "mcd", "segamegacd"],
        [],
        ["cue", "chd", "iso", "bin", "m3u"],
        [],
        ["genesis_plus_gx", "picodrive"]
    ),
    sys!(
        "sega32x",
        "32X",
        ["sega32x", "32x"],
        ["32x"],
        ["zip", "7z", "bin"],
        [],
        ["picodrive"]
    ),
    sys!(
        "saturn",
        "Saturn",
        ["saturn", "segasaturn"],
        [],
        ["cue", "chd", "iso", "bin", "m3u", "mdf"],
        [MEDNAFEN],
        ["mednafen_saturn", "yabasanshiro", "kronos"]
    ),
    sys!(
        "pcengine",
        "PC Engine",
        [
            "pcengine",
            "pce",
            "tg16",
            "turbografx16",
            "turbografx",
            "pcenginecd"
        ],
        ["pce", "sgx"],
        ["zip", "7z", "cue", "chd"],
        [MEDNAFEN],
        ["mednafen_pce", "mednafen_pce_fast"]
    ),
    sys!(
        "neogeo",
        "Neo Geo",
        ["neogeo"],
        [],
        ["zip", "7z"],
        [],
        ["fbneo"]
    ),
    sys!(
        "atari2600",
        "Atari 2600",
        ["atari2600", "a2600"],
        ["a26"],
        ["bin", "zip", "7z"],
        [],
        ["stella", "stella2014"]
    ),
    sys!(
        "atari7800",
        "Atari 7800",
        ["atari7800", "a7800"],
        ["a78"],
        ["zip", "7z"],
        [],
        ["prosystem"]
    ),
    sys!(
        "lynx",
        "Atari Lynx",
        ["lynx", "atarilynx"],
        ["lnx"],
        ["zip", "7z"],
        [MEDNAFEN],
        ["handy", "mednafen_lynx"]
    ),
    sys!(
        "virtualboy",
        "Virtual Boy",
        ["virtualboy", "vb"],
        ["vb", "vboy"],
        ["zip", "7z"],
        [MEDNAFEN],
        ["mednafen_vb"]
    ),
    sys!(
        "ngp",
        "Neo Geo Pocket",
        ["ngp", "ngpc", "neogeopocket", "neogeopocketcolor"],
        ["ngp"],
        ["ngc", "zip", "7z"],
        [MEDNAFEN],
        ["mednafen_ngp"]
    ),
    sys!(
        "wonderswan",
        "WonderSwan",
        ["wonderswan", "wonderswancolor", "ws", "wsc"],
        ["ws", "wsc"],
        ["zip", "7z"],
        [MEDNAFEN],
        ["mednafen_wswan"]
    ),
    sys!(
        "arcade",
        "Arcade",
        ["arcade", "mame", "fbneo", "fba", "fbalpha", "cps1", "cps2", "cps3"],
        [],
        ["zip", "7z"],
        [],
        ["fbneo", "mame"]
    ),
];

/// Lower-case letters and digits only: "Super Nintendo" -> "supernintendo".
pub fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The system a folder name stands for, if any.
pub fn system_for_folder(name: &str) -> Option<&'static System> {
    let n = normalize(name);
    if n.is_empty() {
        return None;
    }
    SYSTEMS.iter().find(|s| s.aliases.contains(&n.as_str()))
}

/// The system an extension identifies on its own (no folder hint).
pub fn system_for_ext(ext: &str) -> Option<&'static System> {
    let e = ext.to_ascii_lowercase();
    SYSTEMS.iter().find(|s| s.exts.contains(&e.as_str()))
}

impl System {
    pub fn accepts(&self, ext: &str) -> bool {
        let e = ext.to_ascii_lowercase();
        self.exts.contains(&e.as_str()) || self.folder_exts.contains(&e.as_str())
    }
}

/// True if `name_lower` (a file name) matches one of an emulator's executable patterns.
pub fn exe_matches(pattern: &str, name_lower: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name_lower.starts_with(prefix) && name_lower.ends_with(".exe"),
        None => name_lower == pattern,
    }
}

/// Every executable name pattern worth looking for while walking directories.
pub fn all_tool_patterns() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SYSTEMS
        .iter()
        .flat_map(|s| s.emus.iter().flat_map(|e| e.exes.iter().copied()))
        .collect();
    v.push(RETROARCH_EXE);
    v.sort_unstable();
    v.dedup();
    v
}
