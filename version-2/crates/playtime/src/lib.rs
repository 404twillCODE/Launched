//! Play sessions for Launched: tracking when games run and a weekly recap.
//!
//! - [`tracker`] (Windows) watches processes started from each game's install folders and
//!   reports sessions, built on the pure state machine in [`engine`].
//! - [`journal`] keeps open sessions on disk so closing Launched mid-game loses nothing.
//! - [`recap`] builds "Your week" from dated sessions only.
//!
//! The crate stores nothing itself: the host keeps sessions in its own database and hands
//! them back in as [`Session`]s.

pub mod engine;
pub mod journal;
pub mod model;
pub mod recap;
#[cfg(windows)]
pub mod tracker;

pub use engine::{EndCause, Event, Record};
pub use model::{Game, Session, MIN_SESSION_SECS};
pub use recap::{recap, Highlight, Recap};
