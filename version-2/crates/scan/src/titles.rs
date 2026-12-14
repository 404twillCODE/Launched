//! Turning folder, executable and ROM file names into readable titles.

use std::path::Path;

/// Lower-case letters and digits only: the form used to compare titles.
pub fn normalize(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// `true` for tokens such as `v0.3`, `1.1`, `1.0.4b`, `V2.10.0`.
fn is_version(tok: &str) -> bool {
    let body = tok.strip_prefix(['v', 'V']).unwrap_or(tok);
    let mut letters = 0;
    let mut dots = 0;
    for c in body.chars() {
        match c {
            '0'..='9' => {}
            '.' => dots += 1,
            c if c.is_ascii_alphabetic() => letters += 1,
            _ => return false,
        }
    }
    body.starts_with(|c: char| c.is_ascii_digit()) && dots > 0 && letters <= 1
}

/// Removes trailing `(...)`/`[...]` groups and version numbers:
/// "Game - 1.0.4b (32 bits)" -> "Game", "Name1.2.3" -> "Name", "Title V0.3" -> "Title".
pub fn strip_version(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        let t = s.trim_end_matches([' ', '-', '_', ',', '.']).to_string();
        // trailing bracket group
        if let Some(close) = t.chars().last().filter(|c| *c == ')' || *c == ']') {
            let open = if close == ')' { '(' } else { '[' };
            if let Some(i) = t.rfind(open).filter(|&i| i > 0) {
                s = t[..i].to_string();
                continue;
            }
        }
        // separate version token
        if let Some(i) = t.rfind([' ', '_', '-']) {
            let (head, tok) = (&t[..i], &t[i + 1..]);
            if !head.trim().is_empty() && is_version(tok) {
                s = head.to_string();
                continue;
            }
        }
        // version glued to the name: "Name1.2.3"
        let tail_start = t
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
            .last()
            .map(|(i, _)| i);
        if let Some(i) = tail_start {
            let tail = &t[i..];
            let prev = t[..i].chars().last();
            if i >= 3 && prev.is_some_and(char::is_alphabetic) && is_version(tail) {
                s = t[..i].to_string();
                continue;
            }
        }
        return t;
    }
}

/// "DarkCave_Win64" -> "Dark Cave", "my.game" -> "my game".
pub fn pretty(raw: &str) -> String {
    let stem = match raw.len().checked_sub(4) {
        Some(i) if raw.is_char_boundary(i) && raw[i..].eq_ignore_ascii_case(".exe") => &raw[..i],
        _ => raw,
    };
    let chars: Vec<char> = stem.chars().collect();
    let mut s = String::with_capacity(stem.len() + 8);
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '.' {
            s.push(' ');
            continue;
        }
        let prev = if i > 0 { Some(chars[i - 1]) } else { None };
        let next = chars.get(i + 1).copied();
        // camelCase and acronym boundaries: "DarkCave", "HTTPServer" -> "HTTP Server"
        if c.is_uppercase()
            && (prev.is_some_and(char::is_lowercase)
                || (prev.is_some_and(char::is_uppercase) && next.is_some_and(char::is_lowercase)))
        {
            s.push(' ');
        }
        s.push(c);
    }
    let mut t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let lower = t.to_lowercase();
        let cut = [
            " win64",
            " win32",
            " x64",
            " x86",
            " shipping",
            " 64bit",
            " 32bit",
        ]
        .iter()
        .find(|suf| lower.ends_with(*suf) && t.len() > suf.len() + 1);
        match cut {
            Some(suf) => t.truncate(t.len() - suf.len()),
            None => break,
        }
    }
    t
}

/// Folder names that say nothing about the game: "Content", "Builds", "Windows-v2.3.1", "x64"...
pub fn is_generic_folder(name: &str) -> bool {
    let k: String = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '.')
        .collect();
    if k.is_empty() {
        return true;
    }
    const WORDS: &[&str] = &[
        "app",
        "application",
        "bin",
        "bin64",
        "binaries",
        "build",
        "builds",
        "client",
        "content",
        "current",
        "data",
        "debug",
        "dist",
        "exe",
        "files",
        "game",
        "games",
        "latest",
        "live",
        "output",
        "packaged",
        "pc",
        "play",
        "playable",
        "program",
        "publish",
        "release",
        "releases",
        "retail",
        "shipping",
        "standalone",
        "win",
        "win32",
        "win64",
        "wingdk",
        "x64",
        "x86",
    ];
    if WORDS.contains(&k.as_str()) {
        return true;
    }
    let no_ver = k.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == 'v');
    if ["windows", "win64", "win32", "build", "builds", "release"]
        .iter()
        .any(|w| k.starts_with(w) || no_ver.ends_with(w))
    {
        return true;
    }
    is_version(&k) || k.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// A readable title for a game in `dir`: a folder up to four levels up named like the
/// executable ("Moth\\Builds\\Test Build\\Moth.exe" -> "Moth"), else the nearest folder whose name
/// means something, else the executable's name.
pub fn title_for_dir(dir: &Path, exe_name: &str) -> String {
    let exe_key = normalize(&strip_version(
        exe_name.trim_end_matches(".exe").trim_end_matches(".EXE"),
    ));
    if exe_key.len() >= 3 {
        let named = dir
            .ancestors()
            .take(4)
            .filter_map(|d| d.file_name())
            .find(|n| normalize(&strip_version(&n.to_string_lossy())) == exe_key);
        if let Some(n) = named {
            return pretty(&strip_version(&n.to_string_lossy()));
        }
    }
    let mut cur = Some(dir);
    for _ in 0..4 {
        let Some(d) = cur else { break };
        let Some(name) = d.file_name() else { break };
        let name = name.to_string_lossy();
        if !is_generic_folder(&name) {
            let t = pretty(&strip_version(&name));
            if normalize(&t).len() >= 2 {
                return t;
            }
        }
        cur = d.parent();
    }
    pretty(&strip_version(exe_name))
}

/// "Quest, The - Part II (Europe) (Rev 1) [!]" -> "The Quest - Part II".
pub fn rom_title(stem: &str) -> String {
    let mut out = String::with_capacity(stem.len());
    let mut depth = 0u32;
    for c in stem.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            '_' if depth == 0 => out.push(' '),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let t = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        return stem.trim().to_string();
    }
    // move a trailing article back to the front of its segment
    for art in ["The", "A", "An"] {
        let tag = format!(", {art}");
        if let Some(i) = t.find(&tag) {
            let rest = &t[i + tag.len()..];
            if rest.is_empty() || rest.starts_with(" - ") || rest.starts_with(": ") {
                return format!("{art} {}{rest}", &t[..i]);
            }
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn versions_and_groups_are_stripped() {
        assert_eq!(
            strip_version("Moonlit Fields - 1.0.4b (32 bits)"),
            "Moonlit Fields"
        );
        assert_eq!(strip_version("Glass Harbor1.1.1"), "Glass Harbor");
        assert_eq!(
            strip_version("Tiny Owl, Large Barn V0.3"),
            "Tiny Owl, Large Barn"
        );
        assert_eq!(strip_version("Quiet Night 1.1"), "Quiet Night");
        assert_eq!(strip_version("Sector 7"), "Sector 7");
        assert_eq!(strip_version("Area51"), "Area51");
        assert_eq!(strip_version("v1.2"), "v1.2");
    }

    #[test]
    fn names_are_prettified() {
        assert_eq!(pretty("NightShiftDesk"), "Night Shift Desk");
        assert_eq!(pretty("lantern_fair_130"), "lantern fair 130");
        assert_eq!(
            pretty("CaveRunner-Win64-Shipping.exe"),
            "Cave Runner-Win64-Shipping"
        );
        assert_eq!(pretty("CaveRunner_Win64.exe"), "Cave Runner");
        assert_eq!(pretty("HTTPServer"), "HTTP Server");
    }

    #[test]
    fn generic_folders() {
        for g in [
            "Content",
            "Builds",
            "Windows-v2.3.1",
            "x64",
            "QaWindows",
            "1.0",
            "Playable",
            "Build",
        ] {
            assert!(is_generic_folder(g), "{g}");
        }
        for g in ["Glass Harbor", "Orbit", "Windmill Valley"] {
            assert!(!is_generic_folder(g), "{g}");
        }
    }

    #[test]
    fn titles_climb_past_generic_folders() {
        let d = PathBuf::from("C:\\Dev\\Paper Lantern\\Builds\\Windows-v2.3.1");
        assert_eq!(title_for_dir(&d, "PaperLantern.exe"), "Paper Lantern");
        let d = PathBuf::from("D:\\Games\\RiverCrossing\\Build");
        assert_eq!(title_for_dir(&d, "rc.exe"), "River Crossing");
        let d = PathBuf::from("C:\\Dev\\Moth\\Builds\\Sound Test");
        assert_eq!(title_for_dir(&d, "Moth.exe"), "Moth");
    }

    #[test]
    fn rom_titles() {
        assert_eq!(
            rom_title("Quest, The - Part II (Europe) (Rev 1) [!]"),
            "The Quest - Part II"
        );
        assert_eq!(rom_title("Space_Duel (USA)"), "Space Duel");
        assert_eq!(rom_title("(Proto)"), "(Proto)");
    }

    #[test]
    fn normalized_titles_match_across_marks() {
        assert_eq!(
            normalize("Star Field\u{2122}: Origins"),
            normalize("STAR FIELD ORIGINS")
        );
    }
}
