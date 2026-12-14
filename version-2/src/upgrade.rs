//! Updating Launched itself, as Launched 1 does: check (on start when the setting is on, or
//! from Settings), download and verify in the background, install when Launched closes or
//! straight away with "Restart to update".

use crate::Shared;
use serde::Serialize;
use std::sync::{Arc, Mutex};

/// Where to get the installer when this copy cannot replace itself.
pub const RELEASES: &str = "https://github.com/404twillCODE/Launched/releases/latest";

#[derive(Default)]
pub struct State {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    checking: bool,
    downloading: bool,
    progress: Option<(u64, u64)>,
    release: Option<self_update::Release>,
    ready: Option<self_update::StagedUpdate>,
    message: Option<String>,
    /// The helper was started; nothing more to do on exit.
    started: bool,
}

/// What Settings shows about updates.
#[derive(Serialize, Clone)]
pub struct View {
    version: String,
    checking: bool,
    downloading: bool,
    progress: Option<(u64, u64)>,
    /// The newer version found, if any.
    available: Option<String>,
    page: Option<String>,
    ready: bool,
    message: Option<String>,
    /// False in a folder Launched cannot write to: the installer is offered instead.
    can_self_update: bool,
    portable: bool,
}

pub fn view(shared: &Shared) -> View {
    let install = self_update::layout::Install::current().ok();
    let s = shared
        .upgrade
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    View {
        version: env!("CARGO_PKG_VERSION").into(),
        checking: s.checking,
        downloading: s.downloading,
        progress: s.progress,
        available: s.release.as_ref().map(|r| r.version.to_string()),
        page: s.release.as_ref().map(|r| r.page.clone()),
        ready: s.ready.is_some(),
        message: s.message.clone(),
        can_self_update: install.as_ref().is_some_and(|i| i.can_self_update()),
        portable: install.is_some_and(|i| i.portable),
    }
}

fn changed(shared: &Shared) {
    shared.emit("app_update", view(shared));
}

/// Looks for a newer release; when there is one and this copy can update itself, it is
/// downloaded in the background and installs when Launched closes.
pub fn check(shared: &Arc<Shared>) {
    {
        let mut s = shared
            .upgrade
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if s.checking || s.downloading || s.ready.is_some() {
            return;
        }
        s.checking = true;
        s.message = Some("Checking…".into());
    }
    changed(shared);
    let shared = Arc::clone(shared);
    std::thread::spawn(move || {
        let found = self_update::check(env!("CARGO_PKG_VERSION"));
        let can = self_update::layout::Install::current().is_ok_and(|i| i.can_self_update());
        let download = {
            let mut s = shared
                .upgrade
                .inner
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            s.checking = false;
            match found {
                Ok(Some(release)) => {
                    let download = can.then(|| release.clone());
                    s.message = Some(if can {
                        format!("Launched {} is downloading…", release.version)
                    } else {
                        format!(
                            "Launched {} is out. This copy is in a folder it cannot change, so get it with the installer.",
                            release.version
                        )
                    });
                    s.downloading = can;
                    s.release = Some(release);
                    download
                }
                Ok(None) => {
                    s.release = None;
                    s.message = Some(format!(
                        "You are up to date (v{}).",
                        env!("CARGO_PKG_VERSION")
                    ));
                    None
                }
                Err(e) => {
                    s.message = Some(format!("Could not check for updates: {e}"));
                    None
                }
            }
        };
        changed(&shared);
        let Some(release) = download else { return };
        let progress_shared = Arc::clone(&shared);
        let last = Mutex::new(0u64);
        let staged = self_update::download(&release, &shared.paths.root, move |got, total| {
            // a progress note every few hundred kilobytes is plenty
            let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
            if got.saturating_sub(*l) < 256 * 1024 && got < total {
                return;
            }
            *l = got;
            if let Ok(mut s) = progress_shared.upgrade.inner.lock() {
                s.progress = Some((got, total));
            }
            changed(&progress_shared);
        });
        {
            let mut s = shared
                .upgrade
                .inner
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            s.downloading = false;
            s.progress = None;
            match staged {
                Ok(staged) => {
                    s.ready = Some(staged);
                    s.message = Some(
                        "Update downloaded and verified. It installs when you close Launched."
                            .into(),
                    );
                }
                Err(e) => s.message = Some(format!("Update download failed: {e}")),
            }
        }
        changed(&shared);
    });
}

/// Starts the helper and closes Launched so the update goes in now.
pub fn restart(shared: &Shared) -> Result<(), String> {
    if !crate::play::running(shared).is_empty() {
        return Err("Close running games before restarting to update.".into());
    }
    let mut s = shared
        .upgrade
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let staged = s.ready.as_ref().ok_or("No update is ready yet.")?;
    self_update::start(staged, true)?;
    s.started = true;
    drop(s);
    if let Some(app) = shared.app.get() {
        app.exit(0);
    }
    Ok(())
}

/// As Launched closes: a downloaded update installs quietly; the next start is the new version.
pub fn on_exit(shared: &Shared) {
    let wanted = shared
        .store()
        .map(|s| crate::prefs::flag(&s, "auto_install_updates", true))
        .unwrap_or(true);
    if !wanted {
        return;
    }
    let s = shared
        .upgrade
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !s.started {
        if let Some(staged) = &s.ready {
            let _ = self_update::start(staged, false);
        }
    }
}

/// Clears staging folders left by earlier updates.
pub fn tidy(shared: &Shared) {
    let _ = self_update::cleanup(&shared.paths.root);
}
