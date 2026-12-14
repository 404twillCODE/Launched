//! Optional Discord Rich Presence: shows "Playing <game>" on the user's Discord profile.
//!
//! Talks to the Discord desktop app over its local pipe (`\\.\pipe\discord-ipc-0` … `-9`);
//! nothing goes over the network from Launched. It needs the application id of a Discord
//! application (made once in the Discord developer portal; its name is what Discord shows
//! as the activity). When Discord is not running nothing happens; while a game is on show,
//! Discord is tried again every [`Config::retry`], and the presence is sent again every
//! [`Config::refresh`], so a Discord started or restarted mid-game picks it up.
//!
//! [`Presence`] runs on its own thread; its methods never block the caller.

use serde_json::{json, Value};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Discord's pipes, numbered 0 to 9.
pub const DEFAULT_PIPE_PREFIX: &str = r"\\.\pipe\discord-ipc-";

pub const OP_HANDSHAKE: u32 = 0;
pub const OP_FRAME: u32 = 1;
pub const OP_CLOSE: u32 = 2;
pub const OP_PING: u32 = 3;
pub const OP_PONG: u32 = 4;
/// Frames bigger than this are refused.
pub const MAX_FRAME: usize = 64 * 1024;
const MAX_TEXT: usize = 128;

/// One frame: operation and length (little-endian `u32`s), then JSON.
pub fn encode(op: u32, payload: &Value) -> Vec<u8> {
    let body = payload.to_string();
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body.as_bytes());
    out
}

pub fn write_frame(w: &mut impl Write, op: u32, payload: &Value) -> io::Result<()> {
    w.write_all(&encode(op, payload))?;
    w.flush()
}

pub fn read_frame(r: &mut impl Read) -> io::Result<(u32, Value)> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head)?;
    let op = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too big"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let value =
        serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok((op, value))
}

/// What is shown on the profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    /// First line: the game's title.
    pub details: String,
    /// Second line, if any.
    pub state: Option<String>,
    /// When play started (Unix seconds); Discord shows the time elapsed.
    pub started_at: Option<i64>,
    /// An image key uploaded to the Discord application, or an https image address.
    pub large_image: Option<String>,
    pub large_text: Option<String>,
}

impl Activity {
    pub fn playing(title: &str, started_at: i64) -> Activity {
        Activity {
            details: title.to_string(),
            state: None,
            started_at: Some(started_at),
            large_image: None,
            large_text: None,
        }
    }
}

/// Discord wants 2 to 128 characters per text field.
fn text(s: &str) -> Option<String> {
    let t: String = s
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect();
    let t = t.trim().to_string();
    match t.chars().count() {
        0 => None,
        1 => Some(format!("{t} ")),
        _ => Some(t),
    }
}

/// The `SET_ACTIVITY` command; `None` clears the presence.
pub fn activity_payload(pid: u32, nonce: u64, activity: Option<&Activity>) -> Value {
    let activity = activity.map(|a| {
        let mut o = serde_json::Map::new();
        if let Some(d) = text(&a.details) {
            o.insert("details".into(), d.into());
        }
        if let Some(s) = a.state.as_deref().and_then(text) {
            o.insert("state".into(), s.into());
        }
        if let Some(t) = a.started_at.filter(|t| *t > 0) {
            // Discord's timestamps are in milliseconds
            o.insert("timestamps".into(), json!({ "start": t * 1000 }));
        }
        let mut assets = serde_json::Map::new();
        if let Some(i) = a.large_image.as_deref().and_then(text) {
            assets.insert("large_image".into(), i.into());
        }
        if let Some(i) = a.large_text.as_deref().and_then(text) {
            assets.insert("large_text".into(), i.into());
        }
        if !assets.is_empty() {
            o.insert("assets".into(), Value::Object(assets));
        }
        Value::Object(o)
    });
    json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": pid, "activity": activity },
        "nonce": nonce.to_string(),
    })
}

/// How to reach Discord.
#[derive(Debug, Clone)]
pub struct Config {
    /// The Discord application id (a number, as text).
    pub client_id: String,
    /// The pipe name without its number.
    pub pipe_prefix: String,
    /// How many numbered pipes to try.
    pub pipes: u32,
    /// How long to wait before trying again when Discord is not there.
    pub retry: Duration,
    /// How often an activity on show is sent again (Discord allows about one update every
    /// few seconds; this stays far below that).
    pub refresh: Duration,
}

impl Config {
    pub fn new(client_id: &str) -> Config {
        Config {
            client_id: client_id.trim().to_string(),
            pipe_prefix: DEFAULT_PIPE_PREFIX.to_string(),
            pipes: 10,
            retry: Duration::from_secs(15),
            refresh: Duration::from_secs(60),
        }
    }
}

/// Whether a client id looks like a Discord application id.
pub fn valid_client_id(id: &str) -> bool {
    let id = id.trim();
    (15..=22).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

enum Msg {
    Set(Option<Activity>),
    Stop,
}

/// The presence, kept up to date on a thread of its own. Dropping it clears the presence.
pub struct Presence {
    tx: Sender<Msg>,
    connected: Arc<AtomicBool>,
}

impl Presence {
    pub fn start(config: Config) -> Presence {
        let (tx, rx) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&connected);
        let _ = std::thread::Builder::new()
            .name("discord-presence".into())
            .spawn(move || worker(config, rx, flag));
        Presence { tx, connected }
    }

    /// Shows this activity (replacing the last one), or clears it with `None`.
    pub fn set(&self, activity: Option<Activity>) {
        let _ = self.tx.send(Msg::Set(activity));
    }

    /// "Playing <title>", counting from `started_at` (Unix seconds).
    pub fn playing(&self, title: &str, started_at: i64) {
        self.set(Some(Activity::playing(title, started_at)));
    }

    pub fn clear(&self) {
        self.set(None);
    }

    /// Whether Discord was reached the last time anything was sent.
    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
    }
}

/// Opens the first Discord pipe that answers and completes the handshake.
fn connect(cfg: &Config) -> io::Result<File> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "Discord is not running");
    for i in 0..cfg.pipes {
        let path = format!("{}{i}", cfg.pipe_prefix);
        let mut pipe = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(p) => p,
            Err(e) => {
                last = e;
                continue;
            }
        };
        let hello = write_frame(
            &mut pipe,
            OP_HANDSHAKE,
            &json!({ "v": 1, "client_id": cfg.client_id }),
        )
        .and_then(|()| read_frame(&mut pipe));
        match hello {
            Ok((op, reply))
                if op == OP_FRAME && reply.get("evt").and_then(Value::as_str) == Some("READY") =>
            {
                return Ok(pipe)
            }
            Ok((_, reply)) => {
                last = io::Error::other(format!("Discord refused the connection: {reply}"))
            }
            // a pipe that broke mid-handshake: try the next one
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Sends one `SET_ACTIVITY` and reads Discord's answer.
fn send(pipe: &mut File, nonce: u64, activity: Option<&Activity>) -> io::Result<()> {
    write_frame(
        pipe,
        OP_FRAME,
        &activity_payload(std::process::id(), nonce, activity),
    )?;
    loop {
        let (op, reply) = read_frame(pipe)?;
        match op {
            OP_PING => write_frame(pipe, OP_PONG, &reply)?,
            OP_CLOSE => return Err(io::Error::other("Discord closed the connection")),
            _ => {
                if reply.get("nonce").and_then(Value::as_str) == Some(nonce.to_string().as_str()) {
                    // an "ERROR" answer (for example a bad image key) is not worth a retry
                    return Ok(());
                }
            }
        }
    }
}

fn worker(cfg: Config, rx: mpsc::Receiver<Msg>, connected: Arc<AtomicBool>) {
    let mut desired: Option<Activity> = None;
    let mut dirty = false;
    let mut pipe: Option<File> = None;
    let mut nonce: u64 = 0;
    let mut stop = false;
    let mut sent_at = Instant::now();
    while !stop {
        let first = if dirty {
            rx.recv_timeout(cfg.retry)
        } else if desired.is_some() {
            // something is on show: check now and then that Discord still has it (Discord
            // may have been restarted)
            rx.recv_timeout(cfg.refresh.saturating_sub(sent_at.elapsed()))
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let mut msgs = Vec::new();
        match first {
            Ok(m) => msgs.push(m),
            Err(RecvTimeoutError::Disconnected) => stop = true,
            Err(RecvTimeoutError::Timeout) => {
                if desired.is_some() {
                    dirty = true;
                }
            }
        }
        // only the latest change matters
        msgs.extend(rx.try_iter());
        for m in msgs {
            match m {
                Msg::Set(a) => {
                    desired = a;
                    dirty = true;
                }
                Msg::Stop => stop = true,
            }
        }
        if stop {
            break;
        }
        if !dirty {
            continue;
        }
        if pipe.is_none() && desired.is_none() {
            // nothing on show and nothing to show
            dirty = false;
            continue;
        }
        // one fresh connection is tried if the old one has gone stale
        for _ in 0..2 {
            if pipe.is_none() {
                pipe = connect(&cfg).ok();
            }
            let Some(p) = pipe.as_mut() else { break };
            nonce += 1;
            match send(p, nonce, desired.as_ref()) {
                Ok(()) => {
                    dirty = false;
                    sent_at = Instant::now();
                    break;
                }
                Err(_) => pipe = None,
            }
        }
        connected.store(pipe.is_some(), Ordering::SeqCst);
    }
    if let Some(mut p) = pipe {
        nonce += 1;
        let _ = send(&mut p, nonce, None);
        let _ = write_frame(&mut p, OP_CLOSE, &json!({}));
    }
    connected.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let v = json!({"cmd": "X", "n": 1});
        let bytes = encode(OP_FRAME, &v);
        assert_eq!(&bytes[0..4], &1u32.to_le_bytes());
        assert_eq!(
            u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize,
            bytes.len() - 8
        );
        let (op, back) = read_frame(&mut bytes.as_slice()).unwrap();
        assert_eq!((op, back), (OP_FRAME, v));
    }

    #[test]
    fn oversized_or_broken_frames_are_refused() {
        let mut big = Vec::new();
        big.extend_from_slice(&1u32.to_le_bytes());
        big.extend_from_slice(&((MAX_FRAME + 1) as u32).to_le_bytes());
        assert!(read_frame(&mut big.as_slice()).is_err());
        let mut short = encode(OP_FRAME, &json!({"a": 1}));
        short.truncate(10);
        assert!(read_frame(&mut short.as_slice()).is_err());
    }

    #[test]
    fn payload_shape() {
        let a = Activity {
            state: Some("x".into()),
            large_image: Some("logo".into()),
            ..Activity::playing("  Hades\n", 1_700_000_000)
        };
        let p = activity_payload(42, 7, Some(&a));
        assert_eq!(p["cmd"], "SET_ACTIVITY");
        assert_eq!(p["nonce"], "7");
        assert_eq!(p["args"]["pid"], 42);
        let act = &p["args"]["activity"];
        assert_eq!(act["details"], "Hades");
        // one-character text is padded to Discord's minimum of two
        assert_eq!(act["state"], "x ");
        assert_eq!(act["timestamps"]["start"], 1_700_000_000_000i64);
        assert_eq!(act["assets"]["large_image"], "logo");
        let cleared = activity_payload(42, 8, None);
        assert!(cleared["args"]["activity"].is_null());
    }

    #[test]
    fn client_ids() {
        assert!(valid_client_id("1234567890123456789"));
        assert!(!valid_client_id("abc"));
        assert!(!valid_client_id(""));
        assert!(!valid_client_id("12345"));
    }

    #[test]
    fn nothing_running_is_quiet() {
        let mut cfg = Config::new("1234567890123456789");
        cfg.pipe_prefix = format!(
            r"\\.\pipe\launched-system-test-absent-{}-",
            std::process::id()
        );
        cfg.retry = Duration::from_millis(20);
        let p = Presence::start(cfg);
        p.playing("Hades", 1_700_000_000);
        std::thread::sleep(Duration::from_millis(100));
        assert!(!p.connected());
        p.clear();
        drop(p);
    }

    /// A stand-in for the Discord app on a test-only pipe name.
    #[cfg(windows)]
    mod fake_server {
        use super::*;
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::Foundation::{
            GetLastError, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
        };
        use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows_sys::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
        };

        /// Creates the pipe now (so the client can find it) and returns a function that waits
        /// for the client and hands back the connected end.
        fn listen(name: &str) -> impl FnOnce() -> File + Send {
            let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            // SAFETY: a NUL-terminated name and default security; the handle is owned by File.
            let h = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    // room for a second instance, as when Discord is restarted
                    2,
                    65536,
                    65536,
                    0,
                    std::ptr::null(),
                )
            };
            assert_ne!(h, INVALID_HANDLE_VALUE, "could not create the test pipe");
            let raw = h as usize;
            move || {
                let h = raw as windows_sys::Win32::Foundation::HANDLE;
                // SAFETY: a pipe handle created above, waited on synchronously.
                let ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
                // SAFETY: reads this thread's last error right after the call.
                assert!(ok != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED);
                // SAFETY: the handle is valid and from here on owned by the File only.
                unsafe { File::from_raw_handle(h as _) }
            }
        }

        /// Answers the handshake and one command, reporting what it saw; then, like Discord
        /// quitting, closes the pipe when `stay` is false or keeps answering until closed.
        fn serve(mut pipe: File, seen: mpsc::Sender<(u32, Value)>, stay: bool) {
            let (op, hello) = read_frame(&mut pipe).unwrap();
            seen.send((op, hello)).unwrap();
            write_frame(
                &mut pipe,
                OP_FRAME,
                &json!({"cmd": "DISPATCH", "evt": "READY", "data": {}}),
            )
            .unwrap();
            while let Ok((op, msg)) = read_frame(&mut pipe) {
                let _ = seen.send((op, msg.clone()));
                if op == OP_CLOSE {
                    break;
                }
                write_frame(
                    &mut pipe,
                    OP_FRAME,
                    &json!({"cmd": "SET_ACTIVITY", "nonce": msg["nonce"], "data": {}}),
                )
                .unwrap();
                if !stay {
                    break;
                }
            }
        }

        #[test]
        fn picks_up_a_restarted_discord() {
            let prefix = format!(r"\\.\pipe\launched-system-test-r-{}-", std::process::id());
            let name = format!("{prefix}0");
            let first = listen(&name);
            let (seen_tx, seen_rx) = mpsc::channel::<(u32, Value)>();
            let tx1 = seen_tx.clone();
            let s1 = std::thread::spawn(move || serve(first(), tx1, false));

            let mut cfg = Config::new("1234567890123456789");
            cfg.pipe_prefix = prefix;
            cfg.retry = Duration::from_millis(50);
            cfg.refresh = Duration::from_millis(200);
            let presence = Presence::start(cfg);
            presence.playing("Celeste", 1_700_000_000);

            let wait = Duration::from_secs(10);
            assert_eq!(seen_rx.recv_timeout(wait).unwrap().0, OP_HANDSHAKE);
            assert_eq!(
                seen_rx.recv_timeout(wait).unwrap().1["args"]["activity"]["details"],
                "Celeste"
            );
            s1.join().unwrap();

            // "Discord" is back; the game is still on show and nothing new was asked for
            let second = listen(&name);
            let s2 = std::thread::spawn(move || serve(second(), seen_tx, true));
            assert_eq!(seen_rx.recv_timeout(wait).unwrap().0, OP_HANDSHAKE);
            assert_eq!(
                seen_rx.recv_timeout(wait).unwrap().1["args"]["activity"]["details"],
                "Celeste"
            );
            drop(presence);
            s2.join().unwrap();
        }

        #[test]
        fn talks_to_a_discord_like_pipe() {
            let prefix = format!(r"\\.\pipe\launched-system-test-{}-", std::process::id());
            let accept = listen(&format!("{prefix}0"));
            let (seen_tx, seen_rx) = mpsc::channel::<(u32, Value)>();
            let server = std::thread::spawn(move || {
                let mut pipe = accept();
                // handshake
                let (op, hello) = read_frame(&mut pipe).unwrap();
                seen_tx.send((op, hello)).unwrap();
                write_frame(
                    &mut pipe,
                    OP_FRAME,
                    &json!({"cmd": "DISPATCH", "evt": "READY", "data": {}}),
                )
                .unwrap();
                // answer every command until the client says goodbye
                while let Ok((op, msg)) = read_frame(&mut pipe) {
                    seen_tx.send((op, msg.clone())).unwrap();
                    if op == OP_CLOSE {
                        break;
                    }
                    write_frame(
                        &mut pipe,
                        OP_FRAME,
                        &json!({"cmd": "SET_ACTIVITY", "nonce": msg["nonce"], "data": {}}),
                    )
                    .unwrap();
                }
            });

            let mut cfg = Config::new("1234567890123456789");
            cfg.pipe_prefix = prefix;
            cfg.retry = Duration::from_millis(50);
            let presence = Presence::start(cfg);
            presence.playing("Hades", 1_700_000_000);

            let wait = Duration::from_secs(10);
            let (op, hello) = seen_rx.recv_timeout(wait).unwrap();
            assert_eq!(op, OP_HANDSHAKE);
            assert_eq!(hello["client_id"], "1234567890123456789");
            assert_eq!(hello["v"], 1);
            let (op, set) = seen_rx.recv_timeout(wait).unwrap();
            assert_eq!(op, OP_FRAME);
            assert_eq!(set["cmd"], "SET_ACTIVITY");
            assert_eq!(set["args"]["activity"]["details"], "Hades");
            assert_eq!(set["args"]["pid"], std::process::id());

            presence.clear();
            let (_, cleared) = seen_rx.recv_timeout(wait).unwrap();
            assert!(cleared["args"]["activity"].is_null());
            assert!(presence.connected());

            // dropping clears once more and closes
            drop(presence);
            let (_, last) = seen_rx.recv_timeout(wait).unwrap();
            assert!(last["args"]["activity"].is_null());
            let (op, _) = seen_rx.recv_timeout(wait).unwrap();
            assert_eq!(op, OP_CLOSE);
            server.join().unwrap();
        }
    }
}
