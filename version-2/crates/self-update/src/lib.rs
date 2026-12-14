//! In-app updates for Launched 2, built on the same release format as Launched 1.
//!
//! Launched 1 is already installed on people's PCs and its updater cannot change, so the
//! release format is fixed by it. Launched 1 moves itself to Launched 2 when a Launched 2
//! release (`v1.9.x`, then `v2.x.y`) becomes the repository's latest release. That release must have:
//!
//! - a tag `v<major>.<minor>.<patch>` with no pre-release part, on a release that is
//!   neither a draft nor a pre-release, and that GitHub reports as `releases/latest`;
//! - an asset `launched-<version>-x64.exe`: the whole program in one file, starting with
//!   `MZ`, no larger than [`MAX_DOWNLOAD`];
//! - an asset `SHA256SUMS.txt` with lines `<64 hex digits>  <file name>`;
//! - download addresses under `https://github.com/404twillCODE/Launched/releases/download/<tag>/`.
//!
//! The update itself: the running app downloads and checks the executable, copies itself
//! into the staging folder as a helper, starts the helper with `--apply-update <plan>`
//! and exits. The helper waits for the app to close, renames `launched.exe` to a backup,
//! moves the new file into its place and starts it again. Installed and portable copies
//! update the same way, because only the executable is replaced.
//!
//! What the app must do:
//!
//! 1. First thing in `main`, before anything else:
//!    `if let Some(code) = self_update::run_helper_if_requested() { std::process::exit(code) }`
//! 2. Before starting Tauri: `if !self_update::webview2::ensure_runtime() { return }`.
//! 3. To update: [`check`] with the app's own version, then [`download`], then [`start`],
//!    then exit the app straight away.
//! 4. Now and then, [`cleanup`] with the same data folder given to [`download`].

mod apply;
mod feed;
pub mod layout;
mod stage;
mod verify;
pub mod webview2;
mod win;

pub use apply::{
    apply_update, cleanup, run_helper_if_requested, start, APPLY_FLAG, NO_RESTART_FLAG,
};
pub use feed::{
    check, check_feed, executable_asset, parse_release, Feed, Release, CHECKSUMS, MAX_DOWNLOAD,
    REPOSITORY,
};
pub use stage::{download, download_for, StagedUpdate, UPDATES_DIR};
pub use verify::{checksum_for, verify_file};
