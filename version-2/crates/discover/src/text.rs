//! Small text helpers: comparison keys for titles and tags, and dates.

/// A comparison key for tag names: lower case, letters and digits only.
/// "Rogue-lite" and "Roguelite" both become `roguelite`.
pub fn tag_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch == '&' {
            out.push_str("and");
        } else if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

/// Edition words that do not make a different game, already in key form.
const EDITION_SUFFIXES: &[&str] = &[
    "gameoftheyearedition",
    "gotyedition",
    "goty",
    "deluxeedition",
    "definitiveedition",
    "completeedition",
    "goldedition",
    "ultimateedition",
    "enhancededition",
    "standardedition",
    "specialedition",
    "digitaldeluxeedition",
    "directorscut",
];

/// A comparison key for game titles, used to drop games the player has and
/// to merge the same game sold in different stores. Trademark signs,
/// punctuation, case and edition names are ignored; numbers are kept, so
/// "Hades" and "Hades II" stay apart.
pub fn title_key(title: &str) -> String {
    let mut key = tag_key(title);
    loop {
        let before = key.len();
        for suffix in EDITION_SUFFIXES {
            if key.len() > suffix.len() && key.ends_with(suffix) {
                key.truncate(key.len() - suffix.len());
            }
        }
        if key.len() == before {
            break;
        }
    }
    key
}

/// The title without a trailing edition name, for searching:
/// "Skull and Bones Deluxe Edition" becomes "Skull and Bones".
pub fn base_title(title: &str) -> String {
    const WORDS: &[&str] = &[
        "game of the year edition",
        "goty edition",
        "digital deluxe edition",
        "deluxe edition",
        "definitive edition",
        "complete edition",
        "gold edition",
        "ultimate edition",
        "enhanced edition",
        "standard edition",
        "special edition",
        "director's cut",
        "goty",
    ];
    let mut t = title.trim().to_string();
    loop {
        let lower = t.to_ascii_lowercase();
        let Some(word) = WORDS
            .iter()
            .find(|w| lower.len() > w.len() && lower.ends_with(*w))
        else {
            break;
        };
        t.truncate(t.len() - word.len());
        let kept = t.trim_end_matches([' ', '-', ':', '–', '—', ',']).len();
        t.truncate(kept);
    }
    if t.is_empty() {
        title.trim().to_string()
    } else {
        t
    }
}

/// Tags that say little about taste because most games have them. They
/// still count, at a fraction of their weight.
const GENERIC_TAGS: &[&str] = &[
    "indie",
    "singleplayer",
    "multiplayer",
    "action",
    "adventure",
    "casual",
    "2d",
    "3d",
    "greatsoundtrack",
    "atmospheric",
    "colorful",
    "cute",
    "earlyaccess",
    "freetoplay",
    "familyfriendly",
    "stylized",
    "classic",
    "goodoldgame",
    "ost",
    "demo",
    "onlyongog",
    "geforcenow",
    "crossplay",
    "controller",
    "fullcontrollersupport",
    "mature",
    "violent",
    "gore",
    "nudity",
    "sexualcontent",
    "nsfw",
    "fantasy",
    "simulation",
    "strategy",
    "rpg",
    "roleplaying",
    "funny",
    "beautiful",
    "masterpiece",
    "replayvalue",
];

/// Weight multiplier for a tag key: generic tags count for less.
pub fn tag_factor(key: &str) -> f32 {
    if GENERIC_TAGS.contains(&key) {
        0.3
    } else {
        1.0
    }
}

pub fn is_generic(key: &str) -> bool {
    GENERIC_TAGS.contains(&key)
}

/// Store genres that still say what a game is (unlike "Indie" or "Free to Play"). Launched 1
/// kept only Steam's handful of genres for most games, so a game known only by these is
/// matched on them, as long as they lead the suggestion's own tags.
const BROAD_GENRES: &[&str] = &[
    "action",
    "adventure",
    "rpg",
    "roleplaying",
    "strategy",
    "simulation",
];

pub fn is_broad_genre(key: &str) -> bool {
    BROAD_GENRES.contains(&key)
}

/// Tags that mark adult-only games on stores that use tags for it.
pub fn is_adult_tag(key: &str) -> bool {
    matches!(key, "nsfw" | "hentai" | "sexualcontent" | "nudity")
}

/// Splits Unix seconds into a UTC civil date and time.
fn civil(secs: u64) -> (i64, u32, u32, u64) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Howard Hinnant's days-to-civil algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, rem)
}

/// Unix seconds as `YYYY-MM-DDTHH:MM:SS` in UTC, the prefix of the ISO
/// times the Epic feed uses, so the two compare as strings.
pub fn iso_utc(secs: u64) -> String {
    let (y, m, d, rem) = civil(secs);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60
    )
}

/// "2026-12-17T16:00:00.000Z" as "17 Dec". Anything else comes back as is.
pub fn short_date(iso: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = iso.get(5..7).and_then(|m| m.parse::<usize>().ok());
    let day = iso.get(8..10).and_then(|d| d.parse::<u32>().ok());
    match (month, day) {
        (Some(m @ 1..=12), Some(d)) => format!("{d} {}", MONTHS[m - 1]),
        _ => iso.to_string(),
    }
}

/// Percent-encodes a query value.
pub fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 3);
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Reverses [`url_encode`]; used by tests that inspect sent URLs.
pub fn url_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&value[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_keys_ignore_marks_and_editions() {
        assert_eq!(
            title_key("STAR WARS: Galactic Racer™"),
            "starwarsgalacticracer"
        );
        assert_eq!(
            title_key("Skull and Bones Deluxe Edition"),
            title_key("Skull and Bones")
        );
        assert_ne!(title_key("Hades II"), title_key("Hades"));
        assert_eq!(title_key("Tom & Jerry"), "tomandjerry");
        assert_eq!(
            base_title("Skull and Bones Deluxe Edition"),
            "Skull and Bones"
        );
        assert_eq!(base_title("Control - Ultimate Edition"), "Control");
        assert_eq!(base_title("Deluxe Edition"), "Deluxe Edition");
    }

    #[test]
    fn tag_keys_match_across_spellings() {
        assert_eq!(tag_key("Rogue-lite"), tag_key("Roguelite"));
        assert_eq!(tag_key("Hack and Slash"), "hackandslash");
    }

    #[test]
    fn dates() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00");
        assert_eq!(iso_utc(1_797_530_400), "2026-12-17T18:00:00");
        assert_eq!(short_date("2026-12-17T16:00:00.000Z"), "17 Dec");
    }

    #[test]
    fn url_round_trip() {
        let s = "{\"a\":[1, 2]} Ü";
        assert_eq!(url_decode(&url_encode(s)), s);
    }
}
