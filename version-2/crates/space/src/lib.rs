//! Free up space and uninstall planning for Launched.
//!
//! * [`size`] measures folder sizes off the main thread, at background priority, and can
//!   be cancelled. [`size::needs_measuring`] decides when a stored size is still good.
//! * [`space`] ranks installed games by how much room they take and how long they have
//!   gone unplayed, totals them per drive, and finds games installed twice.
//! * [`uninstall`] decides how a game is uninstalled. Launched never deletes game files:
//!   the result is a [`uninstall::Plan`] naming the uninstaller the game or its launcher
//!   registered with Windows, which the app shows for confirmation and then starts.
//!   This crate never starts anything itself.
//! * [`system`] (Windows only) reads the facts those decisions need: Windows' list of
//!   installed programs, registered link handlers, installed app packages, and free
//!   space per drive. Everything there is read-only.

pub mod command;
pub mod entries;
pub mod paths;
pub mod size;
pub mod space;
#[cfg(windows)]
pub mod system;
pub mod uninstall;
