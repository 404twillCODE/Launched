//! The Microsoft Edge WebView2 Runtime, which Launched 2 needs to show its window.
//!
//! Windows 11 includes it and most Windows 10 PCs have it, but a Launched 1 user updated
//! in place might not. Without it Launched 2 would close without a word, so check first
//! and explain how to install it.

/// Microsoft's download for the Evergreen bootstrapper (a small installer).
pub const DOWNLOAD_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

/// The runtime's client id in the EdgeUpdate registry keys, as Microsoft documents it.
const CLIENT_KEY: &str =
    r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

/// When set, WebView2 runs from this folder instead of an installed runtime.
const FIXED_RUNTIME_ENV: &str = "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER";

/// A registry `pv` value that names a real install. Microsoft treats empty and
/// `0.0.0.0` as not installed.
pub fn is_installed_version(pv: &str) -> bool {
    let pv = pv.trim();
    !pv.is_empty()
        && pv != "0.0.0.0"
        && pv
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The installed runtime version, from the per-machine or per-user registration.
pub fn runtime_version() -> Option<String> {
    if std::env::var_os(FIXED_RUNTIME_ENV).is_some_and(|v| !v.is_empty()) {
        return Some("fixed".into());
    }
    crate::win::webview2_registry_versions(CLIENT_KEY)
        .into_iter()
        .find(|v| is_installed_version(v))
}

/// True when the runtime is installed. Otherwise explains what is missing, offers to
/// open Microsoft's download, and returns false: the app should then exit.
pub fn ensure_runtime() -> bool {
    if runtime_version().is_some() {
        return true;
    }
    let open = crate::win::ok_cancel_box(
        "Launched needs WebView2",
        "Launched needs the Microsoft Edge WebView2 Runtime, which is not installed on this PC.\n\n\
         Select OK to download it from Microsoft. Run the file you get, then open Launched again.\n\n\
         Your library and settings are kept.",
    );
    if open {
        crate::win::open_url(DOWNLOAD_URL);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_versions_are_read_like_microsoft_says() {
        assert!(is_installed_version("131.0.2903.112"));
        assert!(is_installed_version(" 120.0.1 "));
        assert!(!is_installed_version(""));
        assert!(!is_installed_version("0.0.0.0"));
        assert!(!is_installed_version("1..2"));
        assert!(!is_installed_version("abc"));
    }

    #[test]
    fn reading_the_registry_never_fails() {
        // Not asserted: a build machine may lack the runtime. Windows 11 has it.
        if let Some(v) = runtime_version() {
            assert!(v == "fixed" || is_installed_version(&v), "{v}");
        }
    }
}
