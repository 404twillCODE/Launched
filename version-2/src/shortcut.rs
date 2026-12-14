//! Desktop shortcuts that start a game directly, the same way Launched does: a launcher
//! link (`steam://…`) becomes an Internet shortcut (`.url`), a program becomes a Windows
//! shortcut (`.lnk`) with its arguments and start folder, a store app becomes a shortcut
//! to Explorer with the app's id, and a game started from a shortcut gets a copy of it.

use crate::launch::{self, Plan};
use crate::store::LaunchRow;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shortcut {
    /// An Internet shortcut to a launcher link.
    Url { url: String, icon: Option<PathBuf> },
    /// A Windows shortcut to a program.
    Link {
        target: PathBuf,
        args: String,
        cwd: Option<PathBuf>,
        icon: Option<PathBuf>,
    },
    /// The game's own shortcut, copied.
    Copy(PathBuf),
}

/// Works out the shortcut for a game, validated exactly as starting it would be.
/// `icon` is a program of the game whose icon a launcher link can show.
pub fn plan(info: &LaunchRow, icon: Option<PathBuf>) -> Result<Shortcut, String> {
    let spec = launch::Spec {
        kind: &info.kind,
        target: &info.target,
        args: &info.args,
        working_dir: info.working_dir.as_deref(),
        available: info.available,
    };
    // Escape from Tarkov is started through its own launcher, as the Play button does
    if info.kind == "exe" {
        if let Some((_, launcher)) = launch::battlestate(Path::new(&info.target)) {
            launch::plan(spec)?;
            let launcher = launcher?;
            return Ok(Shortcut::Link {
                cwd: launcher.parent().map(Path::to_path_buf),
                icon: Some(launcher.clone()),
                target: launcher,
                args: String::new(),
            });
        }
    }
    Ok(match launch::plan(spec)? {
        Plan::Uri(uri) if uri.to_ascii_lowercase().starts_with("shell:appsfolder\\") => {
            Shortcut::Link {
                target: explorer(),
                args: uri,
                cwd: None,
                icon,
            }
        }
        Plan::Uri(url) => Shortcut::Url { url, icon },
        Plan::Exe { program, args, cwd } => Shortcut::Link {
            args: args
                .iter()
                .map(|a| launch::quote_arg(a))
                .collect::<Vec<_>>()
                .join(" "),
            cwd: Some(cwd),
            icon: Some(program.clone()),
            target: program,
        },
        Plan::Shortcut { link, .. } => Shortcut::Copy(link),
    })
}

fn explorer() -> PathBuf {
    std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("windir"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"))
        .join("explorer.exe")
}

/// A file name for the shortcut from the game's title, without characters Windows does
/// not allow in names.
pub fn file_stem(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let stem = words.join(" ");
    let stem = stem.trim_end_matches(['.', ' ']);
    let stem: String = stem.chars().take(120).collect();
    // names Windows keeps for devices
    const RESERVED: &[&str] = &["con", "prn", "aux", "nul", "conin$", "conout$"];
    let lower = stem.to_lowercase();
    // COM0-9 and LPT0-9, superscript digits included
    let device = ["com", "lpt"].iter().any(|p| {
        lower.strip_prefix(p).is_some_and(|rest| {
            let mut c = rest.chars();
            matches!((c.next(), c.next()), (Some(d), None) if d.is_ascii_digit() || "¹²³".contains(d))
        })
    });
    if stem.is_empty() || device || RESERVED.contains(&lower.as_str()) {
        "Game".into()
    } else {
        stem
    }
}

/// The contents of an Internet shortcut.
fn url_file(url: &str, icon: Option<&Path>) -> String {
    let mut s = format!("[InternetShortcut]\r\nURL={url}\r\n");
    // the file is read as ANSI text, so only plain paths are given as icons
    if let Some(icon) = icon.map(|p| p.to_string_lossy()).filter(|p| p.is_ascii()) {
        s.push_str(&format!("IconFile={icon}\r\nIconIndex=0\r\n"));
    }
    s
}

/// Writes the shortcut into `dir`, named after the game. An earlier identical shortcut is
/// reused; any other file of that name is left alone and the new one is numbered instead.
/// Returns its path.
pub fn write(shortcut: &Shortcut, dir: &Path, title: &str) -> Result<PathBuf, String> {
    if !dir.is_dir() {
        return Err(format!("{} is not a folder.", dir.display()));
    }
    let stem = file_stem(title);
    let fail = |e: &dyn std::fmt::Display| format!("The shortcut could not be created: {e}");
    let ext = match shortcut {
        Shortcut::Url { .. } => "url",
        _ => "lnk",
    };
    // made in a scratch file first, so it can be compared with what is already there
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let scratch = std::env::temp_dir().join(format!("launched-shortcut-{nanos:x}.{ext}"));
    let made = match shortcut {
        Shortcut::Url { url, icon } => {
            std::fs::write(&scratch, url_file(url, icon.as_deref())).map_err(|e| fail(&e))
        }
        Shortcut::Copy(link) => std::fs::copy(link, &scratch)
            .map(|_| ())
            .map_err(|e| fail(&e)),
        Shortcut::Link {
            target,
            args,
            cwd,
            icon,
        } => save_link(
            &scratch,
            target,
            args,
            cwd.as_deref(),
            icon.as_deref(),
            title,
        )
        .map_err(|e| fail(&e)),
    };
    // a Windows shortcut records times and ids, so two made alike differ in their bytes;
    // they are compared by what they start instead
    let is_link = matches!(shortcut, Shortcut::Link { .. });
    let placed = made.and_then(|()| {
        place(&scratch, dir, &stem, ext, is_link.then_some(link_summary)).map_err(|e| fail(&e))
    });
    let _ = std::fs::remove_file(&scratch);
    placed
}

/// Puts the finished shortcut at `dir/stem.ext`, or `stem (2).ext` and so on when another
/// file already has the name.
fn place(
    made: &Path,
    dir: &Path,
    stem: &str,
    ext: &str,
    summary: Option<fn(&Path) -> Option<String>>,
) -> std::io::Result<PathBuf> {
    let bytes = std::fs::read(made)?;
    let mine = summary.and_then(|f| f(made));
    for n in 1..=50 {
        let name = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let path = dir.join(name);
        match std::fs::read(&path) {
            Ok(old) if old == bytes => return Ok(path),
            Ok(_) if mine.is_some() && summary.and_then(|f| f(&path)) == mine => {
                // the same shortcut made before: brought up to date in place
                std::fs::write(&path, &bytes)?;
                return Ok(path);
            }
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // create_new: never replaces a file that appeared in the meantime
                use std::io::Write;
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)?;
                f.write_all(&bytes)?;
                return Ok(path);
            }
            Err(_) => continue,
        }
    }
    Err(std::io::Error::other("too many shortcuts of that name"))
}

/// Runs `f` with COM ready on this thread.
#[cfg(windows)]
fn with_com<T>(f: impl FnOnce() -> windows::core::Result<T>) -> windows::core::Result<T> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    // SAFETY: plain COM set-up for this thread; undone below only if it succeeded.
    let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let r = f();
    if started {
        // SAFETY: balances the successful CoInitializeEx above, on the same thread.
        unsafe { CoUninitialize() };
    }
    r
}

#[cfg(windows)]
fn save_link(
    path: &Path,
    target: &Path,
    args: &str,
    cwd: Option<&Path>,
    icon: Option<&Path>,
    title: &str,
) -> windows::core::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    with_com(|| {
        // SAFETY: standard IShellLinkW use; every string passed lives until the call returns.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(target.as_os_str()))?;
            if !args.is_empty() {
                link.SetArguments(&HSTRING::from(args))?;
            }
            if let Some(cwd) = cwd {
                link.SetWorkingDirectory(&HSTRING::from(cwd.as_os_str()))?;
            }
            if let Some(icon) = icon {
                link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
            }
            link.SetDescription(&HSTRING::from(format!("Play {title}")))?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(path.as_os_str()), true)
        }
    })
}

/// What a Windows shortcut starts and how it describes itself, to recognise one made
/// before.
#[cfg(windows)]
fn link_summary(path: &Path) -> Option<String> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH};
    let text = |buf: &[u16]| {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    };
    with_com(|| {
        // SAFETY: standard IShellLinkW use; every buffer outlives the call that fills it.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
            let (mut target, mut args, mut cwd, mut desc) =
                ([0u16; 1024], [0u16; 2048], [0u16; 1024], [0u16; 1024]);
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
            link.GetArguments(&mut args)?;
            link.GetWorkingDirectory(&mut cwd)?;
            link.GetDescription(&mut desc)?;
            Ok(format!(
                "{}\n{}\n{}\n{}",
                text(&target),
                text(&args),
                text(&cwd),
                text(&desc)
            ))
        }
    })
    .ok()
}

#[cfg(not(windows))]
fn link_summary(_: &Path) -> Option<String> {
    None
}

#[cfg(not(windows))]
fn save_link(
    _: &Path,
    _: &Path,
    _: &str,
    _: Option<&Path>,
    _: Option<&Path>,
    _: &str,
) -> Result<(), String> {
    Err("Shortcuts can only be made on Windows.".into())
}

/// The user's Desktop folder (which may be redirected, for example to OneDrive).
#[cfg(windows)]
pub fn desktop() -> Result<PathBuf, String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: the returned buffer is read once and then freed with CoTaskMemFree.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
            .map_err(|e| format!("Could not find your Desktop: {e}"))?;
        let path = p.to_string();
        CoTaskMemFree(Some(p.0 as _));
        path.map(PathBuf::from)
            .map_err(|e| format!("Could not find your Desktop: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: &str, target: &str, args: &str, wd: Option<&str>) -> LaunchRow {
        LaunchRow {
            title: "Made-Up Orbit".into(),
            kind: kind.into(),
            target: target.into(),
            args: args.into(),
            working_dir: wd.map(str::to_string),
            available: true,
        }
    }

    #[test]
    fn names_are_safe_file_names() {
        assert_eq!(
            file_stem("STAR WARS: Galactic Racer™"),
            "STAR WARS Galactic Racer™"
        );
        assert_eq!(file_stem("a/b\\c?*  d."), "a b c d");
        assert_eq!(file_stem("  ...  "), "Game");
        assert_eq!(file_stem("CON"), "Game");
        assert_eq!(file_stem("com7"), "Game");
        assert_eq!(file_stem("LPT¹"), "Game");
        assert_eq!(file_stem("COM10"), "COM10");
    }

    #[test]
    fn launcher_links_become_internet_shortcuts() {
        let dir = tempfile::tempdir().unwrap();
        let s = plan(&row("uri", "steam://rungameid/10", "", None), None).unwrap();
        assert_eq!(
            s,
            Shortcut::Url {
                url: "steam://rungameid/10".into(),
                icon: None
            }
        );
        let path = write(&s, dir.path(), "Made-Up: Orbit").unwrap();
        assert_eq!(path.file_name().unwrap(), "Made-Up Orbit.url");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "[InternetShortcut]\r\nURL=steam://rungameid/10\r\n");
        // the same shortcut again is the same file; a different file of that name is kept
        assert_eq!(write(&s, dir.path(), "Made-Up: Orbit").unwrap(), path);
        std::fs::write(dir.path().join("Other.url"), "mine").unwrap();
        let other = write(&s, dir.path(), "Other").unwrap();
        assert_eq!(other.file_name().unwrap(), "Other (2).url");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("Other.url")).unwrap(),
            "mine"
        );
        // links Launched would not open are not turned into shortcuts either
        assert!(plan(&row("uri", "https://example.invalid/", "", None), None).is_err());

        let app = plan(
            &row("uri", "shell:AppsFolder\\Maker.Game_abc!App", "", None),
            None,
        )
        .unwrap();
        match app {
            Shortcut::Link { target, args, .. } => {
                assert!(target.ends_with("explorer.exe"));
                assert_eq!(args, "shell:AppsFolder\\Maker.Game_abc!App");
            }
            other => panic!("{other:?}"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn programs_become_windows_shortcuts_with_their_options() {
        use windows::core::{Interface, HSTRING};
        use windows::Win32::System::Com::{
            CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Orbit Game");
        std::fs::create_dir(&game).unwrap();
        // the target is never started, so a stand-in file is enough
        let exe = game.join("orbit.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let s = plan(
            &row(
                "exe",
                &exe.to_string_lossy(),
                "-windowed \"two words\"",
                None,
            ),
            None,
        )
        .unwrap();
        let out = dir.path().join("desk");
        std::fs::create_dir(&out).unwrap();
        let path = write(&s, &out, "Made-Up Orbit").unwrap();
        // the same shortcut made again is recognised, not numbered
        assert_eq!(write(&s, &out, "Made-Up Orbit").unwrap(), path);
        assert_eq!(path.file_name().unwrap(), "Made-Up Orbit.lnk");

        // read it back the way Explorer would
        let (target, args, cwd) = with_com(|| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
            let mut t = [0u16; 1024];
            let mut a = [0u16; 1024];
            let mut w = [0u16; 1024];
            link.GetPath(&mut t, std::ptr::null_mut(), 0)?;
            link.GetArguments(&mut a)?;
            link.GetWorkingDirectory(&mut w)?;
            let s = |b: &[u16]| {
                String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())])
            };
            Ok((s(&t), s(&a), s(&w)))
        })
        .unwrap();
        let same = |a: &str, b: &Path| {
            std::fs::canonicalize(a).unwrap() == std::fs::canonicalize(b).unwrap()
        };
        assert!(same(&target, &exe), "{target}");
        assert_eq!(args, "-windowed \"two words\"");
        assert!(same(&cwd, &game), "{cwd}");

        // a game that is itself a shortcut gets a copy of it
        let copy = plan(&row("exe", &path.to_string_lossy(), "", None), None).unwrap();
        assert_eq!(copy, Shortcut::Copy(path.clone()));
        let again = dir.path().join("again");
        std::fs::create_dir(&again).unwrap();
        let copied = write(&copy, &again, "Made-Up Orbit").unwrap();
        assert_eq!(
            std::fs::read(&copied).unwrap(),
            std::fs::read(&path).unwrap()
        );

        // a missing program gives no shortcut
        assert!(plan(&row("exe", "C:/no/such/game.exe", "", None), None).is_err());
    }
}
