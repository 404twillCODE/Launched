//! Windows process watching.
//!
//! Cost: while no game runs, the worker thread sleeps in `WaitForMultipleObjects` and
//! wakes every `idle_poll` (20 s by default) to take one Toolhelp process snapshot
//! (about 4 ms of CPU with 300 processes, so roughly 0.02% of one core).
//! Image paths are looked up only for process ids it has not seen before, so an idle
//! check is a single system call plus a handful of opens. While a game runs, its process
//! handles are part of the wait, so an exit is noticed immediately; the snapshot repeats
//! every `active_poll` to catch processes a launcher hands over to.

use crate::engine::{Clock, Engine, Event, ProcId, Seen, Timing};
use crate::journal;
use std::collections::{HashMap, HashSet};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};

/// Where a game lives on disk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchGame {
    pub game_id: i64,
    /// Install folders. Any process whose executable lies inside one belongs to the game.
    pub dirs: Vec<PathBuf>,
    /// Executables outside those folders that also belong to it.
    pub exes: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub idle_poll: Duration,
    pub active_poll: Duration,
    /// Poll interval while waiting for a game the host just started.
    pub launch_poll: Duration,
    pub timing: Timing,
    /// How often to rewrite the journal while a game runs.
    pub checkpoint_every: Duration,
    /// Open-session journal. Without one, sessions still open when tracking stops are
    /// ended there and then.
    pub journal: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            idle_poll: Duration::from_secs(20),
            active_poll: Duration::from_secs(10),
            launch_poll: Duration::from_secs(2),
            timing: Timing::default(),
            checkpoint_every: Duration::from_secs(60),
            journal: None,
        }
    }
}

enum Cmd {
    Games(Vec<WatchGame>),
    Launched(i64),
    Stop,
}

struct WakeEvent(HANDLE);
// SAFETY: an event handle may be signalled from any thread.
unsafe impl Send for WakeEvent {}
unsafe impl Sync for WakeEvent {}
impl Drop for WakeEvent {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Runs process watching on its own thread. Dropping it stops the thread.
pub struct Tracker {
    cmds: Sender<Cmd>,
    wake: Arc<WakeEvent>,
    running: Arc<Mutex<Vec<i64>>>,
    thread: Option<JoinHandle<()>>,
}

impl Tracker {
    /// Starts watching. Sessions left open in the journal are resumed or closed first;
    /// their events come through the receiver like any other.
    pub fn start(
        config: Config,
        games: Vec<WatchGame>,
    ) -> std::io::Result<(Tracker, Receiver<Event>)> {
        // SAFETY: an unnamed auto-reset event with default security.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let wake = Arc::new(WakeEvent(event));
        let (cmds, rx) = channel();
        let (etx, erx) = channel();
        let running = Arc::new(Mutex::new(Vec::new()));
        let worker = Worker {
            config,
            matcher: Matcher::new(&games),
            cache: HashMap::new(),
            engine: Engine::default(),
            events: etx,
            running: running.clone(),
            wake: wake.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("playtime-tracker".into())
            .spawn(move || worker.run(rx))?;
        Ok((
            Tracker {
                cmds,
                wake,
                running,
                thread: Some(thread),
            },
            erx,
        ))
    }

    fn send(&self, c: Cmd) {
        let _ = self.cmds.send(c);
        // SAFETY: the event handle stays open while `self.wake` exists.
        unsafe { SetEvent(self.wake.0) };
    }

    /// Replaces the list of games to watch.
    pub fn set_games(&self, games: Vec<WatchGame>) {
        self.send(Cmd::Games(games));
    }

    /// Tells the tracker the host just started this game, so it polls quickly for it and
    /// reports a timeout if nothing appears.
    pub fn launched(&self, game_id: i64) {
        self.send(Cmd::Launched(game_id));
    }

    /// Games running right now.
    pub fn running(&self) -> Vec<i64> {
        self.running.lock().map(|r| r.clone()).unwrap_or_default()
    }

    /// Stops watching. With a journal, open sessions are left there to resume next time;
    /// without one they are ended now.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Some(t) = self.thread.take() {
            self.send(Cmd::Stop);
            let _ = t.join();
        }
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Lower-case, backslashes, no `\\?\` prefix, no trailing separator.
pub fn path_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    s.trim_end_matches('\\').to_lowercase()
}

/// Folders too broad to stand for a single game.
fn broad_folder(key: &str) -> bool {
    let parts: Vec<&str> = key.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return true;
    }
    let last = *parts.last().unwrap_or(&"");
    if matches!(last, "steamapps" | "common" | "windowsapps") {
        return true;
    }
    parts.len() == 2
        && matches!(
            parts[1],
            "windows"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "users"
                | "games"
                | "steamlibrary"
                | "xboxgames"
                | "epic games"
                | "gog games"
        )
}

/// Helpers that live in game folders but are not the game: crash reporters and
/// redistributable installers. They must not keep a session open.
fn helper(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "unitycrashhandler64.exe",
        "unitycrashhandler32.exe",
        "crashreportclient.exe",
        "crashpad_handler.exe",
        "dxsetup.exe",
        "oalinst.exe",
    ];
    const PREFIX: &[&str] = &[
        "vc_redist",
        "vcredist",
        "ue4prereqsetup",
        "ueprereqsetup",
        "dotnetfx",
    ];
    EXACT.contains(&name) || PREFIX.iter().any(|p| name.starts_with(p))
}

struct Matcher {
    /// Longest folder first, so nested installs resolve to the inner game.
    dirs: Vec<(String, i64)>,
    exes: HashMap<String, i64>,
}

impl Matcher {
    fn new(games: &[WatchGame]) -> Matcher {
        let mut dirs = Vec::new();
        let mut exes = HashMap::new();
        for g in games {
            for d in &g.dirs {
                let key = path_key(d);
                if !broad_folder(&key) {
                    dirs.push((key, g.game_id));
                }
            }
            for e in &g.exes {
                exes.insert(path_key(e), g.game_id);
            }
        }
        dirs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.1.cmp(&b.1)));
        Matcher { dirs, exes }
    }

    fn game_for(&self, exe_key: &str) -> Option<i64> {
        let name = exe_key.rsplit('\\').next().unwrap_or(exe_key);
        if helper(name) {
            return None;
        }
        if let Some(g) = self.exes.get(exe_key) {
            return Some(*g);
        }
        self.dirs
            .iter()
            .find(|(d, _)| {
                exe_key.len() > d.len()
                    && exe_key.starts_with(d.as_str())
                    && exe_key.as_bytes()[d.len()] == b'\\'
            })
            .map(|(_, g)| *g)
    }

    fn is_empty(&self) -> bool {
        self.dirs.is_empty() && self.exes.is_empty()
    }
}

struct Proc {
    name: String,
    /// Full image path key; `None` when Windows would not say (protected processes).
    key: Option<String>,
    created_ms: i64,
    game: Option<i64>,
    handle: Option<OwnedHandle>,
    exited: bool,
}

struct Worker {
    config: Config,
    matcher: Matcher,
    cache: HashMap<u32, Proc>,
    engine: Engine,
    events: Sender<Event>,
    running: Arc<Mutex<Vec<i64>>>,
    wake: Arc<WakeEvent>,
}

fn filetime_ms(ft: FILETIME) -> i64 {
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    (ticks as i64 - 116_444_736_000_000_000) / 10_000
}

/// Creation and exit times (Unix milliseconds) of an open process.
fn process_times(h: HANDLE) -> Option<(i64, i64)> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut c, mut e, mut k, mut u) = (zero, zero, zero, zero);
    // SAFETY: valid handle and four writable FILETIMEs.
    let ok = unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) } != 0;
    ok.then(|| (filetime_ms(c), filetime_ms(e)))
}

fn signalled(h: &OwnedHandle) -> bool {
    // SAFETY: a live process handle opened with SYNCHRONIZE.
    unsafe { WaitForSingleObject(h.as_raw_handle(), 0) == WAIT_OBJECT_0 }
}

fn image_path(h: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: the buffer holds `len` UTF-16 units.
    let ok =
        unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

fn open_process(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: plain query access; a null result means no access.
    let h = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    // SAFETY: a fresh handle we own from here on.
    (!h.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(h) })
}

/// Process ids and executable names currently running.
fn snapshot() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    // SAFETY: snapshot handle checked and closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return out;
    }
    // SAFETY: zeroed plain-data struct with its size set as the API requires.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: valid snapshot and entry.
    let mut more = unsafe { Process32FirstW(snap, &mut entry) } != 0;
    while more {
        let n = entry
            .szExeFile
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(entry.szExeFile.len());
        out.push((
            entry.th32ProcessID,
            String::from_utf16_lossy(&entry.szExeFile[..n]).to_lowercase(),
        ));
        // SAFETY: as above.
        more = unsafe { Process32NextW(snap, &mut entry) } != 0;
    }
    // SAFETY: closes the snapshot handle once.
    unsafe { CloseHandle(snap) };
    out
}

/// Wall time and awake time now.
pub fn now_clock() -> Clock {
    let wall = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut unbiased = 0u64;
    // SAFETY: writes one u64.
    unsafe {
        windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime(&mut unbiased)
    };
    Clock {
        wall,
        awake_ms: unbiased / 10_000,
    }
}

/// When the PC last woke from sleep or hibernation (Unix seconds), if it has since boot.
pub fn last_wake_wall(clock: Clock) -> Option<i64> {
    use windows_sys::Win32::System::Power::{CallNtPowerInformation, LastWakeTime};
    use windows_sys::Win32::System::WindowsProgramming::QueryInterruptTime;
    let mut wake = 0u64;
    // SAFETY: LastWakeTime writes one u64 into the buffer given.
    let status = unsafe {
        CallNtPowerInformation(
            LastWakeTime,
            std::ptr::null(),
            0,
            (&mut wake as *mut u64).cast(),
            std::mem::size_of::<u64>() as u32,
        )
    };
    if status != 0 || wake == 0 {
        return None;
    }
    let mut now = 0u64;
    // SAFETY: writes one u64.
    unsafe { QueryInterruptTime(&mut now) };
    // both are interrupt time (100 ns units, sleep included)
    (now >= wake).then(|| clock.wall - ((now - wake) / 10_000_000) as i64)
}

/// Whether this exact process (id and creation time) is still running.
pub fn process_alive(p: &ProcId) -> bool {
    open_process(p.pid).is_some_and(|h| {
        !signalled(&h)
            && process_times(h.as_raw_handle())
                .is_some_and(|(c, _)| (c - p.created_ms).abs() < 1000)
    })
}

impl Worker {
    fn emit(&self, events: Vec<Event>) {
        for e in events {
            let _ = self.events.send(e);
        }
        if let Ok(mut r) = self.running.lock() {
            *r = self.engine.running();
        }
    }

    fn checkpoint(&self) {
        if let Some(path) = &self.config.journal {
            let _ = journal::write(path, &self.engine.open_sessions());
        }
    }

    fn inspect(&self, pid: u32, name: String) -> Proc {
        let mut p = Proc {
            name,
            key: None,
            created_ms: 0,
            game: None,
            handle: None,
            exited: false,
        };
        if self.matcher.is_empty() {
            // nothing to match yet; look it up once games arrive
            return p;
        }
        let Some(h) = open_process(pid) else {
            return p;
        };
        p.key = image_path(h.as_raw_handle()).map(|s| path_key(Path::new(&s)));
        p.created_ms = process_times(h.as_raw_handle()).map_or(0, |t| t.0);
        p.game = p.key.as_deref().and_then(|k| self.matcher.game_for(k));
        if p.game.is_some() {
            p.exited = signalled(&h);
            p.handle = Some(h);
        }
        p
    }

    fn rematch(&mut self) {
        let old = std::mem::take(&mut self.cache);
        for (pid, p) in old {
            if p.exited {
                self.cache.insert(pid, p);
                continue;
            }
            let fresh = self.inspect(pid, p.name);
            self.cache.insert(pid, fresh);
        }
    }

    fn scan(&mut self) -> (Vec<Seen>, HashMap<ProcId, i64>) {
        // exit times first: an exited process may already be gone from the snapshot
        let mut exits = HashMap::new();
        for (pid, p) in self.cache.iter_mut() {
            if p.game.is_none() || p.exited {
                continue;
            }
            if let Some(h) = p.handle.as_ref().filter(|h| signalled(h)) {
                if let Some((_, exit_ms)) = process_times(h.as_raw_handle()) {
                    let id = ProcId {
                        pid: *pid,
                        created_ms: p.created_ms,
                    };
                    exits.insert(id, exit_ms.div_euclid(1000));
                }
                p.exited = true;
                p.handle = None;
            }
        }
        let me = std::process::id();
        let mut present = HashSet::new();
        for (pid, name) in snapshot() {
            if pid == me || pid == 0 || pid == 4 {
                continue;
            }
            present.insert(pid);
            let known = self.cache.get(&pid).is_some_and(|p| p.name == name);
            if !known {
                let p = self.inspect(pid, name);
                self.cache.insert(pid, p);
            }
        }
        self.cache.retain(|pid, _| present.contains(pid));
        let seen = self
            .cache
            .iter()
            .filter(|(_, p)| !p.exited)
            .filter_map(|(pid, p)| {
                Some(Seen {
                    game_id: p.game?,
                    proc: ProcId {
                        pid: *pid,
                        created_ms: p.created_ms,
                    },
                })
            })
            .collect();
        (seen, exits)
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        self.engine = Engine::new(self.config.timing);
        let clock = now_clock();
        // a process older than the last wake-up may have slept through part of its life,
        // and without a journal an earlier run may already have recorded it
        let mut floor = last_wake_wall(clock).unwrap_or(0);
        if self.config.journal.is_none() {
            floor = floor.max(clock.wall);
        }
        self.engine.set_not_before(floor);
        if let Some(path) = &self.config.journal {
            let open = journal::read(path).unwrap_or_default();
            if !open.is_empty() {
                let ev = self.engine.restore(open, now_clock(), process_alive);
                self.emit(ev);
                self.checkpoint();
            }
        }
        let mut last_checkpoint = Instant::now();
        loop {
            let mut rematch = false;
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    Cmd::Games(games) => {
                        self.matcher = Matcher::new(&games);
                        rematch = true;
                    }
                    Cmd::Launched(game_id) => self.engine.launched(game_id, now_clock()),
                    Cmd::Stop => {
                        if self.config.journal.is_some() {
                            let (seen, exits) = self.scan();
                            let ev = self.engine.tick(now_clock(), &seen, &exits);
                            self.emit(ev);
                            self.checkpoint();
                        } else {
                            let ev = self.engine.stop();
                            self.emit(ev);
                        }
                        return;
                    }
                }
            }
            if rematch {
                self.rematch();
            }
            let (seen, exits) = self.scan();
            let before = self.engine.running();
            let events = self.engine.tick(now_clock(), &seen, &exits);
            let changed = !events.is_empty() || before != self.engine.running();
            self.emit(events);
            if changed
                || (self.engine.has_active()
                    && last_checkpoint.elapsed() >= self.config.checkpoint_every)
            {
                self.checkpoint();
                last_checkpoint = Instant::now();
            }

            let timeout = if self.engine.has_active() {
                self.config.active_poll
            } else if self.engine.waiting_for_launch() {
                self.config.launch_poll
            } else {
                self.config.idle_poll
            };
            let mut handles: Vec<HANDLE> = vec![self.wake.0];
            handles.extend(
                self.cache
                    .values()
                    .filter_map(|p| p.handle.as_ref())
                    .map(|h| h.as_raw_handle() as HANDLE)
                    .take(63),
            );
            // SAFETY: every handle is open for the duration of the wait.
            unsafe {
                WaitForMultipleObjects(
                    handles.len() as u32,
                    handles.as_ptr(),
                    0,
                    timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32,
                )
            };
        }
    }
}

/// The local time zone's current offset from UTC in seconds (east positive).
pub fn utc_offset_secs() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    // SAFETY: zeroed plain-data struct filled by the call.
    let mut tz: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: valid pointer.
    let which = unsafe { GetTimeZoneInformation(&mut tz) };
    let bias = match which {
        1 => tz.Bias + tz.StandardBias,
        2 => tz.Bias + tz.DaylightBias,
        _ => tz.Bias,
    };
    -i64::from(bias) * 60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_matching() {
        assert_eq!(
            path_key(Path::new(r"\\?\D:/Games/Example/")),
            r"d:\games\example"
        );
        let m = Matcher::new(&[
            WatchGame {
                game_id: 1,
                dirs: vec![r"D:\Games\Example".into()],
                exes: vec![],
            },
            WatchGame {
                game_id: 2,
                dirs: vec![
                    r"D:\Games\Example\Expansion".into(),
                    r"D:\Games".into(),
                    r"E:\".into(),
                ],
                exes: vec![r"C:\Tools\runner.exe".into()],
            },
        ]);
        assert_eq!(m.game_for(r"d:\games\example\bin\game.exe"), Some(1));
        assert_eq!(m.game_for(r"d:\games\example\expansion\x.exe"), Some(2));
        assert_eq!(m.game_for(r"d:\games\example2\game.exe"), None);
        assert_eq!(
            m.game_for(r"d:\games\other\game.exe"),
            None,
            "broad folders are ignored"
        );
        assert_eq!(m.game_for(r"e:\anything.exe"), None);
        assert_eq!(m.game_for(r"c:\tools\runner.exe"), Some(2));
        assert_eq!(
            m.game_for(r"d:\games\example\unitycrashhandler64.exe"),
            None
        );
        assert!(broad_folder(r"d:\steamlibrary\steamapps\common"));
        assert!(!broad_folder(r"d:\steamlibrary\steamapps\common\example"));
    }

    #[test]
    fn clock_and_offset_are_sane() {
        let c = now_clock();
        assert!(c.wall > 1_700_000_000);
        assert!(c.awake_ms > 0);
        assert!(utc_offset_secs().abs() <= 14 * 3600);
    }
}
