//! Folder size measurement: sums file lengths below a folder without following links.

use crate::sys;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Total length of all files below `dir`. `None` when cancelled or when `dir` cannot be read.
pub fn dir_size(dir: &Path, cancel: &AtomicBool) -> Option<u64> {
    std::fs::read_dir(dir).ok()?;
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    let mut n = 0u32;
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            n = n.wrapping_add(1);
            if n.is_multiple_of(1024) && cancel.load(Ordering::Relaxed) {
                return None;
            }
            // DirEntry::metadata does not follow links and on Windows needs no extra file open
            let Ok(md) = e.metadata() else { continue };
            if sys::is_link(&md) {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
            } else {
                total += md.len();
            }
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_nested_files() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("a").join("b")).unwrap();
        std::fs::write(t.path().join("x"), [0u8; 10]).unwrap();
        std::fs::write(t.path().join("a").join("b").join("y"), [0u8; 32]).unwrap();
        assert_eq!(dir_size(t.path(), &AtomicBool::new(false)), Some(42));
        assert_eq!(
            dir_size(&t.path().join("missing"), &AtomicBool::new(false)),
            None
        );
    }
}
