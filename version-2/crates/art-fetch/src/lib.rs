//! Artwork (cover, background, logo) and details (description, developer, publisher,
//! release date, genres) for a game library, written into a cache folder as they arrive.
//!
//! Sources, in the order they are tried for each game:
//!
//! 1. Steam's own image cache on this PC (offline, no request).
//! 2. The Epic Games Launcher's and Xbox app's catalogue caches on this PC (details are
//!    read offline; their images are downloaded from Epic's and Microsoft's CDNs).
//! 3. Public catalogues, by the ids the game already has: Steam store (by app id, or by
//!    exact title when a game has none), Microsoft Store (store id or package family
//!    name), GOG's game database (GOG id or Epic app name).
//! 4. SteamGridDB, only with the user's own key, only for what is still missing.
//! 5. The program's own icon, kept as a separate `Icon` slot. For a program the user added,
//!    or one found outside any launcher, that still has no cover, a cover and backdrop are
//!    drawn from the icon and replaced by real art if any is found later.
//!
//! Nothing is invented: a title must match exactly (edition words aside) and uniquely,
//! every image is checked to be a complete JPEG/PNG/WebP of the right shape for its slot,
//! and a game with no confident match simply has no artwork.
//!
//! Low-resolution covers (such as Steam's 300 x 450 local capsules) are kept so the tile
//! is not blank, marked `low_res`, and replaced when a better one is found then or on a
//! later run.
//!
//! Every host contacted is listed in [`ALLOWED_HOSTS`]; anything else is refused before
//! a connection is made.

mod cache;
mod catalogs;
mod exeicon;
mod found;
mod http;
mod image_check;
mod launchers;
mod model;
mod pipeline;
mod poster;
mod steam_local;
mod steam_store;
mod text;

pub use cache::{cache_size, clear_cache, forget, game_dir, load_record, ArtEntry, Record};
pub use http::{
    Cancel, HttpTransport, Response, Transport, TransportError, ALLOWED_HOSTS, MAX_IMAGE, MAX_JSON,
};
pub use model::{
    ArtFile, Config, Details, Event, Game, Location, Outcome, Platform, Slot, Source, Summary,
};
pub use pipeline::run;
pub use steam_local::steam_root;
pub use text::normalize_title;

use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread::JoinHandle;

/// A run on its own low-priority thread. Events arrive on [`Job::events`]; the last one is
/// [`Event::Finished`]. Dropping the job cancels it without waiting.
pub struct Job {
    cancel: Cancel,
    events: Receiver<Event>,
    thread: Option<JoinHandle<Summary>>,
}

impl Job {
    /// Starts a run with the real network client.
    pub fn start(config: Config, games: Vec<Game>) -> std::io::Result<Job> {
        let transport = Arc::new(HttpTransport::new(&config.user_agent));
        Job::start_with(config, games, transport)
    }

    /// Starts a run with any transport (a test fixture, a proxy-aware client).
    pub fn start_with(
        config: Config,
        games: Vec<Game>,
        transport: Arc<dyn Transport>,
    ) -> std::io::Result<Job> {
        let cancel = Cancel::new();
        let (tx, events) = mpsc::channel();
        let stop = cancel.clone();
        let thread = std::thread::Builder::new()
            .name("art-fetch".into())
            .spawn(move || {
                lower_priority();
                run(&config, &games, transport.as_ref(), &stop, &mut |e| {
                    let _ = tx.send(e);
                })
            })?;
        Ok(Job {
            cancel,
            events,
            thread: Some(thread),
        })
    }

    pub fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    /// Stops at the next request or file. Already written files and records stay.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// A handle that can cancel the job from elsewhere.
    pub fn canceller(&self) -> Cancel {
        self.cancel.clone()
    }

    /// Waits for the run to end and returns its summary.
    pub fn wait(mut self) -> Option<Summary> {
        self.thread.take()?.join().ok()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.cancel.cancel();
        }
    }
}

/// Background mode: lower CPU and disk priority, so the interface never waits on us.
fn lower_priority() {
    #[cfg(windows)]
    // SAFETY: changes only the calling thread's own scheduling priority.
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}
