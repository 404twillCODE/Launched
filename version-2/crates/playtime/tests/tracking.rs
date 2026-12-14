//! Real process tracking, using harmless copies of Windows' own `ping.exe` and `cmd.exe`
//! placed in temporary folders that stand in for game installs.
#![cfg(windows)]

use playtime::engine::{EndCause, Event, Record, Timing};
use playtime::tracker::{Config, Tracker, WatchGame};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn fast(journal: Option<PathBuf>) -> Config {
    Config {
        idle_poll: Duration::from_millis(200),
        active_poll: Duration::from_millis(200),
        launch_poll: Duration::from_millis(100),
        timing: Timing {
            grace_ms: 1_500,
            launch_window_ms: 20_000,
            suspend_gap_secs: 60,
        },
        checkpoint_every: Duration::from_millis(200),
        journal,
    }
}

fn system_exe(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&root).join("System32").join(name)
}

/// A fake install folder holding a copy of a system tool under a new name.
fn install(dir: &Path, tool: &str, as_name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let exe = dir.join(as_name);
    std::fs::copy(system_exe(tool), &exe).unwrap();
    exe
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn quiet(cmd: &mut Command) -> Child {
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Waits for the first event matching `want`, collecting everything seen on the way.
fn wait_for(
    rx: &Receiver<Event>,
    secs: u64,
    seen: &mut Vec<Event>,
    want: impl Fn(&Event) -> bool,
) -> Option<Event> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Ok(e) = rx.recv_timeout(left) {
            seen.push(e);
            if want(&e) {
                return Some(e);
            }
        }
    }
    None
}

fn ended(e: &Event) -> Option<Record> {
    match e {
        Event::Ended(r) => Some(*r),
        _ => None,
    }
}

#[test]
fn a_game_run_from_its_folder_is_one_session() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Example Game");
    let exe = install(&dir, "PING.EXE", "example.exe");
    // slow snapshots: the end must still come from the exit itself, not the next poll
    let config = Config {
        active_poll: Duration::from_secs(4),
        ..fast(None)
    };
    let (tracker, rx) = Tracker::start(
        config,
        vec![WatchGame {
            game_id: 1,
            dirs: vec![dir.clone()],
            exes: vec![],
        }],
    )
    .unwrap();
    let before = now();
    let mut child = quiet(Command::new(&exe).args(["-n", "4", "127.0.0.1"]));
    let mut log = Vec::new();
    let started = wait_for(&rx, 10, &mut log, |e| matches!(e, Event::Started { .. }));
    assert!(
        matches!(
            started,
            Some(Event::Started {
                game_id: 1,
                launched: false,
                ..
            })
        ),
        "{log:?}"
    );
    assert_eq!(tracker.running(), vec![1]);
    let _ = child.wait();
    let exited_at = now();
    let end = wait_for(&rx, 20, &mut log, |e| ended(e).is_some()).and_then(|e| ended(&e));
    let r = end.unwrap_or_else(|| panic!("no session ended: {log:?}"));
    assert_eq!(r.game_id, 1);
    assert_eq!(r.cause, EndCause::Exited);
    assert!(
        (r.ended_at - exited_at).abs() <= 1,
        "{r:?} exited {exited_at}"
    );
    assert!(
        r.started_at >= before - 1 && r.started_at <= before + 2,
        "{r:?}"
    );
    // ping -n 4 runs about 3 seconds
    assert!((2..=8).contains(&r.secs()), "{r:?}");
    assert!(tracker.running().is_empty());
    tracker.stop();
}

#[test]
fn launcher_handing_over_to_the_game_is_one_session() {
    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("Example Game");
    let launcher = install(&game_dir, "cmd.exe", "launcher.exe");
    let stub = install(&game_dir, "PING.EXE", "updater.exe");
    let game = install(&game_dir.join("bin"), "PING.EXE", "example-game.exe");
    // an outside launcher (like a store app) that is not part of the game
    let store = install(&tmp.path().join("Store"), "cmd.exe", "store.exe");

    let (tracker, rx) = Tracker::start(
        fast(None),
        vec![WatchGame {
            game_id: 7,
            dirs: vec![game_dir.clone()],
            exes: vec![],
        }],
    )
    .unwrap();
    tracker.launched(7);
    // the store waits a moment, then starts the game's own launcher, which runs an
    // updater, starts the real game and exits
    let script = format!(
        "ping -n 2 127.0.0.1 >nul & \"{}\" /c \"\"{}\" -n 2 127.0.0.1 >nul & start \"\" /b \"{}\" -n 4 127.0.0.1 >nul\"",
        launcher.display(),
        stub.display(),
        game.display()
    );
    // cmd parses its own command line, so pass it unescaped
    let mut child = quiet(Command::new(&store).arg("/c").raw_arg(&script));
    let mut log = Vec::new();
    let end = wait_for(&rx, 40, &mut log, |e| ended(e).is_some()).and_then(|e| ended(&e));
    let _ = child.kill();
    let _ = child.wait();
    let r = end.unwrap_or_else(|| panic!("no session ended: {log:?}"));
    let starts: Vec<&Event> = log
        .iter()
        .filter(|e| matches!(e, Event::Started { .. }))
        .collect();
    assert_eq!(starts.len(), 1, "{log:?}");
    assert!(
        matches!(
            starts[0],
            Event::Started {
                game_id: 7,
                launched: true,
                ..
            }
        ),
        "{log:?}"
    );
    assert_eq!(r.game_id, 7);
    // updater about 1 s, then the game about 3 s
    assert!((3..=10).contains(&r.secs()), "{r:?}");
    tracker.stop();
}

#[test]
fn closing_launched_mid_session_resumes_from_the_journal() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Example Game");
    let exe = install(&dir, "PING.EXE", "example.exe");
    let journal = tmp.path().join("open-sessions.txt");
    let games = vec![WatchGame {
        game_id: 3,
        dirs: vec![dir.clone()],
        exes: vec![],
    }];
    let mut child = quiet(Command::new(&exe).args(["-n", "7", "127.0.0.1"]));

    let (first, rx) = Tracker::start(fast(Some(journal.clone())), games.clone()).unwrap();
    let mut log = Vec::new();
    let Some(Event::Started { at: started, .. }) =
        wait_for(&rx, 10, &mut log, |e| matches!(e, Event::Started { .. }))
    else {
        panic!("not started: {log:?}");
    };
    std::thread::sleep(Duration::from_millis(500));
    first.stop(); // Launched closes; the game keeps running
    assert!(rx.try_recv().is_err(), "nothing ends when Launched closes");
    assert!(journal.is_file());

    let (second, rx) = Tracker::start(fast(Some(journal.clone())), games).unwrap();
    let mut log = Vec::new();
    let resumed = wait_for(&rx, 5, &mut log, |e| matches!(e, Event::Started { .. }));
    assert_eq!(
        resumed,
        Some(Event::Started {
            game_id: 3,
            at: started,
            launched: false,
            resumed: true
        }),
        "{log:?}"
    );
    let end = wait_for(&rx, 20, &mut log, |e| ended(e).is_some()).and_then(|e| ended(&e));
    let _ = child.kill();
    let _ = child.wait();
    let r = end.unwrap_or_else(|| panic!("no session ended: {log:?}"));
    assert_eq!(r.started_at, started);
    assert_eq!(r.cause, EndCause::Exited);
    assert!((4..=10).contains(&r.secs()), "{r:?}");
    second.stop();
    assert!(!journal.exists(), "nothing open, so no journal");
}

#[test]
fn a_session_left_open_by_a_crash_is_closed_at_the_last_checkpoint() {
    let tmp = tempfile::tempdir().unwrap();
    let journal = tmp.path().join("open-sessions.txt");
    // as if Launched crashed while a game ran, and the game is long gone
    std::fs::write(
        &journal,
        "playtime-journal 1\ngame 9 1700000000 1700001800 5000 4:1699999999000\n",
    )
    .unwrap();
    let (tracker, rx) = Tracker::start(fast(Some(journal.clone())), vec![]).unwrap();
    let mut log = Vec::new();
    let r = wait_for(&rx, 5, &mut log, |e| ended(e).is_some()).and_then(|e| ended(&e));
    assert_eq!(
        r,
        Some(Record {
            game_id: 9,
            started_at: 1_700_000_000,
            ended_at: 1_700_001_800,
            cause: EndCause::Recovered
        })
    );
    tracker.stop();
    assert!(!journal.exists());
}
