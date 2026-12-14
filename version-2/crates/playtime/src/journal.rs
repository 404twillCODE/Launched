//! The open-session journal: a small text file rewritten while a game runs, so a session
//! survives Launched being closed or crashing mid-game.
//!
//! Format (one line per open session, after a version line):
//! `game <id> <started_at> <last_alive> <awake_ms> <pid>:<created_ms>,...`

use crate::engine::{OpenSession, ProcId};
use std::io;
use std::path::Path;

const HEADER: &str = "playtime-journal 1";

pub fn encode(open: &[OpenSession]) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for o in open {
        let procs: Vec<String> = o
            .procs
            .iter()
            .map(|p| format!("{}:{}", p.pid, p.created_ms))
            .collect();
        out.push_str(&format!(
            "game {} {} {} {} {}\n",
            o.game_id,
            o.started_at,
            o.last_alive,
            o.awake_ms,
            procs.join(",")
        ));
    }
    out
}

/// Parses a journal. Damaged lines are skipped; an unknown version yields nothing.
pub fn decode(text: &str) -> Vec<OpenSession> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(HEADER) {
        return Vec::new();
    }
    lines
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            if f.next()? != "game" {
                return None;
            }
            let game_id = f.next()?.parse().ok()?;
            let started_at = f.next()?.parse().ok()?;
            let last_alive = f.next()?.parse().ok()?;
            let awake_ms = f.next()?.parse().ok()?;
            let procs = f
                .next()
                .unwrap_or("")
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|p| {
                    let (pid, created) = p.split_once(':')?;
                    Some(ProcId {
                        pid: pid.parse().ok()?,
                        created_ms: created.parse().ok()?,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            (last_alive >= started_at).then_some(OpenSession {
                game_id,
                started_at,
                last_alive,
                awake_ms,
                procs,
            })
        })
        .collect()
}

/// Reads the journal; a missing file means nothing was open.
pub fn read(path: &Path) -> io::Result<Vec<OpenSession>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(decode(&text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Replaces the journal atomically (write then rename). With nothing open the file is
/// removed.
pub fn write(path: &Path, open: &[OpenSession]) -> io::Result<()> {
    if open.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, encode(open))?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_damage() {
        let open = vec![OpenSession {
            game_id: 4,
            started_at: 100,
            last_alive: 160,
            awake_ms: 99_000,
            procs: vec![
                ProcId {
                    pid: 12,
                    created_ms: 100_250,
                },
                ProcId {
                    pid: 13,
                    created_ms: 101_000,
                },
            ],
        }];
        let text = encode(&open);
        assert_eq!(decode(&text), open);
        assert!(decode("something else\ngame 1 2 3 4 5:6").is_empty());
        let damaged = format!("{text}game x 1 2 3 4:5\ngame 1 50 10 0 1:2\n");
        assert_eq!(decode(&damaged), open);
    }

    #[test]
    fn writes_atomically_and_removes_when_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("open-sessions.txt");
        assert!(read(&path).unwrap().is_empty());
        let open = vec![OpenSession {
            game_id: 1,
            started_at: 1,
            last_alive: 2,
            awake_ms: 3,
            procs: vec![],
        }];
        write(&path, &open).unwrap();
        assert_eq!(read(&path).unwrap(), open);
        write(&path, &[]).unwrap();
        assert!(!path.exists());
    }
}
