//! Emulators the user set up by hand: an executable, a ROM folder, extensions and a
//! command line template.

use super::Ctx;
use crate::model::{dir_key, Install, Launch, Platform, SizeSource, Source};
use crate::{titles, util};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmulatorConfig {
    /// Shown as the tag of every ROM it runs.
    pub name: String,
    pub exe: PathBuf,
    pub rom_dir: PathBuf,
    /// Extensions without the dot (`["sfc", "smc"]`).
    pub extensions: Vec<String>,
    /// Command line; `{rom}` becomes the quoted ROM path. Empty means just `{rom}`.
    pub args: String,
}

const MAX_DEPTH: usize = 4;
const MAX_DIRS: usize = 5000;

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let mut out = Vec::new();
    for c in &cx.opts.emulators {
        if !c.exe.is_file() || util::ext_lower(&c.exe) != "exe" {
            continue;
        }
        let exts: Vec<String> = c
            .extensions
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        if exts.is_empty() {
            continue;
        }
        let template = if c.args.trim().is_empty() {
            "{rom}"
        } else {
            c.args.trim()
        };
        let mut stack = vec![(c.rom_dir.clone(), 0)];
        let mut opened = 0;
        while let Some((dir, depth)) = stack.pop() {
            opened += 1;
            if opened > MAX_DIRS || cx.cancelled() {
                break;
            }
            for e in util::list_dir(&dir) {
                if e.is_dir {
                    if depth < MAX_DEPTH {
                        stack.push((e.path, depth + 1));
                    }
                    continue;
                }
                if !exts.contains(&util::ext_lower(&e.path)) {
                    continue;
                }
                let stem = e
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let args = template.replace("{rom}", &format!("\"{}\"", e.path.display()));
                let mut i = Install::new(
                    Platform::Emulator,
                    titles::rom_title(&stem),
                    Launch::exe(&c.exe, args),
                    Source::ConfiguredEmulator,
                )
                .with_id(dir_key(&e.path))
                .with_exe(Some(c.exe.clone()))
                .with_size(Some(e.len), SizeSource::File);
                i.tags = vec![c.name.clone()];
                out.push(i);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testing;
    use crate::sys::MemRegistry;
    use crate::ScanOptions;

    #[test]
    fn lists_roms_of_configured_emulators() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("Emu").join("myemu.exe");
        testing::write(&exe, "x");
        let roms = t.path().join("Roms");
        testing::write(&roms.join("Cloud Hopper (Japan).abc"), "1234");
        testing::write(&roms.join("sub").join("Other.ABC"), "1");
        testing::write(&roms.join("notes.txt"), "1");
        let env = testing::env(t.path(), MemRegistry::new());
        let opts = ScanOptions {
            emulators: vec![EmulatorConfig {
                name: "My Console".into(),
                exe: exe.clone(),
                rom_dir: roms.clone(),
                extensions: vec![".abc".into()],
                args: "--fullscreen {rom}".into(),
            }],
            ..Default::default()
        };
        let mut found = testing::run(&env, &opts, detect);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "Cloud Hopper");
        assert_eq!(
            found[0].launch.args,
            format!(
                "--fullscreen \"{}\"",
                roms.join("Cloud Hopper (Japan).abc").display()
            )
        );
        assert_eq!(found[0].tags, ["My Console"]);
        assert_eq!(found[0].size_bytes, Some(4));
    }
}
