//! Title keys for matching a launcher record to a library game when no provider id matches.

/// Lowercase letters and digits only, trademark signs dropped, and a trailing edition word
/// removed, so "Example™: Definitive Edition" and "EXAMPLE" give the same key.
pub fn key(title: &str) -> String {
    let mut s: String = title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    const EDITIONS: [&str; 10] = [
        "gameoftheyearedition",
        "goty",
        "definitiveedition",
        "completeedition",
        "enhancededition",
        "legendaryedition",
        "remastered",
        "x64",
        "win64",
        "pcedition",
    ];
    for suffix in EDITIONS {
        if s.len() > suffix.len() + 2 && s.ends_with(suffix) {
            s.truncate(s.len() - suffix.len());
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::key;

    #[test]
    fn marks_case_and_editions_are_ignored() {
        assert_eq!(key("Example™: Wild Run®"), "examplewildrun");
        assert_eq!(key("EXAMPLE"), key("Example Definitive Edition"));
        assert_eq!(key("Sample GOTY"), "sample");
        // too short to strip: the suffix is the whole name
        assert_eq!(key("GOTY"), "goty");
        assert_eq!(key("  "), "");
    }
}
