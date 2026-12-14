//! Playtime and last-played history from game launchers, for Launched.
//!
//! - [`sync()`] reads what Steam, the Epic Games launcher, the Xbox app and GOG Galaxy have
//!   saved on this PC for the signed-in account. Only history caches are opened, never
//!   passwords, login files or cookies, and launcher databases are read from a private copy.
//! - [`import`] reads totals the user exported or wrote down, as JSON or CSV.
//! - [`match_library`] ties records to library games by provider id, then by unique title.
//! - [`merge`] folds them into stored rows, one per game, platform and origin, without ever
//!   adding the same hours twice; [`summarize`] builds the per-game view with each source
//!   shown separately and Launched's own recorded time kept apart.
//! - [`open_target`] gives the shell target for "Open launcher" so the user signs in there.
//!
//! Nothing here starts a launcher, a game or a network request, and nothing is written:
//! the host stores [`SourceRow`]s in its own database.

pub mod epic;
pub mod gog;
pub mod import;
pub mod ledger;
pub mod matching;
pub mod model;
pub mod platform;
pub mod source;
pub mod steam;
pub mod sync;
pub mod time;
pub mod title;
pub mod vdf;
pub mod xbox;

pub use import::ImportError;
pub use ledger::{merge, summarize, GameHistory, LastPlayedFrom, SourceRow, SourceView};
pub use matching::{match_library, LibraryGame, MatchReport, Matched, MatchedBy};
pub use model::{Observation, Origin};
pub use platform::Platform;
pub use source::ReadError;
pub use sync::{
    open_target, sign_in_hint, sync, sync_at, LauncherResult, Locations, Status, SyncResult,
};
