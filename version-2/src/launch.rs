//! Starting games. A launch is first turned into a [`Plan`] (pure and fully validated),
//! then executed. No command shell is ever involved: executables are started directly
//! with an argument list, and launcher links and shortcuts go to Windows' own handlers.
//! Batch and command scripts are never started.

use std::path::{Path, PathBuf};

/// What to start, as stored for a game.
#[derive(Debug, Clone, Copy)]
pub struct Spec<'a> {
    pub kind: &'a str,
    pub target: &'a str,
    pub args: &'a str,
    pub working_dir: Option<&'a str>,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// A launcher link such as `steam://rungameid/…`, opened by its registered handler.
    Uri(String),
    /// An executable started directly.
    Exe {
        program: PathBuf,
        args: Vec<String>,
        cwd: PathBuf,
    },
    /// A Windows shortcut (`.lnk`), opened the way Explorer opens it. The shortcut carries
    /// its own arguments, so none are added.
    Shortcut { link: PathBuf, cwd: PathBuf },
}

/// Launcher link prefixes that may be opened. Anything else is refused.
const SAFE_SCHEMES: &[&str] = &[
    "steam://",
    "com.epicgames.launcher://",
    "uplay://",
    "battlenet://",
    "amazon-games://",
    "origin2://",
    "goggalaxy://",
    "ms-xbl-",
    "xbox://",
    "itch://",
    "rockstar://",
    "eadesktop://",
    "ea://",
    "riotclient://",
];

pub fn is_safe_uri(uri: &str) -> bool {
    if uri.is_empty() || uri.len() > 2048 || uri.chars().any(char::is_control) {
        return false;
    }
    let lower = uri.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("shell:appsfolder\\") {
        // a packaged app id: `Publisher.App_hash!EntryPoint`
        return !rest.is_empty() && !rest.contains(['"', ' ', '\\', '/']);
    }
    // a space or quote could smuggle extra arguments to the protocol handler
    if uri.contains([' ', '"']) {
        return false;
    }
    SAFE_SCHEMES.iter().any(|s| lower.starts_with(s))
}

/// Splits stored launch arguments into a list, honouring double quotes.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    out
}

/// What kind of file a game is started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Program,
    Shortcut,
}

fn check_exe(p: &Path) -> Result<Target, String> {
    let s = p.to_string_lossy();
    if s.contains('\0') || s.len() > 32_000 {
        return Err("The game's file path is not valid.".into());
    }
    if s.starts_with("\\\\") || s.starts_with("//") {
        return Err("Games on network paths are not started, for safety.".into());
    }
    if !p.is_absolute() {
        return Err("The game's file path is not a full path.".into());
    }
    if !crate::paths::is_drive_path(p) {
        return Err("Only games on a local drive are started, for safety.".into());
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let target = match ext.as_str() {
        "exe" => Target::Program,
        "lnk" => Target::Shortcut,
        _ => {
            return Err(format!(
                "{} is not a program file, so it was not started.",
                file_name(p)
            ))
        }
    };
    if !p.is_file() {
        return Err(format!(
            "{} is no longer there. The game may have been moved or uninstalled.",
            p.display()
        ));
    }
    Ok(target)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// Validates a stored launch and decides exactly what will be started.
pub fn plan(spec: Spec) -> Result<Plan, String> {
    match spec.kind {
        "uri" => {
            if !is_safe_uri(spec.target) {
                return Err("This game's launch link is not one Launched knows to be safe.".into());
            }
            Ok(Plan::Uri(spec.target.to_string()))
        }
        "exe" => {
            let program = PathBuf::from(spec.target);
            if !spec.available && !program.is_file() {
                return Err(format!(
                    "The game files are no longer at {}. Reconnect the drive or reinstall the game.",
                    program.parent().unwrap_or(&program).display()
                ));
            }
            let target = check_exe(&program)?;
            let cwd = match spec.working_dir.map(str::trim).filter(|w| !w.is_empty()) {
                Some(w) => {
                    let w = PathBuf::from(w);
                    if !crate::paths::is_drive_path(&w) {
                        return Err("The game's start folder is not on a local drive.".into());
                    }
                    if !w.is_dir() {
                        return Err(format!(
                            "The game's start folder {} does not exist.",
                            w.display()
                        ));
                    }
                    w
                }
                None => program
                    .parent()
                    .map(Path::to_path_buf)
                    .ok_or("The game's file path has no folder.")?,
            };
            Ok(match target {
                Target::Program => Plan::Exe {
                    args: split_args(spec.args),
                    program,
                    cwd,
                },
                Target::Shortcut => Plan::Shortcut { link: program, cwd },
            })
        }
        other => Err(format!("Unknown launch type '{other}'.")),
    }
}

/// Quotes one argument the way Windows programs parse their command line.
pub fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// Starts a validated plan.
#[cfg(windows)]
pub fn execute(plan: &Plan) -> Result<(), String> {
    match plan {
        Plan::Uri(uri) => shell_open("open", uri, None, None)
            .map_err(|e| format!("{e} The game's launcher may not be installed.")),
        Plan::Exe { program, args, cwd } => {
            match std::process::Command::new(program)
                .args(args)
                .current_dir(cwd)
                .spawn()
            {
                Ok(_child) => Ok(()),
                // ERROR_ELEVATION_REQUIRED: let Windows show its own administrator prompt.
                Err(e) if e.raw_os_error() == Some(740) => {
                    let joined = args
                        .iter()
                        .map(|a| quote_arg(a))
                        .collect::<Vec<_>>()
                        .join(" ");
                    shell_open(
                        "open",
                        &program.to_string_lossy(),
                        Some(&joined).filter(|j| !j.is_empty()),
                        Some(cwd),
                    )
                }
                Err(e) => Err(format!(
                    "Windows could not start {}: {e}",
                    file_name(program)
                )),
            }
        }
        Plan::Shortcut { link, cwd } => {
            shell_open("open", &link.to_string_lossy(), None, Some(cwd))
        }
    }
}

/// Escape from Tarkov must be started from the Battlestate Games Launcher, which prepares
/// sign-in and BattlEye. For one of its executables this returns the game's name and the
/// launcher to start instead (or an error when the launcher cannot be found).
pub fn battlestate(program: &Path) -> Option<(&'static str, Result<PathBuf, String>)> {
    let name = battlestate_game(program)?;
    let found = battlestate_candidates(program)
        .into_iter()
        .find(|p| crate::paths::is_drive_path(p) && p.is_file())
        .ok_or_else(|| {
            format!(
                "{name} needs the Battlestate Games Launcher to start sign-in and BattlEye. \
                 Install or repair the official launcher, then try again."
            )
        });
    Some((name, found))
}

fn battlestate_game(program: &Path) -> Option<&'static str> {
    match program.file_name()?.to_str()?.to_ascii_lowercase().as_str() {
        "escapefromtarkov.exe" | "escapefromtarkov_be.exe" => Some("Escape from Tarkov"),
        "escapefromtarkovarena.exe" | "escapefromtarkovarena_be.exe" => {
            Some("Escape from Tarkov: Arena")
        }
        _ => None,
    }
}

fn battlestate_candidates(program: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = program.parent() {
        // the Steam edition bundles its own launcher; standalone installs usually share a parent
        out.push(dir.join("launcher").join("BsgLauncher.exe"));
        if let Some(parent) = dir.parent() {
            out.push(parent.join("BsgLauncher").join("BsgLauncher.exe"));
        }
    }
    #[cfg(windows)]
    out.extend(
        crate::registry::installed_locations("battlestate games launcher")
            .into_iter()
            .map(|d| d.join("BsgLauncher.exe")),
    );
    out
}

/// Links Launched opens to manage a game: Steam's uninstaller or Windows' Installed apps.
pub fn is_manage_link(link: &str) -> bool {
    if link == crate::manage::INSTALLED_APPS {
        return true;
    }
    link.strip_prefix("steam://uninstall/").is_some_and(|id| {
        !id.is_empty() && id.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Opens a manage link (see [`is_manage_link`]); anything else is refused.
#[cfg(windows)]
pub fn open_manage_link(link: &str) -> Result<(), String> {
    if !is_manage_link(link) {
        return Err("That link is not one Launched opens.".into());
    }
    shell_open("open", link, None, None)
}

/// The two Steam links the Updates list may open: the game's page in Steam (where its
/// Update button is) and Steam's "run", which updates the game first if it must.
pub fn steam_update_link(appid: u32, play: bool) -> String {
    if play {
        format!("steam://run/{appid}")
    } else {
        format!("steam://nav/games/details/{appid}")
    }
}

pub fn is_update_link(link: &str) -> bool {
    ["steam://nav/games/details/", "steam://run/"]
        .iter()
        .filter_map(|p| link.strip_prefix(p))
        .any(|id| id.parse::<u32>().is_ok_and(|n| n > 0) && id.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(windows)]
pub fn open_update_link(link: &str) -> Result<(), String> {
    if !is_update_link(link) {
        return Err("That link is not one Launched opens.".into());
    }
    shell_open("open", link, None, None)
}

/// Store pages a suggested game links to, opened in the default browser.
pub fn is_store_page(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    [
        "store.steampowered.com",
        "www.gog.com",
        "store.epicgames.com",
    ]
    .contains(&host)
        && path.starts_with('/')
        && path.len() < 300
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_.%".contains(&b))
}

#[cfg(windows)]
pub fn open_store_page(url: &str) -> Result<(), String> {
    if !is_store_page(url) {
        return Err("That link is not one Launched opens.".into());
    }
    shell_open("open", url, None, None)
}

/// Opens a launcher so the user can sign in there (a fixed target from the history crate).
#[cfg(windows)]
pub fn open_launcher_target(target: &str) -> Result<(), String> {
    const ALLOWED: &[&str] = &[
        "steam://open/main",
        "com.epicgames.launcher://",
        "shell:AppsFolder\\Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App",
        "goggalaxy://",
    ];
    if !ALLOWED.contains(&target) {
        return Err("That launcher cannot be opened from here.".into());
    }
    shell_open("open", target, None, None)
}

/// Opens one of Launched's own pages (fixed addresses only) in the browser.
#[cfg(windows)]
pub fn open_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://github.com/404twillCODE/Launched") {
        return Err("That link is not one Launched opens.".into());
    }
    shell_open("open", url, None, None)
}

/// Starts a game's registered uninstaller directly, never through a command shell. When
/// it needs administrator rights, Windows is asked to start it elevated (it shows its own
/// prompt).
#[cfg(windows)]
pub fn run_uninstaller(cmd: &space::command::Command) -> Result<(), String> {
    const ELEVATION_REQUIRED: i32 = 740;
    match std::process::Command::new(&cmd.program)
        .args(&cmd.args)
        .spawn()
    {
        Ok(_) => Ok(()),
        Err(e) if e.raw_os_error() == Some(ELEVATION_REQUIRED) => {
            let args = cmd
                .args
                .iter()
                .map(|a| space::command::quote_arg(a))
                .collect::<Vec<_>>()
                .join(" ");
            shell_open("runas", &cmd.program.to_string_lossy(), Some(&args), None)
        }
        Err(e) => Err(format!("The uninstaller could not be started: {e}")),
    }
}

/// Shows a folder in File Explorer.
#[cfg(windows)]
pub fn show_folder(dir: &Path) -> Result<(), String> {
    shell_open("explore", &dir.to_string_lossy(), None, None)
}

#[cfg(windows)]
fn shell_open(
    verb: &str,
    target: &str,
    args: Option<&String>,
    cwd: Option<&PathBuf>,
) -> Result<(), String> {
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // Shell handlers expect COM on the calling thread; commands run on worker threads.
    // SAFETY: plain COM initialisation for this thread, balanced below when it succeeded.
    let com = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    } >= 0;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let verb = wide(verb);
    let file = wide(target);
    let params = args.map(|a| wide(a));
    let dir = cwd.map(|d| wide(&d.to_string_lossy()));
    // SAFETY: every pointer refers to a live, NUL-terminated UTF-16 buffer owned above.
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            dir.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            SW_SHOWNORMAL,
        )
    } as isize;
    if com {
        // SAFETY: balances the successful CoInitializeEx above, on the same thread.
        unsafe { CoUninitialize() };
    }
    if code > 32 {
        return Ok(());
    }
    Err(match code {
        2 | 3 => "Windows could not find what to start.".into(),
        5 => "Windows denied access.".into(),
        26..=31 => "Windows has no program registered for this link.".into(),
        other => format!("Windows could not start it (code {other})."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec<'a>(kind: &'a str, target: &'a str) -> Spec<'a> {
        Spec {
            kind,
            target,
            args: "",
            working_dir: None,
            available: true,
        }
    }

    #[test]
    fn launcher_links_are_checked() {
        for ok in [
            "steam://rungameid/250820",
            "com.epicgames.launcher://apps/abc%3Adef?action=launch&silent=true",
            "uplay://launch/635/0",
            "shell:AppsFolder\\Publisher.Game_8wekyb3d8bbwe!App",
        ] {
            assert_eq!(plan(spec("uri", ok)), Ok(Plan::Uri(ok.into())), "{ok}");
        }
        for bad in [
            "cmd://calc",
            "file:///C:/Windows/System32/calc.exe",
            "steam://run/1 --evil",
            "steam://run/1\"x",
            "steam://run/1\n",
            "shell:AppsFolder\\",
            "shell:AppsFolder\\..\\x y",
            "",
        ] {
            assert!(plan(spec("uri", bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn executables_get_arguments_and_their_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("game.exe");
        std::fs::write(&exe, b"").unwrap();
        let target = exe.to_string_lossy().into_owned();
        let p = plan(Spec {
            args: "-windowed \"C:/Roms/My Game.nds\" --x=\"a b\"",
            ..spec("exe", &target)
        })
        .unwrap();
        assert_eq!(
            p,
            Plan::Exe {
                program: exe.clone(),
                args: vec![
                    "-windowed".into(),
                    "C:/Roms/My Game.nds".into(),
                    "--x=a b".into()
                ],
                cwd: dir.path().to_path_buf(),
            }
        );

        let other = tempfile::tempdir().unwrap();
        let wd = other.path().to_string_lossy().into_owned();
        let p = plan(Spec {
            working_dir: Some(&wd),
            ..spec("exe", &target)
        })
        .unwrap();
        assert!(
            matches!(p, Plan::Exe { ref cwd, ref args, .. } if cwd == other.path() && args.is_empty())
        );

        let e = plan(Spec {
            working_dir: Some("C:/no/such/folder/anywhere"),
            ..spec("exe", &target)
        })
        .unwrap_err();
        assert!(e.contains("start folder"), "{e}");
    }

    #[test]
    fn unsafe_or_missing_executables_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("run.bat");
        std::fs::write(&script, b"").unwrap();
        let script = script.to_string_lossy().into_owned();
        assert!(plan(spec("exe", &script))
            .unwrap_err()
            .contains("not a program"));
        assert!(plan(spec("exe", "game.exe"))
            .unwrap_err()
            .contains("full path"));
        assert!(plan(spec("exe", "\\\\server\\share\\game.exe"))
            .unwrap_err()
            .contains("network"));
        for odd in [
            "\\\\?\\UNC\\server\\share\\game.exe",
            "\\\\.\\PhysicalDrive0\\game.exe",
            "\\\\?\\Volume{1}\\game.exe",
        ] {
            assert!(plan(spec("exe", odd)).is_err(), "{odd}");
        }
        let cmd = dir.path().join("run.cmd");
        std::fs::write(&cmd, b"").unwrap();
        assert!(plan(spec("exe", &cmd.to_string_lossy()))
            .unwrap_err()
            .contains("not a program"));
        assert!(plan(spec("exe", "C:/definitely/missing/game.exe"))
            .unwrap_err()
            .contains("no longer there"));
        let gone = plan(Spec {
            available: false,
            ..spec("exe", "Z:/unplugged/game.exe")
        })
        .unwrap_err();
        assert!(gone.contains("Reconnect"), "{gone}");
        assert!(plan(spec("teleport", "x")).is_err());
    }

    #[test]
    fn shortcuts_open_through_windows_without_extra_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("Game.lnk");
        std::fs::write(&link, b"").unwrap();
        let target = link.to_string_lossy().into_owned();
        let p = plan(Spec {
            args: "-ignored",
            ..spec("exe", &target)
        })
        .unwrap();
        assert_eq!(
            p,
            Plan::Shortcut {
                link: link.clone(),
                cwd: dir.path().to_path_buf()
            }
        );
    }

    #[test]
    fn tarkov_goes_through_its_own_launcher() {
        let dir = tempfile::tempdir().unwrap();
        let game_dir = dir.path().join("EFT");
        std::fs::create_dir_all(game_dir.join("launcher")).unwrap();
        let game = game_dir.join("EscapeFromTarkov.exe");
        std::fs::write(&game, b"").unwrap();
        let bundled = game_dir.join("launcher").join("BsgLauncher.exe");
        std::fs::write(&bundled, b"").unwrap();
        let (name, found) = battlestate(&game).unwrap();
        assert_eq!(name, "Escape from Tarkov");
        assert_eq!(found.unwrap(), bundled);
        assert_eq!(
            battlestate_game(Path::new("D:/x/ESCAPEFROMTARKOVARENA_BE.EXE")),
            Some("Escape from Tarkov: Arena")
        );
        for other in ["BsgLauncher.exe", "TarkovTool.exe", "Game.exe"] {
            assert!(battlestate(Path::new(other)).is_none(), "{other}");
        }
    }

    #[test]
    fn only_known_manage_links_open() {
        assert!(is_update_link(&steam_update_link(250820, false)));
        assert!(is_update_link(&steam_update_link(250820, true)));
        for bad in [
            "steam://run/0",
            "steam://run/1 -x",
            "steam://nav/games/details/",
            "steam://install/5",
            "steam://run/99999999999",
        ] {
            assert!(!is_update_link(bad), "{bad}");
        }
        assert!(is_store_page("https://store.steampowered.com/app/620/"));
        assert!(is_store_page("https://www.gog.com/en/game/x_y"));
        for bad in [
            "http://store.steampowered.com/app/1/",
            "https://store.steampowered.com.evil.com/",
            "https://www.gog.com/a?b",
            "https://example.com/",
        ] {
            assert!(!is_store_page(bad), "{bad}");
        }
        assert!(is_manage_link("steam://uninstall/250820"));
        assert!(is_manage_link("ms-settings:appsfeatures"));
        for bad in [
            "steam://uninstall/",
            "steam://uninstall/12 x",
            "steam://uninstall/12/../run",
            "steam://rungameid/1",
            "ms-settings:privacy",
            "C:/Windows/System32/cmd.exe",
        ] {
            assert!(!is_manage_link(bad), "{bad}");
        }
    }

    #[test]
    fn arguments_split_and_quote_back() {
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("  a   b "), ["a", "b"]);
        assert_eq!(split_args("\"\" x"), ["", "x"]);
        assert_eq!(split_args("\"C:/A B/c.iso\""), ["C:/A B/c.iso"]);
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("C:\\A B\\"), "\"C:\\A B\\\\\"");
        assert_eq!(quote_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
    }

    #[cfg(windows)]
    #[test]
    fn uninstallers_are_started_directly() {
        // a harmless program stands in for an uninstaller
        let sys = space::system::system_dir();
        let ok = space::command::Command {
            program: sys.join("hostname.exe"),
            args: Vec::new(),
        };
        assert!(run_uninstaller(&ok).is_ok());
        let missing = space::command::Command {
            program: sys.join("no-such-uninstaller.exe"),
            args: vec!["/S".into()],
        };
        assert!(run_uninstaller(&missing).is_err());
    }
}
