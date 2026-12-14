//! Checksums. A download is used only when its SHA-256 matches the release's checksum file.

use crate::feed::MAX_DOWNLOAD;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// The lowercase SHA-256 listed for `name` in a `SHA256SUMS.txt` text
/// (`<64 hex digits>  <name>` per line; a `*` before the name is allowed).
pub fn checksum_for(text: &str, name: &str) -> Result<String, String> {
    text.lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            let digest = fields.next()?;
            let file = fields.next()?.trim_start_matches('*');
            (file == name && digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| digest.to_ascii_lowercase())
        })
        .ok_or_else(|| format!("No valid SHA-256 checksum for {name}"))
}

/// Checks that `path` is a Windows executable of an allowed size with this SHA-256.
pub fn verify_file(path: &Path, expected: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if !(2..=MAX_DOWNLOAD).contains(&size) {
        return Err("Invalid update file size".into());
    }
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if magic != *b"MZ" {
        return Err("The download is not a Windows executable".into());
    }
    let mut hash = Sha256::new();
    hash.update(magic);
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    if format!("{:x}", hash.finalize()) != expected.to_ascii_lowercase() {
        return Err("The update checksum did not match. Nothing was installed.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_lines_in_the_release_format_are_read() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        // The format Launched 1 releases use: CRLF, two spaces, sorted by name.
        let text =
            format!("{a}  Launched-2.0.0-portable-x64.zip\r\n{b}  launched-2.0.0-x64.exe\r\n");
        assert_eq!(
            checksum_for(&text, "launched-2.0.0-x64.exe").unwrap(),
            "b".repeat(64)
        );
        assert_eq!(
            checksum_for(
                &format!("{a} *launched-2.0.0-x64.exe"),
                "launched-2.0.0-x64.exe"
            )
            .unwrap(),
            a
        );
        assert!(checksum_for(&text, "launched-2.0.1-x64.exe").is_err());
        assert!(checksum_for("abc  launched-2.0.0-x64.exe", "launched-2.0.0-x64.exe").is_err());
        let not_hex = "g".repeat(64);
        assert!(checksum_for(
            &format!("{not_hex}  launched-2.0.0-x64.exe"),
            "launched-2.0.0-x64.exe"
        )
        .is_err());
    }

    #[test]
    fn only_matching_executables_pass() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.exe");
        let bytes = b"MZfixture executable";
        std::fs::write(&file, bytes).unwrap();
        let hash = format!("{:x}", Sha256::digest(bytes));
        verify_file(&file, &hash).unwrap();
        verify_file(&file, &hash.to_ascii_uppercase()).unwrap();
        std::fs::write(&file, b"MZchanged").unwrap();
        assert!(verify_file(&file, &hash).is_err());
        let page = b"<html>error</html>";
        std::fs::write(&file, page).unwrap();
        assert!(verify_file(&file, &format!("{:x}", Sha256::digest(page))).is_err());
        std::fs::write(&file, b"M").unwrap();
        assert!(verify_file(&file, &hash).is_err());
        assert!(verify_file(&dir.path().join("missing.exe"), &hash).is_err());
    }
}
