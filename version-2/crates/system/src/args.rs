//! The command line Launched is started with.
//!
//! `--minimized` is written into the startup entry when "Start minimised to tray" is on.
//! `--launch <id>` starts a game straight away (Launched 1's desktop shortcuts use it, with
//! Launched 1's game id).

use std::ffi::OsStr;

pub const MINIMIZED: &str = "--minimized";
pub const LAUNCH: &str = "--launch";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartArgs {
    /// Started by Windows at sign-in with "Start minimised to tray" on.
    pub minimized: bool,
    /// `--launch <id>`: the game to start (a Launched 1 game id).
    pub launch: Option<i64>,
}

/// Reads the arguments. Pass the whole command line (`std::env::args_os()`); anything
/// unknown is ignored.
pub fn parse<I, S>(args: I) -> StartArgs
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|a| a.as_ref().to_string_lossy().into_owned())
        .collect();
    StartArgs {
        minimized: args.iter().any(|a| a.eq_ignore_ascii_case(MINIMIZED)),
        launch: args
            .iter()
            .position(|a| a.eq_ignore_ascii_case(LAUNCH))
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|id| *id > 0),
    }
}

/// Whether the window should stay hidden in the tray at start. As in Launched 1 this needs
/// the `--minimized` start (sign-in), "Start minimised" and "Close button hides to tray" all
/// on, and a tray icon to come back from.
pub fn start_hidden(
    args: &StartArgs,
    start_minimized: bool,
    close_to_tray: bool,
    tray_present: bool,
) -> bool {
    args.minimized && start_minimized && close_to_tray && tray_present
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_flag() {
        assert!(parse(["launched.exe", "--minimized"]).minimized);
        assert!(parse(["launched.exe", "--MINIMIZED"]).minimized);
        assert!(!parse(["launched.exe"]).minimized);
        assert!(!parse(["launched.exe", "--minimised"]).minimized);
        assert_eq!(parse(["launched.exe", "--launch", "42"]).launch, Some(42));
        assert_eq!(parse(["launched.exe", "--launch"]).launch, None);
        assert_eq!(parse(["launched.exe", "--launch", "x"]).launch, None);
        assert_eq!(parse(["launched.exe", "--launch", "-3"]).launch, None);
    }

    #[test]
    fn hidden_start_needs_every_switch() {
        let min = parse(["x", "--minimized"]);
        assert!(start_hidden(&min, true, true, true));
        assert!(!start_hidden(&min, false, true, true));
        assert!(!start_hidden(&min, true, false, true));
        assert!(!start_hidden(&min, true, true, false));
        assert!(!start_hidden(&StartArgs::default(), true, true, true));
    }
}
