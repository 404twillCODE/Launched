//! Title matching, URL encoding and markup removal.

/// Lower case, `&` as "and", symbols and punctuation as spaces, runs of spaces collapsed.
/// "Some Game™: Part II" and "some game - part ii" compare equal.
pub fn normalize_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str(" and "),
            '™' | '®' | '©' | '\'' | '’' => {}
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Edition words that do not change which game a title names.
const EDITIONS: &[&str] = &[
    "game of the year edition",
    "game of the year",
    "goty edition",
    "goty",
    "definitive edition",
    "complete edition",
    "deluxe edition",
    "enhanced edition",
    "special edition",
    "standard edition",
    "ultimate edition",
    "gold edition",
    "anniversary edition",
];

/// A normalised title without a trailing edition name ("x goty edition" -> "x").
pub fn base_title(normalized: &str) -> &str {
    for e in EDITIONS {
        if let Some(rest) = normalized.strip_suffix(e) {
            let rest = rest.trim_end();
            if rest.len() >= 3 {
                return rest;
            }
        }
    }
    normalized
}

/// "Some Game Demo" -> "Some Game": the full game a demo or playtest belongs to.
pub fn without_demo_suffix(title: &str) -> Option<String> {
    let t = title.trim();
    for suffix in [" Demo", " Playtest", " Prologue", " Free Trial", " Trial"] {
        let Some(head) = t
            .len()
            .checked_sub(suffix.len())
            .filter(|&n| t.is_char_boundary(n))
            .map(|n| t.split_at(n))
        else {
            continue;
        };
        if head.1.eq_ignore_ascii_case(suffix) {
            let base = head.0.trim_end_matches([' ', '-', ':', '–']).trim();
            if base.chars().count() >= 3 {
                return Some(base.to_string());
            }
        }
    }
    None
}

/// Percent-encodes everything except unreserved characters.
pub fn url_encode(s: &str) -> String {
    let mut o = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char)
            }
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// Most characters kept in a description.
pub const MAX_DESCRIPTION: usize = 1500;

/// Removes tags, decodes the common entities and collapses white space.
pub fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let decoded = decode_entities(&out);
    let t = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    clip(&t, MAX_DESCRIPTION)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail[..tail.len().min(12)].find(';');
        let decoded = end.and_then(|e| {
            let name = &tail[1..e];
            let c = match name {
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "nbsp" => Some(' '),
                "reg" => Some('®'),
                "trade" => Some('™'),
                "copy" => Some('©'),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "rsquo" => Some('’'),
                "lsquo" => Some('‘'),
                "rdquo" => Some('”'),
                "ldquo" => Some('“'),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((c, e + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &tail[len..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// At most `max` characters, with an ellipsis when cut.
pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let mut t: String = s.chars().take(max).collect();
        t.push('…');
        t
    } else {
        s.to_string()
    }
}

/// 64-bit FNV-1a. Stable across runs and builds, used for cache folder names and to
/// notice identical image bytes.
pub fn fnv64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_normalise() {
        assert_eq!(normalize_title("Some Game™: Part II"), "some game part ii");
        assert_eq!(normalize_title("Cats & Dogs"), "cats and dogs");
        assert_eq!(normalize_title("Builder's  Tale"), "builders tale");
        assert_eq!(normalize_title("Über—Spiel"), "über spiel");
    }

    #[test]
    fn edition_suffixes_are_ignored_but_sequels_are_not() {
        assert_eq!(base_title("portal 2 goty edition"), "portal 2");
        assert_eq!(base_title("a game definitive edition"), "a game");
        assert_eq!(base_title("portal 2"), "portal 2");
        assert_ne!(base_title("portal 2"), base_title("portal"));
    }

    #[test]
    fn demo_suffix() {
        assert_eq!(
            without_demo_suffix("Space Thing Demo").as_deref(),
            Some("Space Thing")
        );
        assert_eq!(
            without_demo_suffix("Space Thing - Playtest").as_deref(),
            Some("Space Thing")
        );
        assert_eq!(without_demo_suffix("Demo"), None);
        assert_eq!(without_demo_suffix("Space Thing"), None);
    }

    #[test]
    fn url_encoding() {
        assert_eq!(url_encode("Hades II"), "Hades%20II");
        assert_eq!(url_encode("a&b=c/é"), "a%26b%3Dc%2F%C3%A9");
    }

    #[test]
    fn html_is_stripped() {
        assert_eq!(
            strip_html("<b>Hello</b> &amp; welcome<br>to&nbsp;it &#39;now&#x27; &bogus"),
            "Hello & welcome to it 'now' &bogus"
        );
        assert!(strip_html(&"a".repeat(3000)).chars().count() <= MAX_DESCRIPTION + 1);
    }

    #[test]
    fn fnv_is_stable() {
        assert_eq!(fnv64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
