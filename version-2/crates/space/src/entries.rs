//! Windows' list of installed programs (the registry `Uninstall` keys), as plain data.
//!
//! Launchers write one entry per game there: on the development PC, Steam writes
//! `Steam App <id>`, the Epic Games Launcher `EpicGames-<AppName>`, Ubisoft Connect
//! `Uplay Install <id>` and the Riot Client `Riot Game <product>.<patchline>`. Standalone
//! installers write their own entries under any name. [`crate::system::uninstall_entries`]
//! reads them; everything here works on the snapshot so it can be tested.

/// Which part of the registry an entry came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hive {
    /// `HKEY_CURRENT_USER`, for programs installed for this user only.
    CurrentUser,
    /// `HKEY_LOCAL_MACHINE`, 64-bit view.
    Machine64,
    /// `HKEY_LOCAL_MACHINE`, 32-bit view (`WOW6432Node`).
    Machine32,
}

impl Hive {
    pub fn label(self) -> &'static str {
        match self {
            Hive::CurrentUser => "HKCU",
            Hive::Machine64 => "HKLM",
            Hive::Machine32 => "HKLM (32-bit)",
        }
    }
}

/// One program in Windows' list of installed programs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UninstallEntry {
    pub hive: Option<Hive>,
    /// The registry key name, such as `Steam App 12345` or a product GUID.
    pub key: String,
    pub display_name: Option<String>,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
    /// The command Windows' Installed apps page runs to uninstall it.
    pub uninstall_string: Option<String>,
    /// `DisplayIcon`, often the game's or the uninstaller's executable (`path,index`).
    pub display_icon: Option<String>,
    /// Hidden from Installed apps (components, redistributables).
    pub system_component: bool,
    /// What the installer said it takes, in KiB.
    pub estimated_size_kb: Option<u64>,
}

impl UninstallEntry {
    /// True when the entry still describes an installed program. Steam leaves an empty
    /// `Steam App <id>` key behind when a game is uninstalled, so only an entry with an
    /// uninstall command counts.
    pub fn is_live(&self) -> bool {
        self.uninstall_string
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    /// Where its own uninstaller lives, if the command names a program by full path.
    pub fn uninstaller_key(&self) -> Option<String> {
        let s = self.uninstall_string.as_deref()?.trim();
        let program = if let Some(rest) = s.strip_prefix('"') {
            rest.split('"').next()?
        } else {
            let lower = s.to_ascii_lowercase();
            let end = lower.find(".exe")? + 4;
            &s[..end]
        };
        crate::paths::key(program)
    }

    /// The executable `DisplayIcon` points at, without its icon index.
    pub fn icon_key(&self) -> Option<String> {
        let s = self.display_icon.as_deref()?.trim().trim_matches('"');
        let s = match s.rfind(',') {
            Some(i) if s[i + 1..].trim().parse::<i64>().is_ok() => &s[..i],
            _ => s,
        };
        crate::paths::key(s)
    }

    pub fn location_key(&self) -> Option<String> {
        crate::paths::key(self.install_location.as_deref()?)
    }
}

/// Finds a live entry by key name (case-insensitive).
pub fn find_key<'a>(entries: &'a [UninstallEntry], name: &str) -> Option<&'a UninstallEntry> {
    entries
        .iter()
        .find(|e| e.is_live() && e.key.eq_ignore_ascii_case(name))
}

/// Any entry with this key name, live or left behind.
pub fn any_key<'a>(entries: &'a [UninstallEntry], name: &str) -> Option<&'a UninstallEntry> {
    entries.iter().find(|e| e.key.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_keys_left_by_launchers_are_not_live() {
        let left = UninstallEntry {
            key: "Steam App 10".into(),
            ..Default::default()
        };
        let live = UninstallEntry {
            key: "steam app 20".into(),
            uninstall_string: Some("\"C:\\Launcher\\launcher.exe\" x".into()),
            ..Default::default()
        };
        let all = [left, live];
        assert!(find_key(&all, "Steam App 10").is_none());
        assert!(any_key(&all, "Steam App 10").is_some());
        assert_eq!(find_key(&all, "Steam App 20").unwrap().key, "steam app 20");
    }

    #[test]
    fn uninstaller_and_icon_paths_are_read() {
        let e = UninstallEntry {
            uninstall_string: Some("\"D:\\Games\\Some Game\\unins000.exe\" /x".into()),
            display_icon: Some("\"D:\\Games\\Some Game\\game.exe\",0".into()),
            ..Default::default()
        };
        assert_eq!(
            e.uninstaller_key().unwrap(),
            "d:\\games\\some game\\unins000.exe"
        );
        assert_eq!(e.icon_key().unwrap(), "d:\\games\\some game\\game.exe");
        let bare = UninstallEntry {
            uninstall_string: Some("C:\\Program Files\\Tool Kit\\remove.exe /quiet".into()),
            display_icon: Some("C:\\Icons\\a,b.ico".into()),
            ..Default::default()
        };
        assert_eq!(
            bare.uninstaller_key().unwrap(),
            "c:\\program files\\tool kit\\remove.exe"
        );
        assert_eq!(bare.icon_key().unwrap(), "c:\\icons\\a,b.ico");
        let msi = UninstallEntry {
            uninstall_string: Some("MsiExec.exe /X{0000}".into()),
            ..Default::default()
        };
        assert_eq!(msi.uninstaller_key(), None);
    }
}
