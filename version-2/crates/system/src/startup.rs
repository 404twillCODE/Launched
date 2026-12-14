//! "Start with Windows": a value under the current user's `Run` key. No administrator rights
//! are needed and only this Windows account is affected.
//!
//! Launched 2 replaces Launched 1 in place, so it uses the same value name ([`VALUE_NAME`]).
//! At start the app only refreshes an entry that already points into its own folder.

use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_SZ,
};

/// The per-user key Windows reads at sign-in.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value Launched writes under [`RUN_KEY`]: the same one Launched 1 used, because
/// Launched 2 replaces it in place.
pub const VALUE_NAME: &str = "Launched";
/// Names older versions used, cleared when the entry is set or removed.
pub const OLD_VALUE_NAMES: &[&str] = &["Stowaway", "Launched 2"];

/// One startup entry: a value under a key in `HKEY_CURRENT_USER`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Startup {
    subkey: String,
    value: String,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

/// An open registry key, closed when dropped.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle came from RegCreateKeyExW/RegOpenKeyExW and is closed once.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

impl Startup {
    /// Launched 2's real entry: `HKCU\…\Run`, value [`VALUE_NAME`].
    pub fn current_user() -> Startup {
        Startup::at(RUN_KEY, VALUE_NAME)
    }

    /// An entry at any key under `HKEY_CURRENT_USER` (tests use a throwaway key).
    pub fn at(subkey: &str, value: &str) -> Startup {
        Startup {
            subkey: subkey.to_string(),
            value: value.to_string(),
        }
    }

    /// The command Windows runs: the quoted program, plus `--minimized` when asked.
    pub fn command_line(exe: &Path, minimized: bool) -> String {
        let mut v = format!("\"{}\"", exe.display());
        if minimized {
            v.push(' ');
            v.push_str(crate::args::MINIMIZED);
        }
        v
    }

    /// The command currently registered, if any.
    pub fn read(&self) -> io::Result<Option<String>> {
        let sub = wide(&self.subkey);
        let name = wide(&self.value);
        let mut bytes: u32 = 0;
        // SAFETY: NUL-terminated strings; a null buffer asks only for the size.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut bytes,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(code)?;
        // the value can change between the two calls; allow a little room
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2) + 8];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: the buffer is `bytes` long and owned for the call.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(code)?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Ok(Some(String::from_utf16_lossy(&buf[..len])))
    }

    /// Registers `exe` to start at sign-in (replacing any earlier command).
    pub fn enable(&self, exe: &Path, minimized: bool) -> io::Result<()> {
        let sub = wide(&self.subkey);
        let name = wide(&self.value);
        let data = wide(&Startup::command_line(exe, minimized));
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: NUL-terminated strings, default security; the key is closed by `Key`.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        })?;
        let key = Key(key);
        // SAFETY: `data` is a NUL-terminated UTF-16 string and its byte length is passed.
        check(unsafe {
            RegSetValueExW(
                key.0,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        })
    }

    /// Removes the entry. Not being registered is not an error.
    pub fn disable(&self) -> io::Result<()> {
        let sub = wide(&self.subkey);
        let name = wide(&self.value);
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: NUL-terminated key name; the key is closed by `Key`.
        let code = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                0,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                &mut key,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        check(code)?;
        let key = Key(key);
        // SAFETY: an open key and a NUL-terminated value name.
        let code = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        check(code)
    }

    /// Makes the entry match the settings: call after "Start with Windows" or "Start
    /// minimised" changes, and once at start so a moved program is followed.
    pub fn apply(&self, enabled: bool, exe: &Path, minimized: bool) -> io::Result<()> {
        if !enabled {
            return self.disable();
        }
        let wanted = Startup::command_line(exe, minimized);
        if self.read()?.as_deref() == Some(wanted.as_str()) {
            return Ok(());
        }
        self.enable(exe, minimized)
    }

    /// Whether an entry exists and starts this very program.
    pub fn is_enabled_for(&self, exe: &Path) -> io::Result<bool> {
        Ok(self
            .read()?
            .is_some_and(|cmd| same_path(&program_of(&cmd), &exe.to_string_lossy())))
    }
}

/// The program part of a command line (quoted or not).
fn program_of(cmd: &str) -> String {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"') {
        rest.split('"').next().unwrap_or_default().to_string()
    } else {
        cmd.split(' ').next().unwrap_or_default().to_string()
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::System::Registry::{RegDeleteKeyW, RegDeleteTreeW};

    const TEST_ROOT: &str = r"Software\LaunchedSystemTests";

    /// A throwaway key under `HKCU\Software\LaunchedSystemTests`, deleted afterwards.
    struct TestKey(String);

    impl TestKey {
        fn new() -> TestKey {
            static N: AtomicUsize = AtomicUsize::new(0);
            let n = N.fetch_add(1, Ordering::SeqCst);
            TestKey(format!(r"{TEST_ROOT}\{}-{n}\Run", std::process::id()))
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let parent = self.0.trim_end_matches(r"\Run").to_string();
            let p = wide(&parent);
            let root = wide(TEST_ROOT);
            // SAFETY: NUL-terminated key names under HKCU that only these tests create.
            unsafe {
                RegDeleteTreeW(HKEY_CURRENT_USER, p.as_ptr());
                RegDeleteKeyW(HKEY_CURRENT_USER, p.as_ptr());
                // only succeeds once no other test is using the root
                RegDeleteKeyW(HKEY_CURRENT_USER, root.as_ptr());
            }
        }
    }

    #[test]
    fn real_entry_points_at_the_run_key() {
        let s = Startup::current_user();
        assert_eq!(s.subkey, RUN_KEY);
        assert_eq!(s.value, VALUE_NAME);
    }

    #[test]
    fn command_line_quotes_the_program() {
        let exe = Path::new(r"C:\Program Files\Launched\launched.exe");
        assert_eq!(
            Startup::command_line(exe, false),
            r#""C:\Program Files\Launched\launched.exe""#
        );
        assert_eq!(
            Startup::command_line(exe, true),
            r#""C:\Program Files\Launched\launched.exe" --minimized"#
        );
        assert_eq!(
            program_of(&Startup::command_line(exe, true)),
            r"C:\Program Files\Launched\launched.exe"
        );
    }

    #[test]
    fn enable_read_disable_round_trip() {
        let key = TestKey::new();
        let s = Startup::at(&key.0, VALUE_NAME);
        let exe = Path::new(r"C:\Games Tools\Launched\launched.exe");
        assert_eq!(s.read().unwrap(), None);
        assert!(!s.is_enabled_for(exe).unwrap());
        // removing what is not there is fine
        s.disable().unwrap();

        s.enable(exe, true).unwrap();
        assert_eq!(
            s.read().unwrap().as_deref(),
            Some(r#""C:\Games Tools\Launched\launched.exe" --minimized"#)
        );
        assert!(s.is_enabled_for(exe).unwrap());
        assert!(s
            .is_enabled_for(Path::new(r"c:/games tools/launched/LAUNCHED.EXE"))
            .unwrap());
        assert!(!s
            .is_enabled_for(Path::new(r"C:\Other\launched.exe"))
            .unwrap());

        // apply rewrites only what changed
        s.apply(true, exe, false).unwrap();
        assert_eq!(
            s.read().unwrap().as_deref(),
            Some(r#""C:\Games Tools\Launched\launched.exe""#)
        );
        s.apply(false, exe, false).unwrap();
        assert_eq!(s.read().unwrap(), None);
    }

    #[test]
    fn other_values_under_the_key_are_left_alone() {
        let key = TestKey::new();
        let mine = Startup::at(&key.0, VALUE_NAME);
        let other = Startup::at(&key.0, "Another Program");
        let exe = Path::new(r"C:\L\launched.exe");
        other
            .enable(Path::new(r"C:\Old\launched.exe"), false)
            .unwrap();
        mine.enable(exe, false).unwrap();
        mine.disable().unwrap();
        assert_eq!(mine.read().unwrap(), None);
        assert_eq!(
            other.read().unwrap().as_deref(),
            Some(r#""C:\Old\launched.exe""#)
        );
    }

    #[test]
    fn long_paths_survive() {
        let key = TestKey::new();
        let s = Startup::at(&key.0, VALUE_NAME);
        let long = format!(r"C:\{}\launched.exe", "a".repeat(400));
        s.enable(Path::new(&long), true).unwrap();
        assert_eq!(s.read().unwrap(), Some(format!("\"{long}\" --minimized")));
    }
}
