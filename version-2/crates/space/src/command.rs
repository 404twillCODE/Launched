//! Turning a registered uninstall command into a program and an argument list that the
//! app can start directly, without a command shell.

use std::path::{Path, PathBuf};

/// A program to start directly, with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl Command {
    /// The command line as it would be shown to the user.
    pub fn display(&self) -> String {
        std::iter::once(quote_arg(&self.program.to_string_lossy()))
            .chain(self.args.iter().map(|a| quote_arg(a)))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    Empty,
    /// Not a full path on a local drive.
    NotLocal,
    /// Not an `.exe`.
    NotProgram,
    /// The program is not there.
    Missing(PathBuf),
    /// A shell or script host, which Launched never starts.
    Refused(String),
    /// A Windows Installer command Launched does not understand.
    OddInstaller,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CommandError::Empty => write!(f, "the uninstall command is empty"),
            CommandError::NotLocal => write!(f, "the uninstaller is not on a local drive"),
            CommandError::NotProgram => write!(f, "the uninstaller is not a program file"),
            CommandError::Missing(p) => write!(f, "the uninstaller {} is missing", p.display()),
            CommandError::Refused(n) => write!(f, "{n} is not started, for safety"),
            CommandError::OddInstaller => {
                write!(f, "the Windows Installer command is not a plain uninstall")
            }
        }
    }
}

/// Programs that run other code from text: never started, whatever an entry says.
const REFUSED: &[&str] = &[
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wscript.exe",
    "cscript.exe",
    "mshta.exe",
    "rundll32.exe",
    "regsvr32.exe",
    "explorer.exe",
    "conhost.exe",
    "wsl.exe",
    "bash.exe",
];

/// Parses an `UninstallString`.
///
/// * A quoted program is taken as written.
/// * An unquoted one may contain spaces (`C:\Program Files\X\uninstall.exe /S`): the
///   shortest prefix ending in `.exe` that exists is the program.
/// * `MsiExec.exe /I{GUID}` or `/X{GUID}` becomes `<system>\msiexec.exe /X{GUID}`, which
///   opens Windows Installer's own uninstall prompt.
///
/// `system_dir` is Windows' `System32` folder; `exists` reports whether a file exists.
pub fn parse(
    raw: &str,
    system_dir: &Path,
    exists: &dyn Fn(&Path) -> bool,
) -> Result<Command, CommandError> {
    let s = raw.trim();
    if s.is_empty() || s.contains('\0') {
        return Err(CommandError::Empty);
    }
    let (program, rest) = if let Some(after) = s.strip_prefix('"') {
        let end = after.find('"').ok_or(CommandError::Empty)?;
        (after[..end].to_string(), after[end + 1..].to_string())
    } else {
        split_unquoted(s, exists)?
    };
    let program = program.trim();
    let name = program
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    if name == "msiexec.exe" || name == "msiexec" {
        return msiexec(&rest, system_dir);
    }
    if REFUSED.contains(&name.as_str()) {
        return Err(CommandError::Refused(name));
    }
    let path = PathBuf::from(program);
    if !crate::paths::is_drive_path(&path) {
        return Err(CommandError::NotLocal);
    }
    if !name.ends_with(".exe") {
        return Err(CommandError::NotProgram);
    }
    if !exists(&path) {
        return Err(CommandError::Missing(path));
    }
    Ok(Command {
        program: path,
        args: split_args(&rest),
    })
}

fn split_unquoted(
    s: &str,
    exists: &dyn Fn(&Path) -> bool,
) -> Result<(String, String), CommandError> {
    let lower = s.to_ascii_lowercase();
    let mut first = None;
    let mut from = 0;
    while let Some(i) = lower[from..].find(".exe") {
        let end = from + i + 4;
        let at_boundary = s[end..].chars().next().is_none_or(char::is_whitespace);
        if at_boundary {
            let candidate = &s[..end];
            first.get_or_insert(end);
            if exists(Path::new(candidate)) {
                return Ok((candidate.to_string(), s[end..].to_string()));
            }
        }
        from = end;
    }
    match first {
        // a bare `msiexec.exe` has no folder and is resolved later
        Some(end) => Ok((s[..end].to_string(), s[end..].to_string())),
        None => {
            // `MsiExec /X{…}` without an extension
            let mut it = s.splitn(2, char::is_whitespace);
            let head = it.next().unwrap_or_default();
            if head.eq_ignore_ascii_case("msiexec") {
                return Ok((head.to_string(), it.next().unwrap_or_default().to_string()));
            }
            Err(CommandError::NotProgram)
        }
    }
}

fn msiexec(rest: &str, system_dir: &Path) -> Result<Command, CommandError> {
    let args = split_args(rest);
    let code = match args.as_slice() {
        [one] => one.as_str(),
        _ => return Err(CommandError::OddInstaller),
    };
    let lower = code.to_ascii_lowercase();
    let guid = lower
        .strip_prefix("/x")
        .or_else(|| lower.strip_prefix("/i"))
        .ok_or(CommandError::OddInstaller)?;
    if !is_guid(guid) {
        return Err(CommandError::OddInstaller);
    }
    Ok(Command {
        program: system_dir.join("msiexec.exe"),
        args: vec![format!("/X{}", guid.to_ascii_uppercase())],
    })
}

fn is_guid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 38 || b[0] != b'{' || b[37] != b'}' {
        return false;
    }
    s[1..37].char_indices().all(|(i, c)| match i {
        8 | 13 | 18 | 23 => c == '-',
        _ => c.is_ascii_hexdigit(),
    })
}

/// Splits arguments the way Windows programs read their command line (double quotes
/// group, backslashes before a quote escape it).
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut slashes = 0usize;
    for c in s.chars() {
        match c {
            '\\' => {
                slashes += 1;
                started = true;
            }
            '"' => {
                cur.extend(std::iter::repeat_n('\\', slashes / 2));
                if slashes % 2 == 1 {
                    cur.push('"');
                } else {
                    quoted = !quoted;
                }
                slashes = 0;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                cur.extend(std::iter::repeat_n('\\', slashes));
                slashes = 0;
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.extend(std::iter::repeat_n('\\', slashes));
                slashes = 0;
                cur.push(c);
                started = true;
            }
        }
    }
    cur.extend(std::iter::repeat_n('\\', slashes));
    if started {
        out.push(cur);
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    const SYS: &str = "C:\\Windows\\System32";

    fn with(files: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |p: &Path| {
            files
                .iter()
                .any(|f| Path::new(f).as_os_str().eq_ignore_ascii_case(p.as_os_str()))
        }
    }

    fn run(raw: &str, files: &'static [&'static str]) -> Result<Command, CommandError> {
        parse(raw, Path::new(SYS), &with(files))
    }

    #[test]
    fn launcher_commands_keep_their_link_as_one_argument() {
        let c = run(
            "\"C:\\Launchers\\Store\\store.exe\" \"store://apps/ns:item:App?action=uninstall\"",
            &["C:\\Launchers\\Store\\store.exe"],
        )
        .unwrap();
        assert_eq!(c.program, PathBuf::from("C:\\Launchers\\Store\\store.exe"));
        assert_eq!(c.args, ["store://apps/ns:item:App?action=uninstall"]);
        let c = run(
            "\"D:\\Client\\client.exe\" --uninstall-product=alpha --uninstall-patchline=live",
            &["D:\\Client\\client.exe"],
        )
        .unwrap();
        assert_eq!(
            c.args,
            ["--uninstall-product=alpha", "--uninstall-patchline=live"]
        );
        assert_eq!(
            c.display(),
            "D:\\Client\\client.exe --uninstall-product=alpha --uninstall-patchline=live"
        );
    }

    #[test]
    fn unquoted_programs_with_spaces_are_found_by_existence() {
        let c = run(
            "C:\\Program Files\\Some Studio\\Tool Kit.exe Helper\\remove.exe /x",
            &["C:\\Program Files\\Some Studio\\Tool Kit.exe Helper\\remove.exe"],
        )
        .unwrap();
        assert_eq!(c.args, ["/x"]);
        let c = run(
            "C:\\Program Files\\Some Studio\\remove.exe",
            &["C:\\Program Files\\Some Studio\\remove.exe"],
        )
        .unwrap();
        assert!(c.args.is_empty());
        assert!(matches!(
            run("C:\\Program Files\\Gone\\remove.exe /x", &[]),
            Err(CommandError::Missing(_))
        ));
    }

    #[test]
    fn windows_installer_becomes_a_plain_uninstall() {
        for raw in [
            "MsiExec.exe /I{12345678-ABCD-1234-ABCD-1234567890AB}",
            "msiexec /x{12345678-abcd-1234-abcd-1234567890ab}",
            "\"C:\\Windows\\System32\\msiexec.exe\" /X{12345678-ABCD-1234-ABCD-1234567890AB}",
        ] {
            let c = run(raw, &[]).unwrap();
            assert_eq!(c.program, Path::new(SYS).join("msiexec.exe"), "{raw}");
            assert_eq!(
                c.args,
                ["/X{12345678-ABCD-1234-ABCD-1234567890AB}"],
                "{raw}"
            );
        }
        for odd in [
            "MsiExec.exe /I{12345678-ABCD-1234-ABCD-1234567890AB} TRANSFORMS=x",
            "MsiExec.exe /qn",
            "MsiExec.exe /X{not-a-guid}",
        ] {
            assert_eq!(run(odd, &[]), Err(CommandError::OddInstaller), "{odd}");
        }
    }

    #[test]
    fn shells_scripts_and_remote_programs_are_refused() {
        let files: &[&str] = &[
            "C:\\Windows\\System32\\cmd.exe",
            "C:\\Windows\\System32\\rundll32.exe",
            "C:\\Games\\x\\uninstall.bat",
        ];
        assert!(matches!(
            parse(
                "C:\\Windows\\System32\\cmd.exe /c rd /s /q C:\\Games",
                Path::new(SYS),
                &with(&[])
            ),
            Err(CommandError::Refused(_))
        ));
        assert!(matches!(
            parse(
                "\"C:\\Windows\\System32\\rundll32.exe\" x.dll,Remove",
                Path::new(SYS),
                &|p| files.iter().any(|f| Path::new(f) == p)
            ),
            Err(CommandError::Refused(_))
        ));
        assert_eq!(
            run("\"C:\\Games\\x\\uninstall.bat\"", &[]),
            Err(CommandError::NotProgram)
        );
        assert_eq!(
            run("\"\\\\server\\share\\remove.exe\"", &[]),
            Err(CommandError::NotLocal)
        );
        assert_eq!(run("   ", &[]), Err(CommandError::Empty));
        assert_eq!(run("uninstall now", &[]), Err(CommandError::NotProgram));
    }

    #[test]
    fn arguments_split_and_quote_back() {
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("  a   b "), ["a", "b"]);
        assert_eq!(split_args("\"\" x"), ["", "x"]);
        assert_eq!(split_args("\"C:\\A B\\\" x"), ["C:\\A B\" x"]);
        assert_eq!(split_args("\"C:\\A B\\\\\" x"), ["C:\\A B\\", "x"]);
        assert_eq!(split_args("a\\\\b"), ["a\\\\b"]);
        for arg in ["plain", "", "C:\\A B\\", "say \"hi\""] {
            assert_eq!(split_args(&quote_arg(arg)), [arg], "{arg}");
        }
    }
}
