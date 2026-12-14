//! Notices the controller's Guide and Start buttons on a small background thread, even
//! while a game or another program is in front.
//!
//! The documented XInput functions never report the Guide button, so this reads
//! `XInputGetStateEx`, which xinput1_4.dll (and the older xinput1_3.dll) export by ordinal
//! 100 only. Connected controllers are read ten times a second; an empty slot is asked
//! again only every two seconds, because asking an empty slot is the slow call.
//!
//! The crate knows nothing about windows or the interface: the caller decides what a press
//! means (bring the launcher forward, open Big Picture, or nothing).

use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// A button this crate reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Guide,
    Start,
}

/// XInput button bits.
pub const GUIDE: u16 = 0x0400;
pub const START: u16 = 0x0010;

/// How often connected controllers are read.
pub const TICK: Duration = Duration::from_millis(100);
/// How many ticks pass between two looks at an empty slot.
pub const PROBE_EVERY: u32 = 20;

/// Reads one XInput slot: its button bits, or `None` when nothing is connected there.
pub trait Source {
    fn read(&mut self, slot: u32) -> Option<u16>;
}

/// Turns repeated reads into presses. Kept apart from the thread so it can be tested.
pub struct Poller<S> {
    source: S,
    held: [Option<u16>; 4],
    tick: u32,
}

impl<S: Source> Poller<S> {
    pub fn new(source: S) -> Self {
        Poller {
            source,
            held: [None; 4],
            tick: 0,
        }
    }

    /// One round of reads. Returns the buttons that went down since the last round.
    /// A controller that connects with a button already held does not count as a press,
    /// so switching a controller on with its Guide button does nothing by itself.
    pub fn step(&mut self) -> Vec<Button> {
        let mut out = Vec::new();
        for slot in 0..4u32 {
            let i = slot as usize;
            let before = self.held[i];
            // empty slots are probed in turn, one every few ticks, never all at once
            if before.is_none() && !(self.tick + slot * PROBE_EVERY / 4).is_multiple_of(PROBE_EVERY)
            {
                continue;
            }
            let now = self.source.read(slot);
            if let (Some(was), Some(is)) = (before, now) {
                let down = is & !was;
                if down & GUIDE != 0 && !out.contains(&Button::Guide) {
                    out.push(Button::Guide);
                }
                if down & START != 0 && !out.contains(&Button::Start) {
                    out.push(Button::Start);
                }
            }
            self.held[i] = now;
        }
        self.tick = self.tick.wrapping_add(1);
        out
    }

    /// Whether any controller is connected, as of the last round.
    pub fn any_connected(&self) -> bool {
        self.held.iter().any(Option::is_some)
    }
}

/// A running watch. Dropping it stops the thread.
pub struct Watch {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    /// Stops the thread and waits for it (at most one tick).
    pub fn stop(self) {}
}

impl Drop for Watch {
    fn drop(&mut self) {
        let (flag, wake) = &*self.stop;
        if let Ok(mut f) = flag.lock() {
            *f = true;
        }
        wake.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Starts watching. `on_press` runs on the watch thread for every Guide or Start press.
/// Returns `None` when XInput is not available on this PC (or off Windows).
pub fn watch<F>(on_press: F) -> Option<Watch>
where
    F: FnMut(Button) + Send + 'static,
{
    let source = xinput::XInput::load()?;
    Some(run(source, on_press))
}

/// Runs a watch over any source (the real one, or a stand-in).
pub fn run<S, F>(source: S, mut on_press: F) -> Watch
where
    S: Source + Send + 'static,
    F: FnMut(Button) + Send + 'static,
{
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let flag = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("pad".into())
        .spawn(move || {
            let mut poller = Poller::new(source);
            let (lock, wake) = &*flag;
            loop {
                for b in poller.step() {
                    on_press(b);
                }
                let Ok(guard) = lock.lock() else { return };
                if *guard {
                    return;
                }
                let Ok((guard, _)) = wake.wait_timeout(guard, TICK) else {
                    return;
                };
                if *guard {
                    return;
                }
            }
        })
        .ok();
    Watch { stop, thread }
}

#[cfg(windows)]
mod xinput {
    use super::Source;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    const ERROR_SUCCESS: u32 = 0;

    /// XINPUT_STATE, with room to spare: some versions of the hidden call write a few
    /// bytes past the documented structure.
    #[repr(C)]
    #[derive(Default)]
    struct State {
        packet: u32,
        buttons: u16,
        left_trigger: u8,
        right_trigger: u8,
        thumbs: [i16; 4],
        spare: [u32; 4],
    }

    type GetStateEx = unsafe extern "system" fn(u32, *mut State) -> u32;

    pub struct XInput {
        get: GetStateEx,
    }

    impl XInput {
        pub fn load() -> Option<Self> {
            for name in ["xinput1_4.dll", "xinput1_3.dll"] {
                let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
                // SAFETY: a NUL-terminated name. The library is never freed, so the function
                // pointer below stays valid for the life of the process.
                let module = unsafe { LoadLibraryW(wide.as_ptr()) };
                if module.is_null() {
                    continue;
                }
                // SAFETY: ordinal 100 is passed the documented way, as a pointer value below 0x10000.
                let proc = unsafe { GetProcAddress(module, 100usize as *const u8) };
                if let Some(proc) = proc {
                    // SAFETY: ordinal 100 of xinput1_3/1_4 is XInputGetStateEx, which takes
                    // (DWORD user index, XINPUT_STATE*) and returns a DWORD.
                    let get = unsafe {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, GetStateEx>(
                            proc,
                        )
                    };
                    return Some(XInput { get });
                }
            }
            None
        }
    }

    impl Source for XInput {
        fn read(&mut self, slot: u32) -> Option<u16> {
            let mut s = State::default();
            // SAFETY: `s` is a writable XINPUT_STATE with spare room after it.
            let r = unsafe { (self.get)(slot, &mut s) };
            (r == ERROR_SUCCESS).then_some(s.buttons)
        }
    }
}

#[cfg(not(windows))]
mod xinput {
    use super::Source;

    pub struct XInput;

    impl XInput {
        pub fn load() -> Option<Self> {
            None
        }
    }

    impl Source for XInput {
        fn read(&mut self, _slot: u32) -> Option<u16> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Plays back a script of reads per slot; once a slot's script runs out its last value stays.
    struct Script {
        slots: [VecDeque<Option<u16>>; 4],
        last: [Option<u16>; 4],
        reads: [u32; 4],
    }

    impl Script {
        fn new(slot0: &[Option<u16>]) -> Self {
            let mut slots: [VecDeque<Option<u16>>; 4] = Default::default();
            slots[0] = slot0.iter().copied().collect();
            Script {
                slots,
                last: [None; 4],
                reads: [0; 4],
            }
        }
    }

    impl Source for Script {
        fn read(&mut self, slot: u32) -> Option<u16> {
            let i = slot as usize;
            self.reads[i] += 1;
            if let Some(v) = self.slots[i].pop_front() {
                self.last[i] = v;
            }
            self.last[i]
        }
    }

    #[test]
    fn a_press_is_reported_once() {
        let mut p = Poller::new(Script::new(&[
            Some(0),
            Some(GUIDE),
            Some(GUIDE),
            Some(0),
            Some(GUIDE),
        ]));
        assert_eq!(p.step(), vec![]); // connects
        assert_eq!(p.step(), vec![Button::Guide]);
        assert_eq!(p.step(), vec![]); // still held
        assert_eq!(p.step(), vec![]); // let go
        assert_eq!(p.step(), vec![Button::Guide]);
    }

    #[test]
    fn connecting_with_a_button_held_is_not_a_press() {
        let mut p = Poller::new(Script::new(&[
            Some(GUIDE | START),
            Some(GUIDE | START),
            Some(0),
        ]));
        assert_eq!(p.step(), vec![]);
        assert_eq!(p.step(), vec![]);
        assert_eq!(p.step(), vec![]);
        assert!(p.any_connected());
    }

    #[test]
    fn start_and_guide_together() {
        let mut p = Poller::new(Script::new(&[Some(0), Some(GUIDE | START)]));
        p.step();
        let mut got = p.step();
        got.sort_by_key(|b| *b as u8);
        assert_eq!(got, vec![Button::Guide, Button::Start]);
    }

    #[test]
    fn other_buttons_are_ignored() {
        let mut p = Poller::new(Script::new(&[Some(0), Some(0x1000), Some(0x1000 | 0x0001)]));
        for _ in 0..3 {
            assert_eq!(p.step(), vec![]);
        }
    }

    #[test]
    fn empty_slots_are_only_probed_now_and_then() {
        let mut p = Poller::new(Script::new(&[Some(0)]));
        let rounds = PROBE_EVERY * 5;
        for _ in 0..rounds {
            p.step();
        }
        let r = p.source.reads;
        assert_eq!(r[0], rounds, "a connected slot is read every round");
        for (slot, n) in r.iter().enumerate().skip(1) {
            assert_eq!(*n, 5, "slot {slot} probed once per {PROBE_EVERY} rounds");
        }
    }

    #[test]
    fn a_controller_that_goes_away_is_probed_again_later() {
        let mut p = Poller::new(Script::new(&[Some(0), None]));
        p.step();
        p.step();
        assert!(!p.any_connected());
        let before = p.source.reads[0];
        for _ in 0..PROBE_EVERY {
            p.step();
        }
        assert_eq!(p.source.reads[0] - before, 1);
    }

    #[test]
    fn the_thread_reports_and_stops() {
        let (tx, rx) = std::sync::mpsc::channel();
        let w = run(Script::new(&[Some(0), Some(START)]), move |b| {
            let _ = tx.send(b);
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(Button::Start));
        let t = std::time::Instant::now();
        drop(w);
        assert!(t.elapsed() < Duration::from_secs(1), "stops within a tick");
    }

    #[test]
    fn loads_or_declines_quietly() {
        // on a PC without XInput this is None; either way it must not panic
        let _ = xinput::XInput::load();
    }
}
