//! One module per source of installs. Each detector is independent: a missing launcher,
//! an unreadable file or a corrupt record only means fewer results from that detector.

pub mod amazon;
pub mod battlenet;
pub mod deep;
pub mod ea;
pub mod emulators;
pub mod epic;
pub mod folders;
pub mod gog;
pub mod itch;
pub mod retrobat;
pub mod riot;
pub mod rockstar;
pub mod roms;
pub mod shortcuts;
pub mod steam;
pub mod systems;
pub mod ubisoft;
pub mod uninstall;
pub mod xbox;

use crate::cache::Live;
use crate::env::Env;
use crate::model::{Install, Platform};
use crate::{ScanControl, ScanOptions};

pub(crate) struct Ctx<'a> {
    pub env: &'a Env,
    pub opts: &'a ScanOptions,
    pub cache: &'a Live,
    pub control: &'a ScanControl,
}

impl Ctx<'_> {
    pub fn cancelled(&self) -> bool {
        self.control.is_cancelled()
    }
}

pub(crate) type Detector = fn(&Ctx) -> Vec<Install>;

/// The detectors a scan with `opts` runs, slowest first so the pool finishes sooner.
pub(crate) fn all(opts: &ScanOptions) -> Vec<(&'static str, Detector)> {
    let list: [(&'static str, Platform, Detector); 16] = [
        ("roms", Platform::Emulator, roms::detect),
        ("uninstall", Platform::Standalone, uninstall::detect),
        ("folders", Platform::Standalone, folders::detect),
        ("shortcuts", Platform::Standalone, shortcuts::detect),
        ("xbox", Platform::Xbox, xbox::detect),
        ("steam", Platform::Steam, steam::detect),
        ("epic", Platform::Epic, epic::detect),
        ("ea", Platform::Ea, ea::detect),
        ("gog", Platform::Gog, gog::detect),
        ("ubisoft", Platform::Ubisoft, ubisoft::detect),
        ("battlenet", Platform::BattleNet, battlenet::detect),
        ("rockstar", Platform::Rockstar, rockstar::detect),
        ("riot", Platform::Riot, riot::detect),
        ("amazon", Platform::Amazon, amazon::detect),
        ("itch", Platform::Itch, itch::detect),
        ("emulators", Platform::Emulator, emulators::detect),
    ];
    list.into_iter()
        .filter(|(_, p, _)| opts.wants(*p))
        .map(|(n, _, f)| (n, f))
        .collect()
}

/// Uninstall-registry locations in every view.
pub(crate) const UNINSTALL: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::cache::{Live, ScanCache};
    use crate::sys::MemRegistry;
    use std::path::Path;
    use std::sync::Arc;

    /// An environment rooted in `root` (ProgramData, AppData... as sub-folders) with `reg`.
    pub fn env(root: &Path, reg: MemRegistry) -> Env {
        let mut e = Env::empty(Arc::new(reg));
        e.program_data = Some(root.join("ProgramData"));
        e.local_app_data = Some(root.join("User").join("AppData").join("Local"));
        e.app_data = Some(root.join("User").join("AppData").join("Roaming"));
        e.user_profile = Some(root.join("User"));
        e.public = Some(root.join("Public"));
        e
    }

    pub fn run(env: &Env, opts: &ScanOptions, f: Detector) -> Vec<Install> {
        let live = Live::new(ScanCache::new());
        let control = ScanControl::new();
        let cx = Ctx {
            env,
            opts,
            cache: &live,
            control: &control,
        };
        f(&cx)
    }

    pub fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// A folder the classifier accepts as a Unity game, with `exe` as its executable.
    pub fn unity_game(dir: &Path, exe: &str) {
        std::fs::create_dir_all(dir.join(format!("{}_Data", exe.trim_end_matches(".exe"))))
            .unwrap();
        std::fs::write(dir.join(exe), vec![0u8; 4096]).unwrap();
        std::fs::write(dir.join("UnityPlayer.dll"), b"x").unwrap();
    }
}
