//! Measuring how much room a game takes, off the main thread.
//!
//! [`Sizer`] measures a queue of folders on one worker thread at background priority
//! (lower CPU and disk priority on Windows), reports each result as it lands, and stops
//! promptly when cancelled. [`needs_measuring`] decides when a stored size can be
//! trusted, so the database's size columns act as the cache.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

/// A shared flag that stops a measurement.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// The measured size of a folder (or of one file).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Measured {
    pub bytes: u64,
    pub files: u64,
    /// Entries that could not be read (access denied, removed while measuring). When
    /// non-zero the size is a lower bound.
    pub unreadable: u64,
}

impl Measured {
    pub fn complete(&self) -> bool {
        self.unreadable == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SizeError {
    /// Not a full path on a local drive.
    NotLocal,
    /// A whole drive is never measured: it is not one game.
    DriveRoot,
    Missing,
    Cancelled,
}

impl std::fmt::Display for SizeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SizeError::NotLocal => "not on a local drive",
            SizeError::DriveRoot => "a whole drive is not measured",
            SizeError::Missing => "not found",
            SizeError::Cancelled => "cancelled",
        })
    }
}

/// Where a path really lives: follows a junction or link at the path itself (Store
/// games' folders under `C:\Program Files\WindowsApps` are often junctions to another
/// drive). Falls back to the path as given.
pub fn real_location(p: &Path) -> PathBuf {
    match std::fs::canonicalize(p) {
        Ok(real) => {
            let s = real.to_string_lossy();
            match s.strip_prefix("\\\\?\\") {
                Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
                _ => real,
            }
        }
        Err(_) => p.to_path_buf(),
    }
}

#[cfg(windows)]
fn is_reparse(md: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse(md: &std::fs::Metadata) -> bool {
    md.file_type().is_symlink()
}

/// Measures a folder (or a single file) by adding up file sizes.
///
/// A link or junction at `target` itself is followed; links and junctions inside it are
/// not, so nothing is counted twice and the walk cannot loop or wander onto another drive.
pub fn measure(target: &Path, cancel: &Cancel) -> Result<Measured, SizeError> {
    let key = crate::paths::path_key(target).ok_or(SizeError::NotLocal)?;
    if crate::paths::is_drive_root(&key) {
        return Err(SizeError::DriveRoot);
    }
    let md = std::fs::metadata(target).map_err(|_| SizeError::Missing)?;
    let mut out = Measured::default();
    if md.is_file() {
        out.bytes = md.len();
        out.files = 1;
        return Ok(out);
    }
    let mut stack = vec![target.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(SizeError::Cancelled);
        }
        let Ok(read) = std::fs::read_dir(&dir) else {
            out.unreadable += 1;
            continue;
        };
        for entry in read {
            if cancel.is_cancelled() {
                return Err(SizeError::Cancelled);
            }
            let Ok(entry) = entry else {
                out.unreadable += 1;
                continue;
            };
            // on Windows this comes from the directory listing and does not follow links
            let Ok(md) = entry.metadata() else {
                out.unreadable += 1;
                continue;
            };
            if md.is_dir() {
                if !is_reparse(&md) {
                    stack.push(entry.path());
                }
            } else if !md.file_type().is_symlink() {
                out.bytes = out.bytes.saturating_add(md.len());
                out.files += 1;
            }
        }
    }
    Ok(out)
}

/// What is stored about a game's size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stored {
    pub bytes: Option<u64>,
    /// When Launched last measured it (Unix seconds); `None` for sizes imported from
    /// elsewhere, which are not trusted.
    pub measured_at: Option<i64>,
    pub complete: bool,
}

/// How long a measured size is trusted when nothing suggests it changed.
pub const MAX_AGE_SECS: i64 = 14 * 86_400;

/// True when a game's size should be measured (again): never measured by Launched,
/// measured incompletely, older than `max_age`, or played since (it may have updated).
pub fn needs_measuring(s: Stored, last_played: Option<i64>, now: i64, max_age: i64) -> bool {
    let Some(at) = s.measured_at else {
        return true;
    };
    s.bytes.is_none()
        || !s.complete
        || now.saturating_sub(at) > max_age
        || last_played.is_some_and(|p| p > at)
}

/// One folder to measure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The app's id for what is measured (a game id).
    pub id: i64,
    pub path: PathBuf,
}

/// One finished measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub id: i64,
    pub path: PathBuf,
    pub result: Result<Measured, SizeError>,
}

/// Measures jobs one after another on a background worker.
pub struct Sizer {
    cancel: Cancel,
    handle: Option<JoinHandle<()>>,
}

impl Sizer {
    /// Starts measuring. `on_done` runs on the worker thread for each job, in order;
    /// jobs that point at the same folder are measured once. Cancelled jobs are not
    /// reported.
    pub fn spawn(
        jobs: Vec<Job>,
        mut on_done: impl FnMut(Done) + Send + 'static,
    ) -> std::io::Result<Sizer> {
        let cancel = Cancel::new();
        let flag = cancel.clone();
        let handle = std::thread::Builder::new()
            .name("launched-sizes".into())
            .spawn(move || {
                let _background = Background::enter();
                let mut seen: std::collections::HashMap<String, Result<Measured, SizeError>> =
                    std::collections::HashMap::new();
                for job in jobs {
                    if flag.is_cancelled() {
                        return;
                    }
                    let key = crate::paths::path_key(&job.path);
                    let result = match key.as_ref().and_then(|k| seen.get(k)) {
                        Some(r) => r.clone(),
                        None => {
                            let r = measure(&job.path, &flag);
                            if r == Err(SizeError::Cancelled) {
                                return;
                            }
                            if let Some(k) = key {
                                seen.insert(k, r.clone());
                            }
                            r
                        }
                    };
                    on_done(Done {
                        id: job.id,
                        path: job.path,
                        result,
                    });
                }
            })?;
        Ok(Sizer {
            cancel,
            handle: Some(handle),
        })
    }

    /// Asks the worker to stop; it does so within one directory entry.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn is_finished(&self) -> bool {
        self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Waits for the worker to finish (or stop, after [`Sizer::cancel`]).
    pub fn join(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Sizer {
    /// Dropping a sizer cancels it; the worker exits on its own.
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Runs the current thread in background mode (lower CPU and I/O priority) until dropped.
struct Background(bool);

impl Background {
    fn enter() -> Background {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
            };
            // SAFETY: changes only the calling thread's own priority.
            let ok = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
            Background(ok != 0)
        }
        #[cfg(not(windows))]
        Background(false)
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.0 {
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_END,
            };
            // SAFETY: ends background mode begun on this same thread.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a").join("b")).unwrap();
        std::fs::write(dir.path().join("one.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(dir.path().join("a").join("two.bin"), vec![0u8; 200]).unwrap();
        std::fs::write(
            dir.path().join("a").join("b").join("three.bin"),
            vec![0u8; 30],
        )
        .unwrap();
        dir
    }

    #[test]
    fn folders_and_single_files_are_measured() {
        let dir = tree();
        let m = measure(dir.path(), &Cancel::new()).unwrap();
        assert_eq!(
            m,
            Measured {
                bytes: 1230,
                files: 3,
                unreadable: 0
            }
        );
        assert!(m.complete());
        let f = measure(&dir.path().join("one.bin"), &Cancel::new()).unwrap();
        assert_eq!((f.bytes, f.files), (1000, 1));
        assert_eq!(
            measure(&dir.path().join("nope"), &Cancel::new()),
            Err(SizeError::Missing)
        );
        assert_eq!(
            measure(Path::new("C:\\"), &Cancel::new()),
            Err(SizeError::DriveRoot)
        );
        assert_eq!(
            measure(Path::new("\\\\server\\share\\x"), &Cancel::new()),
            Err(SizeError::NotLocal)
        );
    }

    #[cfg(windows)]
    #[test]
    fn links_inside_a_folder_are_not_followed() {
        let dir = tree();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("big.bin"), vec![0u8; 5000]).unwrap();
        // a directory symlink needs a privilege; when it is not held, there is nothing to test
        if std::os::windows::fs::symlink_dir(outside.path(), dir.path().join("link")).is_ok() {
            let m = measure(dir.path(), &Cancel::new()).unwrap();
            assert_eq!(m.bytes, 1230);
            // but a link given as the target itself is followed
            assert_eq!(
                measure(&dir.path().join("link"), &Cancel::new())
                    .unwrap()
                    .bytes,
                5000
            );
        }
    }

    #[test]
    fn cancelling_stops_measuring() {
        let dir = tree();
        let c = Cancel::new();
        c.cancel();
        assert_eq!(measure(dir.path(), &c), Err(SizeError::Cancelled));
    }

    #[test]
    fn the_worker_reports_each_job_and_measures_shared_folders_once() {
        let dir = tree();
        let (tx, rx) = mpsc::channel();
        let jobs = vec![
            Job {
                id: 1,
                path: dir.path().to_path_buf(),
            },
            Job {
                id: 2,
                path: dir.path().join("a"),
            },
            Job {
                id: 3,
                path: dir.path().to_path_buf(),
            },
            Job {
                id: 4,
                path: dir.path().join("missing"),
            },
        ];
        let sizer = Sizer::spawn(jobs, move |d| tx.send(d).unwrap()).unwrap();
        sizer.join();
        let got: Vec<Done> = rx.iter().collect();
        let sizes: Vec<(i64, Option<u64>)> = got
            .iter()
            .map(|d| (d.id, d.result.as_ref().ok().map(|m| m.bytes)))
            .collect();
        assert_eq!(
            sizes,
            [(1, Some(1230)), (2, Some(230)), (3, Some(1230)), (4, None)]
        );
    }

    #[test]
    fn a_cancelled_worker_reports_nothing_more() {
        let dir = tree();
        let jobs: Vec<Job> = (0..200)
            .map(|i| Job {
                id: i,
                path: dir.path().join(format!("x{i}")),
            })
            .collect();
        let (tx, rx) = mpsc::channel();
        let sizer = Sizer::spawn(jobs, move |d| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            let _ = tx.send(d);
        })
        .unwrap();
        sizer.cancel();
        sizer.join();
        assert!(rx.iter().count() < 200);
    }

    #[test]
    fn stored_sizes_are_trusted_only_while_fresh() {
        let now = 1_000_000;
        let fresh = Stored {
            bytes: Some(5),
            measured_at: Some(now - 100),
            complete: true,
        };
        assert!(!needs_measuring(fresh, Some(now - 200), now, MAX_AGE_SECS));
        // played after it was measured: it may have updated
        assert!(needs_measuring(fresh, Some(now - 50), now, MAX_AGE_SECS));
        assert!(needs_measuring(
            fresh,
            None,
            now + MAX_AGE_SECS,
            MAX_AGE_SECS
        ));
        assert!(needs_measuring(
            Stored {
                complete: false,
                ..fresh
            },
            None,
            now,
            MAX_AGE_SECS
        ));
        // imported sizes were never measured by Launched
        assert!(needs_measuring(
            Stored {
                bytes: Some(5),
                measured_at: None,
                complete: true
            },
            None,
            now,
            MAX_AGE_SECS
        ));
    }
}
