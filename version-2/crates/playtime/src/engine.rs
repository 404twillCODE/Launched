//! Session tracking as a pure state machine. The Windows tracker feeds it what it sees;
//! tests feed it made-up clocks and processes.
//!
//! Rules:
//! - A game is running while at least one process from its folders is alive.
//! - When the last one goes, the session stays open for a grace period, so a launcher
//!   handing over to the real game (or a game restarting itself) is one session.
//! - A session starts at the creation time of its first process, never before the PC
//!   last woke up.
//! - Sleep and hibernation end the session at the moment the PC went to sleep; if the
//!   game is still running after waking, a new session starts at wake-up.
//! - Open sessions can be checkpointed and restored after Launched was closed.

use crate::model::{Session, MIN_SESSION_SECS};
use std::collections::{BTreeMap, HashMap};

/// Two readings taken together: wall time and a monotonic clock that stops while the PC
/// sleeps (Windows' unbiased interrupt time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    /// Unix seconds.
    pub wall: i64,
    /// Milliseconds the PC has been awake since boot.
    pub awake_ms: u64,
}

/// A process, identified so that a reused process id is not mistaken for the old one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcId {
    pub pid: u32,
    /// Creation time, Unix milliseconds.
    pub created_ms: i64,
}

/// A live process that belongs to a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub game_id: i64,
    pub proc: ProcId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndCause {
    /// The game's processes exited.
    Exited,
    /// The PC went to sleep or hibernated; a new session starts if the game is still
    /// running after it wakes.
    Asleep,
    /// Closed from a checkpoint after Launched was closed or crashed. The end is the last
    /// moment Launched saw the game running, so the session may be a little short.
    Recovered,
    /// Launched stopped tracking with no journal to resume from.
    Stopped,
}

/// A finished session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    pub game_id: i64,
    pub started_at: i64,
    pub ended_at: i64,
    pub cause: EndCause,
}

impl Record {
    pub fn secs(&self) -> i64 {
        (self.ended_at - self.started_at).max(0)
    }

    /// Whether it is long enough to store (see [`MIN_SESSION_SECS`]).
    pub fn worth_keeping(&self) -> bool {
        self.secs() >= MIN_SESSION_SECS
    }

    pub fn session(&self) -> Session {
        Session {
            game_id: self.game_id,
            started_at: self.started_at,
            secs: self.secs(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A game started running (or was found running).
    Started {
        game_id: i64,
        at: i64,
        /// It follows a [`Engine::launched`] hint from the host.
        launched: bool,
        /// It continues a session restored from a checkpoint.
        resumed: bool,
    },
    Ended(Record),
    /// A launch hint expired without any of the game's processes appearing.
    LaunchTimedOut {
        game_id: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// How long a game may have no process before its session ends.
    pub grace_ms: u64,
    /// How long after a launch hint to wait for the game's processes.
    pub launch_window_ms: u64,
    /// Wall time running ahead of awake time by more than this means the PC slept.
    pub suspend_gap_secs: i64,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            grace_ms: 20_000,
            launch_window_ms: 180_000,
            suspend_gap_secs: 60,
        }
    }
}

/// An open session as written to the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenSession {
    pub game_id: i64,
    pub started_at: i64,
    /// The last time the game was seen running.
    pub last_alive: i64,
    /// Awake-clock reading at `last_alive`.
    pub awake_ms: u64,
    pub procs: Vec<ProcId>,
}

#[derive(Debug, Clone)]
struct Gone {
    since_awake: u64,
    ended_at: i64,
}

#[derive(Debug, Clone)]
struct Active {
    started_at: i64,
    procs: Vec<ProcId>,
    last_alive: i64,
    gone: Option<Gone>,
}

#[derive(Debug, Clone, Default)]
pub struct Engine {
    timing: Timing,
    active: BTreeMap<i64, Active>,
    /// Launch hints: game id to the awake time they expire.
    launches: BTreeMap<i64, u64>,
    last: Option<Clock>,
    /// Sessions never start before this (the last wake-up).
    not_before: i64,
}

impl Engine {
    pub fn new(timing: Timing) -> Engine {
        Engine {
            timing,
            ..Engine::default()
        }
    }

    /// The host just started this game; its processes may take a while to appear and may
    /// come from a launcher.
    pub fn launched(&mut self, game_id: i64, clock: Clock) {
        if !self.active.contains_key(&game_id) {
            self.launches
                .insert(game_id, clock.awake_ms + self.timing.launch_window_ms);
        }
    }

    /// Sessions found from now on never start before `t` (for example the last time the
    /// PC woke up, or when tracking started if nothing could have recorded earlier play).
    pub fn set_not_before(&mut self, t: i64) {
        self.not_before = self.not_before.max(t);
    }

    /// Games with an open session.
    pub fn running(&self) -> Vec<i64> {
        self.active.keys().copied().collect()
    }

    pub fn has_active(&self) -> bool {
        !self.active.is_empty()
    }

    pub fn waiting_for_launch(&self) -> bool {
        !self.launches.is_empty()
    }

    /// Feeds one observation: every live process that belongs to a game, and the exit
    /// times (Unix seconds) known for processes that ended.
    pub fn tick(
        &mut self,
        clock: Clock,
        seen: &[Seen],
        exits: &HashMap<ProcId, i64>,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some(last) = self.last {
            let awake = (clock.awake_ms.saturating_sub(last.awake_ms) / 1000) as i64;
            if clock.wall - last.wall - awake > self.timing.suspend_gap_secs {
                let asleep_at = last.wall + awake;
                for (game_id, a) in std::mem::take(&mut self.active) {
                    let (ended_at, cause) = match a.gone {
                        Some(g) => (g.ended_at, EndCause::Exited),
                        None => (asleep_at.max(a.last_alive), EndCause::Asleep),
                    };
                    events.push(Event::Ended(Record {
                        game_id,
                        started_at: a.started_at,
                        ended_at: ended_at.max(a.started_at),
                        cause,
                    }));
                }
                self.not_before = clock.wall;
            }
        }

        let mut by_game: BTreeMap<i64, Vec<ProcId>> = BTreeMap::new();
        for s in seen {
            by_game.entry(s.game_id).or_default().push(s.proc);
        }
        for (game_id, procs) in &by_game {
            if let Some(a) = self.active.get_mut(game_id) {
                a.procs.clone_from(procs);
                a.last_alive = clock.wall;
                a.gone = None;
                continue;
            }
            let created = procs.iter().map(|p| p.created_ms.div_euclid(1000)).min();
            let started_at = created
                .unwrap_or(clock.wall)
                .max(self.not_before)
                .min(clock.wall);
            let launched = self.launches.remove(game_id).is_some();
            self.active.insert(
                *game_id,
                Active {
                    started_at,
                    procs: procs.clone(),
                    last_alive: clock.wall,
                    gone: None,
                },
            );
            events.push(Event::Started {
                game_id: *game_id,
                at: started_at,
                launched,
                resumed: false,
            });
        }

        let mut done = Vec::new();
        for (game_id, a) in self.active.iter_mut() {
            if by_game.contains_key(game_id) {
                continue;
            }
            let gone = a.gone.get_or_insert_with(|| {
                let exit = a.procs.iter().filter_map(|p| exits.get(p)).max().copied();
                Gone {
                    since_awake: clock.awake_ms,
                    ended_at: exit
                        .unwrap_or(a.last_alive)
                        .clamp(a.started_at, clock.wall.max(a.started_at)),
                }
            });
            if clock.awake_ms.saturating_sub(gone.since_awake) >= self.timing.grace_ms {
                done.push(*game_id);
            }
        }
        for game_id in done {
            if let Some(a) = self.active.remove(&game_id) {
                let ended_at = a.gone.map_or(a.last_alive, |g| g.ended_at);
                events.push(Event::Ended(Record {
                    game_id,
                    started_at: a.started_at,
                    ended_at,
                    cause: EndCause::Exited,
                }));
            }
        }

        let expired: Vec<i64> = self
            .launches
            .iter()
            .filter(|(_, deadline)| clock.awake_ms >= **deadline)
            .map(|(g, _)| *g)
            .collect();
        for game_id in expired {
            self.launches.remove(&game_id);
            events.push(Event::LaunchTimedOut { game_id });
        }
        self.last = Some(clock);
        events
    }

    /// Open sessions to write to the journal.
    pub fn open_sessions(&self) -> Vec<OpenSession> {
        let awake_ms = self.last.map_or(0, |c| c.awake_ms);
        self.active
            .iter()
            .filter(|(_, a)| a.gone.is_none())
            .map(|(game_id, a)| OpenSession {
                game_id: *game_id,
                started_at: a.started_at,
                last_alive: a.last_alive,
                awake_ms,
                procs: a.procs.clone(),
            })
            .collect()
    }

    /// Picks up sessions from a journal written before Launched was closed. `alive` says
    /// whether a process (same id and creation time) is still running.
    pub fn restore(
        &mut self,
        open: Vec<OpenSession>,
        clock: Clock,
        alive: impl Fn(&ProcId) -> bool,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        for o in open {
            if self.active.contains_key(&o.game_id) {
                continue;
            }
            let live: Vec<ProcId> = o.procs.iter().copied().filter(|p| alive(p)).collect();
            // live processes prove it is the same boot, so the awake clocks compare
            let slept = clock.wall
                - o.last_alive
                - (clock.awake_ms.saturating_sub(o.awake_ms) / 1000) as i64;
            if live.is_empty() || slept > self.timing.suspend_gap_secs {
                events.push(Event::Ended(Record {
                    game_id: o.game_id,
                    started_at: o.started_at,
                    ended_at: o.last_alive.max(o.started_at),
                    cause: EndCause::Recovered,
                }));
                if live.is_empty() {
                    continue;
                }
                // still running after a sleep: count again from now
                self.not_before = self.not_before.max(clock.wall);
                self.active.insert(
                    o.game_id,
                    Active {
                        started_at: clock.wall,
                        procs: live,
                        last_alive: clock.wall,
                        gone: None,
                    },
                );
                events.push(Event::Started {
                    game_id: o.game_id,
                    at: clock.wall,
                    launched: false,
                    resumed: false,
                });
                continue;
            }
            self.active.insert(
                o.game_id,
                Active {
                    started_at: o.started_at,
                    procs: live,
                    last_alive: clock.wall,
                    gone: None,
                },
            );
            events.push(Event::Started {
                game_id: o.game_id,
                at: o.started_at,
                launched: false,
                resumed: true,
            });
        }
        if self.last.is_none() {
            self.last = Some(clock);
        }
        events
    }

    /// Ends every open session at the last time it was seen (used when tracking stops and
    /// there is no journal to resume from).
    pub fn stop(&mut self) -> Vec<Event> {
        self.launches.clear();
        std::mem::take(&mut self.active)
            .into_iter()
            .map(|(game_id, a)| {
                Event::Ended(Record {
                    game_id,
                    started_at: a.started_at,
                    ended_at: a.gone.map_or(a.last_alive, |g| g.ended_at),
                    cause: EndCause::Stopped,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000;

    fn clock(secs: i64) -> Clock {
        Clock {
            wall: T0 + secs,
            awake_ms: 1_000_000 + secs as u64 * 1000,
        }
    }

    fn proc(pid: u32, created: i64) -> ProcId {
        ProcId {
            pid,
            created_ms: (T0 + created) * 1000,
        }
    }

    fn seen(game_id: i64, p: ProcId) -> Seen {
        Seen { game_id, proc: p }
    }

    fn no_exits() -> HashMap<ProcId, i64> {
        HashMap::new()
    }

    fn ended(events: &[Event]) -> Vec<Record> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Ended(r) => Some(*r),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn launcher_hands_over_to_the_game_in_one_session() {
        let mut e = Engine::new(Timing::default());
        e.launched(7, clock(0));
        let launcher = proc(100, 1);
        let game = proc(200, 15);
        let ev = e.tick(clock(2), &[seen(7, launcher)], &no_exits());
        assert_eq!(
            ev,
            vec![Event::Started {
                game_id: 7,
                at: T0 + 1,
                launched: true,
                resumed: false
            }]
        );
        // launcher exits at 14, the game appears at 15: inside the grace period
        let mut exits = HashMap::new();
        exits.insert(launcher, T0 + 14);
        assert!(e.tick(clock(14), &[], &exits).is_empty());
        assert!(e.tick(clock(16), &[seen(7, game)], &no_exits()).is_empty());
        assert!(e.tick(clock(600), &[seen(7, game)], &no_exits()).is_empty());
        exits.insert(game, T0 + 603);
        assert!(e.tick(clock(605), &[], &exits).is_empty());
        let ev = e.tick(clock(626), &[], &no_exits());
        assert_eq!(
            ended(&ev),
            vec![Record {
                game_id: 7,
                started_at: T0 + 1,
                ended_at: T0 + 603,
                cause: EndCause::Exited
            }]
        );
        assert!(!e.has_active());
    }

    #[test]
    fn games_already_running_start_at_process_creation() {
        let mut e = Engine::new(Timing::default());
        let ev = e.tick(clock(0), &[seen(1, proc(5, -3600))], &no_exits());
        assert!(matches!(ev[0], Event::Started { at, launched: false, .. } if at == T0 - 3600));
    }

    #[test]
    fn processes_older_than_the_last_wake_start_at_the_wake() {
        let mut e = Engine::new(Timing::default());
        e.set_not_before(T0 - 600);
        let ev = e.tick(clock(0), &[seen(1, proc(5, -3600))], &no_exits());
        assert!(matches!(ev[0], Event::Started { at, .. } if at == T0 - 600));
    }

    #[test]
    fn sleep_splits_the_session() {
        let mut e = Engine::new(Timing::default());
        let p = proc(9, 0);
        e.tick(clock(0), &[seen(1, p)], &no_exits());
        e.tick(clock(100), &[seen(1, p)], &no_exits());
        // 5 more awake seconds, then 2 hours asleep
        let woke = Clock {
            wall: T0 + 100 + 5 + 7200,
            awake_ms: clock(105).awake_ms,
        };
        let ev = e.tick(woke, &[seen(1, p)], &no_exits());
        assert_eq!(
            ended(&ev),
            vec![Record {
                game_id: 1,
                started_at: T0,
                ended_at: T0 + 105,
                cause: EndCause::Asleep
            }]
        );
        assert!(ev.contains(&Event::Started {
            game_id: 1,
            at: woke.wall,
            launched: false,
            resumed: false
        }));
    }

    #[test]
    fn launch_hints_expire() {
        let mut e = Engine::new(Timing::default());
        e.launched(3, clock(0));
        assert!(e.waiting_for_launch());
        assert!(e.tick(clock(60), &[], &no_exits()).is_empty());
        let ev = e.tick(clock(181), &[], &no_exits());
        assert_eq!(ev, vec![Event::LaunchTimedOut { game_id: 3 }]);
        assert!(!e.waiting_for_launch());
    }

    #[test]
    fn restore_resumes_live_games_and_closes_dead_ones() {
        let mut first = Engine::new(Timing::default());
        let (a, b) = (proc(1, 0), proc(2, 0));
        first.tick(clock(0), &[seen(10, a), seen(20, b)], &no_exits());
        first.tick(clock(300), &[seen(10, a), seen(20, b)], &no_exits());
        let journal = first.open_sessions();
        assert_eq!(journal.len(), 2);

        // Launched restarts 10 minutes later; game 20 has exited meanwhile
        let mut second = Engine::new(Timing::default());
        let ev = second.restore(journal, clock(900), |p| *p == a);
        assert!(ev.contains(&Event::Started {
            game_id: 10,
            at: T0,
            launched: false,
            resumed: true
        }));
        assert_eq!(
            ended(&ev),
            vec![Record {
                game_id: 20,
                started_at: T0,
                ended_at: T0 + 300,
                cause: EndCause::Recovered
            }]
        );
        assert_eq!(second.running(), vec![10]);
    }

    #[test]
    fn restore_after_sleep_does_not_count_the_sleep() {
        let mut first = Engine::new(Timing::default());
        let a = proc(1, 0);
        first.tick(clock(0), &[seen(10, a)], &no_exits());
        first.tick(clock(300), &[seen(10, a)], &no_exits());
        let journal = first.open_sessions();
        let later = Clock {
            wall: T0 + 300 + 8 * 3600,
            awake_ms: clock(320).awake_ms,
        };
        let mut second = Engine::new(Timing::default());
        let ev = second.restore(journal, later, |_| true);
        assert_eq!(ended(&ev)[0].ended_at, T0 + 300);
        assert!(ev.contains(&Event::Started {
            game_id: 10,
            at: later.wall,
            launched: false,
            resumed: false
        }));
    }

    #[test]
    fn stop_closes_open_sessions() {
        let mut e = Engine::new(Timing::default());
        e.tick(clock(0), &[seen(1, proc(1, 0))], &no_exits());
        e.tick(clock(50), &[seen(1, proc(1, 0))], &no_exits());
        let r = ended(&e.stop());
        assert_eq!(r[0].secs(), 50);
        assert_eq!(r[0].cause, EndCause::Stopped);
        assert!(r[0].worth_keeping());
    }
}
