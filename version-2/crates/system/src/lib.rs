//! Windows integration for Launched, kept apart from the app so it can be tested on its own.
//!
//! Nothing here knows about the app: every place it touches (registry key, folders, database
//! file, pipe name) is passed in, and the app decides what to store and when.
//!
//! - [`args`]: the command line Launched is started with (`--minimized`).
//! - [`startup`]: the per-user "start with Windows" entry.
//! - [`tray`]: the tray menu (open, quick launch of recent games, quit) and what the
//!   close button does.
//! - [`window`]: remembering the window's size and position, and putting it back only where
//!   it can still be seen.
//! - [`backup`]: daily database copies, how many to keep, back up now, and restore.
//! - [`transfer`]: the library export file and planning an import from it.
//! - [`discord`]: optional Discord Rich Presence ("Playing …").
//! - `tauri_glue` (feature `tauri`): the tray icon and window placement wired to Tauri.

pub mod args;
pub mod backup;
pub mod discord;
#[cfg(windows)]
pub mod startup;
#[cfg(feature = "tauri")]
pub mod tauri_glue;
pub mod transfer;
pub mod tray;
pub mod window;
