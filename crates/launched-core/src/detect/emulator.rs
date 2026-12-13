//! Emulator libraries: ROM folders the user configured, launched through their emulator.

use crate::config::EmulatorConfig;
use crate::model::*;
use std::path::{Path, PathBuf};

pub(crate) fn clean_rom_title(stem: &str) -> String {
    // drop "(USA)", "[!]" style tags
    let mut out = String::new();
    let mut depth = 0i32;
    for c in stem.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let t = out.replace('_', " ");
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        return stem.to_string();
    }
    // "Legend of Zelda, The - Link" -> "The Legend of Zelda - Link"
    for art in ["The", "A", "An"] {
        let tag = format!(", {art}");
        if let Some(i) = t.find(&tag) {
            let rest = &t[i + tag.len()..];
            if rest.is_empty() || rest.starts_with(" - ") || rest.starts_with(": ") {
                return format!("{art} {}{rest}", &t[..i]);
            }
        }
    }
    t
}

pub fn detect(configs: &[EmulatorConfig]) -> Vec<Discovered> {
    let mut out = Vec::new();
    for c in configs {
        let exe = PathBuf::from(&c.exe);
        if !exe.is_file() || crate::util::validate_exe_path(&exe).is_err() {
            tracing::warn!("emulator '{}' has no valid executable", c.name);
            continue;
        }
        let exts: Vec<String> = c
            .extensions
            .split(|ch: char| ch == ',' || ch.is_whitespace())
            .map(|s| s.trim().trim_start_matches('.').to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if exts.is_empty() {
            continue;
        }
        let root = PathBuf::from(&c.rom_dir);
        let mut stack: Vec<(PathBuf, usize)> = vec![(root, 0)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in rd.flatten() {
                let Ok(md) = e.metadata() else { continue };
                if crate::util::is_reparse(&md) {
                    continue;
                }
                let p = e.path();
                if md.is_dir() {
                    if depth < 4 {
                        stack.push((p, depth + 1));
                    }
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(str::to_lowercase)
                    .unwrap_or_default();
                if !exts.contains(&ext) {
                    continue;
                }
                let stem = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let mut d = Discovered::new(
                    Platform::Emulator,
                    clean_rom_title(&stem),
                    Launch::Exe(exe.clone()),
                    "emulator-rom",
                );
                d.args = c.args.replace("{rom}", &format!("\"{}\"", p.display()));
                d.external_id = Some(p.to_string_lossy().to_lowercase());
                d.exe = Some(exe.clone());
                d.size_bytes = Some(md.len());
                d.installed_at = crate::util::ctime_secs(&p);
                out.push(d);
            }
        }
    }
    out
}

#[allow(dead_code)]
fn _unused(_: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_strip_tags() {
        assert_eq!(clean_rom_title("Super_Game (USA) [!]"), "Super Game");
        assert_eq!(clean_rom_title("(x)"), "(x)");
        assert_eq!(
            clean_rom_title("Legend of Zelda, The - Link"),
            "The Legend of Zelda - Link"
        );
    }
    #[test]
    fn finds_roms() {
        let t = crate::testutil::tmp().unwrap();
        let emu = t.path().join("emu.exe");
        std::fs::write(&emu, b"MZ").unwrap();
        let roms = t.path().join("roms").join("sub");
        std::fs::create_dir_all(&roms).unwrap();
        std::fs::write(roms.join("Cool Game (EU).iso"), b"x").unwrap();
        std::fs::write(roms.join("notes.txt"), b"x").unwrap();
        let cfg = EmulatorConfig {
            name: "E".into(),
            exe: emu.display().to_string(),
            rom_dir: t.path().join("roms").display().to_string(),
            extensions: "iso, .cue".into(),
            args: "-batch {rom}".into(),
        };
        let f = detect(&[cfg]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].title, "Cool Game");
        assert!(f[0].args.starts_with("-batch \""));
    }
}
