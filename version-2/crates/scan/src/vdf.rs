//! Valve's text KeyValues format (`.vdf`, `.acf`). Keys are matched case-insensitively.
//! Malformed input gives `None`, never a panic.

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Text(String),
    Block(Vec<(String, Node)>),
}

impl Node {
    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Block(items) => items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            Node::Text(_) => None,
        }
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Node::Text(s) => Some(s),
            Node::Block(_) => None,
        }
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.text(key)?.trim().parse().ok()
    }

    pub fn children(&self) -> &[(String, Node)] {
        match self {
            Node::Block(items) => items,
            Node::Text(_) => &[],
        }
    }
}

/// Parses a whole document into a top-level block.
pub fn parse(src: &str) -> Option<Node> {
    let mut p = Parser {
        b: src.trim_start_matches('\u{feff}').as_bytes(),
        i: 0,
    };
    let items = p.block(0)?;
    Some(Node::Block(items))
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

enum Token {
    Str(String),
    Open,
    Close,
    End,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        loop {
            while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.b[self.i..].starts_with(b"//") {
                while self.i < self.b.len() && self.b[self.i] != b'\n' {
                    self.i += 1;
                }
            } else {
                return;
            }
        }
    }

    fn token(&mut self) -> Option<Token> {
        self.skip_space();
        let Some(&c) = self.b.get(self.i) else {
            return Some(Token::End);
        };
        self.i += 1;
        match c {
            b'{' => Some(Token::Open),
            b'}' => Some(Token::Close),
            b'"' => {
                let mut out = Vec::new();
                loop {
                    let c = *self.b.get(self.i)?;
                    self.i += 1;
                    match c {
                        b'"' => break,
                        b'\\' => {
                            let n = *self.b.get(self.i)?;
                            self.i += 1;
                            match n {
                                b'n' => out.push(b'\n'),
                                b't' => out.push(b'\t'),
                                b'"' | b'\\' => out.push(n),
                                // Windows paths in older files: keep the backslash
                                other => {
                                    out.push(b'\\');
                                    out.push(other);
                                }
                            }
                        }
                        c => out.push(c),
                    }
                }
                Some(Token::Str(String::from_utf8_lossy(&out).into_owned()))
            }
            _ => {
                let start = self.i - 1;
                while self.i < self.b.len()
                    && !self.b[self.i].is_ascii_whitespace()
                    && !b"{}\"".contains(&self.b[self.i])
                {
                    self.i += 1;
                }
                Some(Token::Str(
                    String::from_utf8_lossy(&self.b[start..self.i]).into_owned(),
                ))
            }
        }
    }

    fn block(&mut self, depth: u32) -> Option<Vec<(String, Node)>> {
        if depth > 48 {
            return None;
        }
        let mut items = Vec::new();
        loop {
            let key = match self.token()? {
                Token::Str(s) => s,
                Token::Close if depth > 0 => return Some(items),
                Token::End if depth == 0 => return Some(items),
                _ => return None,
            };
            let value = match self.token()? {
                Token::Str(s) => Node::Text(s),
                Token::Open => Node::Block(self.block(depth + 1)?),
                _ => return None,
            };
            // conditional suffixes such as [$WIN32] are ignored
            self.skip_space();
            if self.b.get(self.i) == Some(&b'[') {
                while self.i < self.b.len() && self.b[self.i] != b']' {
                    self.i += 1;
                }
                self.i += 1;
            }
            items.push((key, value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_blocks() {
        let doc = "\u{feff}\"AppState\"\n{\n\t\"appid\"\t\t\"42\"\n\t// note\n\t\"Name\" \"Some \\\"Game\\\"\"\n\t\"UserConfig\" { \"language\" \"english\" }\n}\n";
        let n = parse(doc).unwrap();
        let s = n.get("appstate").unwrap();
        assert_eq!(s.int("AppID"), Some(42));
        assert_eq!(s.text("name"), Some("Some \"Game\""));
        assert_eq!(
            s.get("userconfig").unwrap().text("language"),
            Some("english")
        );
    }

    #[test]
    fn keeps_unescaped_backslashes() {
        let n = parse("\"p\" \"D:\\Games\\SteamLibrary\"").unwrap();
        assert_eq!(n.text("p"), Some("D:\\Games\\SteamLibrary"));
        let n = parse("\"p\" \"D:\\\\Games\"").unwrap();
        assert_eq!(n.text("p"), Some("D:\\Games"));
    }

    #[test]
    fn rejects_broken_input() {
        assert!(parse("\"a\" { \"b\" \"c\"").is_none());
        assert!(parse("\"a\" \"unterminated").is_none());
        assert!(parse("}").is_none());
        let deep = "\"k\" {".repeat(100);
        assert!(parse(&deep).is_none());
    }
}
