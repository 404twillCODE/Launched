//! Game process tracking. Tracks the actual game processes (by install folder / exe),
//! not the launcher that started them, and records play sessions.

use crossbeam_channel::{unbounded, Receiver, Sender};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunState {
    NotRunning,
    Launching,
    Running,
    Closing,
}

#[derive(Debug, Clone)]
pub struct WatchEntry {
    pub game_id: i64,
    pub install_id: i64,
    /// Lowercase, backslash, no trailing separator.
    pub dir_key: Option<String>,
    pub exe_key: Option<String>,
    pub steam_appid: Option<u32>,
}

pub fn path_key(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

#[derive(Debug)]
pub enum Command {
    SetEntries(Vec<WatchEntry>),
    Launched { game_id: i64, install_id: i64 },
    RequestClose(i64),
    ForceKill(i64),
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum Event {
    State {
        game_id: i64,
        state: RunState,
    },
    LaunchTimedOut {
        game_id: i64,
    },
    SessionEnded {
        game_id: i64,
        install_id: i64,
        started: i64,
        ended: i64,
    },
}

pub struct Tracker {
    tx: Sender<Command>,
    pub events: Receiver<Event>,
    pub any_running: Arc<AtomicBool>,
}

struct Active {
    install_id: i64,
    state: RunState,
    launched_at: Instant,
    first_seen_ts: Option<i64>,
    last_seen_ts: i64,
    pids: Vec<sysinfo::Pid>,
    missing_polls: u32,
}

const LAUNCH_TIMEOUT: Duration = Duration::from_secs(180);

impl Tracker {
    /// `wake` is called whenever an event is queued so the UI can repaint.
    pub fn start(wake: impl Fn() + Send + 'static) -> Tracker {
        let (tx, rx) = unbounded::<Command>();
        let (etx, erx) = unbounded::<Event>();
        let any_running = Arc::new(AtomicBool::new(false));
        let flag = any_running.clone();
        std::thread::Builder::new()
            .name("process-tracker".into())
            .spawn(move || run(rx, etx, flag, wake))
            .expect("spawn tracker");
        Tracker {
            tx,
            events: erx,
            any_running,
        }
    }
    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
}

fn steam_running(appid: u32) -> bool {
    use winreg::enums::*;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(format!("Software\\Valve\\Steam\\Apps\\{appid}"))
        .and_then(|k| k.get_value::<u32, _>("Running"))
        .map(|v| v == 1)
        .unwrap_or(false)
}

fn run(rx: Receiver<Command>, etx: Sender<Event>, any_running: Arc<AtomicBool>, wake: impl Fn()) {
    let mut sys = System::new();
    let mut entries: Vec<WatchEntry> = Vec::new();
    let mut by_dir: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_exe: HashMap<String, Vec<usize>> = HashMap::new();
    let mut active: HashMap<i64, Active> = HashMap::new();
    let me = sysinfo::get_current_pid().ok();
    let emit = |e: Event| {
        let _ = etx.send(e);
        wake();
    };
    let mut next_poll = Instant::now();

    loop {
        let busy = !active.is_empty();
        let wait = next_poll.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(Command::Shutdown) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                return
            }
            Ok(Command::SetEntries(e)) => {
                entries = e;
                by_dir.clear();
                by_exe.clear();
                for (i, en) in entries.iter().enumerate() {
                    if let Some(d) = &en.dir_key {
                        by_dir.entry(d.clone()).or_default().push(i);
                    }
                    if let Some(x) = &en.exe_key {
                        by_exe.entry(x.clone()).or_default().push(i);
                    }
                }
                continue;
            }
            Ok(Command::Launched {
                game_id,
                install_id,
            }) => {
                active.insert(
                    game_id,
                    Active {
                        install_id,
                        state: RunState::Launching,
                        launched_at: Instant::now(),
                        first_seen_ts: None,
                        last_seen_ts: 0,
                        pids: vec![],
                        missing_polls: 0,
                    },
                );
                emit(Event::State {
                    game_id,
                    state: RunState::Launching,
                });
                next_poll = Instant::now() + Duration::from_millis(600);
                continue;
            }
            Ok(Command::RequestClose(g)) => {
                if let Some(a) = active.get_mut(&g) {
                    for pid in &a.pids {
                        // plain taskkill (no /F) asks the window to close gracefully
                        let _ = std::process::Command::new("taskkill")
                            .args(["/PID", &pid.as_u32().to_string()])
                            .output();
                    }
                    if a.state == RunState::Running {
                        a.state = RunState::Closing;
                        emit(Event::State {
                            game_id: g,
                            state: RunState::Closing,
                        });
                    }
                }
                continue;
            }
            Ok(Command::ForceKill(g)) => {
                if let Some(a) = active.get(&g) {
                    for pid in &a.pids {
                        if let Some(p) = sys.process(*pid) {
                            p.kill();
                        }
                    }
                }
                continue;
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
        }

        // ---- poll
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
        );
        let now_ts = chrono::Utc::now().timestamp();
        let mut seen: HashMap<i64, (i64, Vec<sysinfo::Pid>)> = HashMap::new(); // game -> (install, pids)
        if !entries.is_empty() {
            for (pid, p) in sys.processes() {
                if Some(*pid) == me {
                    continue;
                }
                let Some(exe) = p.exe() else { continue };
                let key = path_key(exe);
                let mut hit: Option<&Vec<usize>> = by_exe.get(&key);
                if hit.is_none() {
                    let mut cur = key.as_str();
                    // walk ancestor folders
                    for _ in 0..10 {
                        let Some(i) = cur.rfind('\\') else { break };
                        cur = &cur[..i];
                        if let Some(v) = by_dir.get(cur) {
                            hit = Some(v);
                            break;
                        }
                    }
                }
                if let Some(idxs) = hit {
                    // Prefer the install we launched; otherwise the first match.
                    let pick = idxs
                        .iter()
                        .map(|i| &entries[*i])
                        .find(|e| {
                            active
                                .get(&e.game_id)
                                .is_some_and(|a| a.install_id == e.install_id)
                        })
                        .unwrap_or(&entries[idxs[0]]);
                    let e = seen
                        .entry(pick.game_id)
                        .or_insert((pick.install_id, Vec::new()));
                    e.1.push(*pid);
                }
            }
        }
        // Steam reports "Running" for apps even if the process lives elsewhere.
        let mut steam_seen: HashSet<i64> = HashSet::new();
        for (g, a) in active.iter() {
            if matches!(a.state, RunState::Launching | RunState::Running) && !seen.contains_key(g) {
                if let Some(en) = entries
                    .iter()
                    .find(|e| e.game_id == *g && e.install_id == a.install_id)
                {
                    if en.steam_appid.is_some_and(steam_running) {
                        steam_seen.insert(*g);
                    }
                }
            }
        }

        // processes found for games we weren't tracking => started outside Launched
        for (g, (install, pids)) in &seen {
            let a = active.entry(*g).or_insert_with(|| Active {
                install_id: *install,
                state: RunState::NotRunning,
                launched_at: Instant::now(),
                first_seen_ts: None,
                last_seen_ts: 0,
                pids: vec![],
                missing_polls: 0,
            });
            a.pids = pids.clone();
            a.missing_polls = 0;
            a.last_seen_ts = now_ts;
            if a.first_seen_ts.is_none() {
                a.first_seen_ts = Some(now_ts);
            }
            if a.state != RunState::Running && a.state != RunState::Closing {
                a.state = RunState::Running;
                emit(Event::State {
                    game_id: *g,
                    state: RunState::Running,
                });
            }
        }
        let mut done: Vec<i64> = Vec::new();
        for (g, a) in active.iter_mut() {
            if seen.contains_key(g) {
                continue;
            }
            if steam_seen.contains(g) {
                a.missing_polls = 0;
                a.last_seen_ts = now_ts;
                if a.first_seen_ts.is_none() {
                    a.first_seen_ts = Some(now_ts);
                }
                if a.state == RunState::Launching {
                    a.state = RunState::Running;
                    emit(Event::State {
                        game_id: *g,
                        state: RunState::Running,
                    });
                }
                continue;
            }
            match a.state {
                RunState::Launching => {
                    if a.launched_at.elapsed() > LAUNCH_TIMEOUT {
                        emit(Event::LaunchTimedOut { game_id: *g });
                        done.push(*g);
                    }
                }
                RunState::Running => {
                    a.state = RunState::Closing;
                    a.missing_polls = 1;
                    emit(Event::State {
                        game_id: *g,
                        state: RunState::Closing,
                    });
                }
                RunState::Closing | RunState::NotRunning => {
                    a.missing_polls += 1;
                    if a.missing_polls >= 2 {
                        if let Some(start) = a.first_seen_ts {
                            emit(Event::SessionEnded {
                                game_id: *g,
                                install_id: a.install_id,
                                started: start,
                                ended: a.last_seen_ts.max(start),
                            });
                        }
                        done.push(*g);
                    }
                }
            }
        }
        for g in done {
            active.remove(&g);
            emit(Event::State {
                game_id: g,
                state: RunState::NotRunning,
            });
        }
        any_running.store(
            active.values().any(|a| {
                matches!(
                    a.state,
                    RunState::Running | RunState::Launching | RunState::Closing
                )
            }),
            Ordering::Relaxed,
        );
        // Poll quickly while something is active, lazily when idle.
        let interval = if busy || !active.is_empty() {
            Duration::from_millis(3000)
        } else {
            Duration::from_secs(6)
        };
        next_poll = Instant::now() + interval;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_real_process_lifecycle() {
        let dir = crate::testutil::tmp().unwrap();
        // copy cmd.exe into the "install folder" so the process path lies inside it
        let exe = dir.path().join("fakegame.exe");
        std::fs::copy("C:\\Windows\\System32\\ping.exe", &exe).unwrap();
        let tracker = Tracker::start(|| {});
        tracker.send(Command::SetEntries(vec![WatchEntry {
            game_id: 42,
            install_id: 7,
            dir_key: Some(path_key(dir.path())),
            exe_key: None,
            steam_appid: None,
        }]));
        let mut child = std::process::Command::new(&exe)
            .args(["-n", "6", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        tracker.send(Command::Launched {
            game_id: 42,
            install_id: 7,
        });
        let mut saw_launching = false;
        let mut saw_running = false;
        let mut session = None;
        let deadline = Instant::now() + Duration::from_secs(40);
        while Instant::now() < deadline {
            if let Ok(e) = tracker.events.recv_timeout(Duration::from_millis(500)) {
                match e {
                    Event::State {
                        state: RunState::Launching,
                        ..
                    } => saw_launching = true,
                    Event::State {
                        state: RunState::Running,
                        ..
                    } => saw_running = true,
                    Event::SessionEnded {
                        game_id,
                        started,
                        ended,
                        ..
                    } => {
                        assert_eq!(game_id, 42);
                        session = Some((started, ended));
                        break;
                    }
                    _ => {}
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        tracker.send(Command::Shutdown);
        assert!(
            saw_launching && saw_running,
            "launching={saw_launching} running={saw_running}"
        );
        let (s, e) = session.expect("session recorded");
        assert!(e >= s);
    }

    #[test]
    fn path_keys_normalise() {
        assert_eq!(path_key(Path::new("D:/Games/Hades/")), "d:\\games\\hades");
    }
}
