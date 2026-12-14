//! "Play together": friends join a group by code, tick games, and get one shared random pick.
//! The server only relays; matching and the pick are pure functions of what it relays, so
//! every player's app arrives at the same answer.

mod client;
#[cfg(feature = "tauri")]
pub mod commands;
pub mod matching;
pub mod pick;
pub mod protocol;

pub use client::{clean_code, Action, Client, Mode, View};
pub use matching::LocalGame;
#[cfg(feature = "tauri")]
pub use matching::{store_ids, StoreIds};

/// Where groups are hosted: the one setting that turns Play together on. While it is empty
/// the app shows nothing of the feature. Set it to the deployed `wss://` address (see
/// `server/README.md`), or to `ws://127.0.0.1:8787` to try it against `wrangler dev`.
pub const SERVER: &str = "wss://launched-together.404twillcode.workers.dev";
