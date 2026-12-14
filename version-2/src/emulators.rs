//! Emulators the user set up: a program, a ROM folder, extensions and a command line. Kept
//! apart from the plain settings. Until the list is first saved here, the one Launched 1 had
//! is used.

use crate::store::Store;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

const KEY: &str = "emulators";
const MAX: usize = 32;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Emulator {
    pub name: String,
    pub exe: String,
    pub rom_dir: String,
    /// As typed: separated by spaces or commas.
    pub extensions: String,
    /// `{rom}` becomes the quoted ROM path.
    pub args: String,
}

impl Emulator {
    fn extension_list(&self) -> Vec<String> {
        self.extensions
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .map(|e| e.trim_start_matches(['*', '.']).to_lowercase())
            .filter(|e| !e.is_empty())
            .collect()
    }

    fn same_library(&self, other: &Emulator) -> bool {
        self.exe.eq_ignore_ascii_case(&other.exe)
            && scan::dir_key(self.rom_dir.as_ref()) == scan::dir_key(other.rom_dir.as_ref())
    }
}

pub fn list(store: &Store) -> Vec<Emulator> {
    let read = |key: &str| {
        store
            .meta(key)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    };
    let value = read(KEY).or_else(|| read("v1_settings").and_then(|v| v.get(KEY).cloned()));
    value
        .and_then(|v| serde_json::from_value::<Vec<Emulator>>(v).ok())
        .unwrap_or_default()
}

/// The list as the game search takes it.
pub fn configs(list: &[Emulator]) -> Vec<scan::EmulatorConfig> {
    list.iter()
        .map(|e| scan::EmulatorConfig {
            name: e.name.clone(),
            exe: PathBuf::from(&e.exe),
            rom_dir: PathBuf::from(&e.rom_dir),
            extensions: e.extension_list(),
            args: e.args.clone(),
        })
        .collect()
}

/// Checks what was typed. Entries left as they were are not checked again, so a drive that
/// is unplugged does not stop the rest of the list being edited.
fn check(
    new: &[Emulator],
    old: &[Emulator],
    program_ok: &dyn Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    if new.len() > MAX {
        return Err(format!("{MAX} emulators is the most there can be."));
    }
    for e in new.iter().filter(|e| !old.contains(e)) {
        if e.name.trim().is_empty() || e.name.len() > 80 {
            return Err("Give the emulator a short name.".into());
        }
        program_ok(&e.exe)?;
        let dir = PathBuf::from(&e.rom_dir);
        if !dir.is_absolute() || !dir.is_dir() {
            return Err("Choose the folder the ROMs are in.".into());
        }
        if e.extension_list().is_empty() {
            return Err("Say which file extensions are ROMs, such as iso cue chd.".into());
        }
        if e.args.len() > 500 {
            return Err("The arguments are too long.".into());
        }
    }
    Ok(())
}

/// Saves the list. The games of an emulator that was taken out (or pointed elsewhere) leave
/// the library; the next search brings back whatever is still set up.
pub fn save(
    store: &mut Store,
    new: &[Emulator],
    program_ok: &dyn Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    let old = list(store);
    check(new, &old, program_ok)?;
    let text = serde_json::to_string(new).map_err(|e| e.to_string())?;
    store.set_meta(KEY, &text).map_err(|e| e.to_string())?;
    let sql = |e: rusqlite::Error| e.to_string();
    let tx = store.conn.transaction().map_err(sql)?;
    for gone in old
        .iter()
        .filter(|o| !o.rom_dir.trim().is_empty() && !new.iter().any(|n| n.same_library(o)))
    {
        let prefix = format!("{}\\", scan::dir_key(gone.rom_dir.as_ref()));
        tx.execute(
            "UPDATE installs SET gone=1, available=0
             WHERE platform='emulator' AND origin='scan'
               AND substr(external_id,1,length(?1))=?1",
            [&prefix],
        )
        .map_err(sql)?;
    }
    crate::library::sync_games(&tx).map_err(sql)?;
    tx.commit().map_err(sql)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emu(exe: &std::path::Path, roms: &std::path::Path) -> Emulator {
        Emulator {
            name: "Console".into(),
            exe: exe.display().to_string(),
            rom_dir: roms.display().to_string(),
            extensions: "abc, .def".into(),
            args: "{rom}".into(),
        }
    }

    #[test]
    fn launched_1s_list_is_used_until_one_is_saved() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .set_meta(
                "v1_settings",
                r#"{"emulators":[{"name":"N","exe":"C:\\e.exe","rom_dir":"C:\\r","extensions":"iso cue","args":"{rom}"}]}"#,
            )
            .unwrap();
        assert_eq!(configs(&list(&store))[0].extensions, ["iso", "cue"]);
        save(&mut store, &[], &|_| Ok(())).unwrap();
        assert!(list(&store).is_empty());
    }

    #[test]
    fn roms_are_separate_games_and_leave_with_their_emulator() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("emu.exe");
        std::fs::write(&exe, "x").unwrap();
        let roms = t.path().join("Roms");
        std::fs::create_dir(&roms).unwrap();
        for name in ["One.abc", "Two.def"] {
            std::fs::write(roms.join(name), "1").unwrap();
        }
        let mut store = Store::open_in_memory().unwrap();
        let e = emu(&exe, &roms);
        save(&mut store, std::slice::from_ref(&e), &|_| Ok(())).unwrap();
        let opts = scan::ScanOptions {
            emulators: configs(&list(&store)),
            ..Default::default()
        };
        // one ROM as Launched 1 recorded it: the path in lower case is its id
        let id = roms.join("One.abc").display().to_string().to_lowercase();
        let key = crate::library::install_key("emulator", Some(&id), None, &e.exe);
        store
            .conn
            .execute_batch(&format!(
                "INSERT INTO games(id,source,title,platform,launch_kind,launch_target,launch_args,added_at,available,present)
                 VALUES(1,'v1:a','One','emulator','exe','x','',1,1,1);
                 INSERT INTO installs(key,game_id,platform,title,launch_kind,launch_target,launch_args,external_id,available,origin,seen_at)
                 VALUES('{key}',1,'emulator','One','exe','x','','{id}',1,'v1',1);",
            ))
            .unwrap();
        let found: Vec<_> = scan::scan_with(
            &scan::Env {
                program_data: None,
                local_app_data: None,
                app_data: None,
                user_profile: None,
                public: None,
                drives: Vec::new(),
                registry: std::sync::Arc::new(scan::sys::MemRegistry::new()),
            },
            &opts,
            Default::default(),
            &scan::ScanControl::new(),
        )
        .installs
        .into_iter()
        .filter(|i| i.platform == scan::Platform::Emulator && i.tags == ["Console"])
        .collect();
        assert_eq!(found.len(), 2);
        crate::library::merge_scan(&mut store, &found, 2, &[], &|_| true).unwrap();
        assert_eq!(store.games(false).unwrap().len(), 2);
        save(&mut store, &[], &|_| Ok(())).unwrap();
        // Launched 1's own record stays
        assert_eq!(store.games(false).unwrap().len(), 1);
    }
}
