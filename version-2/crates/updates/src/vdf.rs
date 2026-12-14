//! A small, tolerant reader for Valve's text KeyValues format (`.acf`, `.vdf`).
//!
//! Only what the Steam manifests need: quoted or bare tokens, nested blocks,
//! `//` comments and backslash escapes. Keys are matched without regard to case,
//! as Steam itself does.

use std::fmt;

/// One value in a KeyValues document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A plain string value.
    Str(String),
    /// A nested block, in file order. Duplicate keys are kept.
    Block(Vec<(String, Value)>),
}

impl Value {
    /// The child with this key (case-insensitive), if this is a block.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Block(items) => items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            Value::Str(_) => None,
        }
    }

    /// The string under this key (case-insensitive), if present and a string.
    pub fn get_str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Value::Str(s)) => Some(s),
            _ => None,
        }
    }

    /// The children of a block, or an empty slice for a string.
    pub fn entries(&self) -> &[(String, Value)] {
        match self {
            Value::Block(items) => items,
            Value::Str(_) => &[],
        }
    }
}

/// Why a document could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// What went wrong.
    pub message: &'static str,
    /// Byte offset in the input where it was noticed.
    pub offset: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Text(String),
    Open,
    Close,
}

struct Lexer<'a> {
    src: &'a [u8],
    text: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(text: &'a str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        Lexer {
            src: text.as_bytes(),
            text,
            pos: 0,
        }
    }

    fn skip_space_and_comments(&mut self) {
        loop {
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.src[self.pos..].starts_with(b"//") {
                while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                    self.pos += 1;
                }
            } else {
                return;
            }
        }
    }

    fn next(&mut self) -> Result<Option<(Token, usize)>, ParseError> {
        self.skip_space_and_comments();
        let start = self.pos;
        let Some(&c) = self.src.get(self.pos) else {
            return Ok(None);
        };
        match c {
            b'{' => {
                self.pos += 1;
                Ok(Some((Token::Open, start)))
            }
            b'}' => {
                self.pos += 1;
                Ok(Some((Token::Close, start)))
            }
            b'"' => {
                self.pos += 1;
                let mut out = String::new();
                let mut run_start = self.pos;
                loop {
                    match self.src.get(self.pos) {
                        None => {
                            return Err(ParseError {
                                message: "unterminated string",
                                offset: start,
                            })
                        }
                        Some(b'"') => {
                            out.push_str(&self.text[run_start..self.pos]);
                            self.pos += 1;
                            return Ok(Some((Token::Text(out), start)));
                        }
                        Some(b'\\') => {
                            out.push_str(&self.text[run_start..self.pos]);
                            let escaped = self.src.get(self.pos + 1).copied();
                            match escaped {
                                Some(b'n') => out.push('\n'),
                                Some(b't') => out.push('\t'),
                                Some(b'\\') => out.push('\\'),
                                Some(b'"') => out.push('"'),
                                // Unknown escape: keep the backslash, let the
                                // next character be read normally.
                                _ => {
                                    out.push('\\');
                                    self.pos += 1;
                                    run_start = self.pos;
                                    continue;
                                }
                            }
                            self.pos += 2;
                            run_start = self.pos;
                        }
                        Some(_) => self.pos += 1,
                    }
                }
            }
            _ => {
                while self.pos < self.src.len() {
                    let b = self.src[self.pos];
                    if b.is_ascii_whitespace() || b == b'{' || b == b'}' || b == b'"' {
                        break;
                    }
                    self.pos += 1;
                }
                Ok(Some((
                    Token::Text(self.text[start..self.pos].to_string()),
                    start,
                )))
            }
        }
    }
}

/// Parses a whole document into a top-level block.
///
/// A typical file holds one root key (`"AppState" { ... }`); read it with
/// `doc.get("AppState")`.
pub fn parse(text: &str) -> Result<Value, ParseError> {
    let mut lexer = Lexer::new(text);
    let items = parse_block(&mut lexer, false)?;
    Ok(Value::Block(items))
}

fn parse_block(lexer: &mut Lexer<'_>, nested: bool) -> Result<Vec<(String, Value)>, ParseError> {
    let mut items = Vec::new();
    loop {
        let Some((tok, at)) = lexer.next()? else {
            if nested {
                return Err(ParseError {
                    message: "unexpected end of file inside a block",
                    offset: lexer.pos,
                });
            }
            return Ok(items);
        };
        let key = match tok {
            Token::Text(k) => k,
            Token::Close if nested => return Ok(items),
            Token::Close => {
                return Err(ParseError {
                    message: "unmatched closing brace",
                    offset: at,
                })
            }
            Token::Open => {
                return Err(ParseError {
                    message: "block without a key",
                    offset: at,
                })
            }
        };
        match lexer.next()? {
            Some((Token::Text(v), _)) => items.push((key, Value::Str(v))),
            Some((Token::Open, _)) => {
                let inner = parse_block(lexer, true)?;
                items.push((key, Value::Block(inner)));
            }
            Some((Token::Close, at)) => {
                return Err(ParseError {
                    message: "key without a value",
                    offset: at,
                })
            }
            None => {
                return Err(ParseError {
                    message: "key without a value",
                    offset: lexer.pos,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_blocks_and_ignores_case() {
        let doc = parse(
            "\"AppState\"\n{\n\t\"appid\"\t\t\"10\"\n\t\"Depots\"\n\t{\n\t\t\"11\" { \"size\" \"8\" }\n\t}\n}\n",
        )
        .unwrap();
        let app = doc.get("appstate").unwrap();
        assert_eq!(app.get_str("AppID"), Some("10"));
        let depots = app.get("depots").unwrap();
        assert_eq!(depots.entries().len(), 1);
        assert_eq!(depots.get("11").unwrap().get_str("size"), Some("8"));
    }

    #[test]
    fn handles_escapes_comments_and_bom() {
        let doc = parse(
            "\u{feff}// header\n\"a\" \"C:\\\\Games\\\\x \\\"y\\\"\" // trailing\nbare value\n",
        )
        .unwrap();
        assert_eq!(doc.get_str("a"), Some("C:\\Games\\x \"y\""));
        assert_eq!(doc.get_str("bare"), Some("value"));
    }

    #[test]
    fn rejects_truncated_documents() {
        assert!(parse("\"AppState\" { \"appid\" \"1\"").is_err());
        assert!(parse("\"AppState\" { \"appid\" ").is_err());
        assert!(parse("\"a\" \"unterminated").is_err());
        assert!(parse("}").is_err());
    }

    #[test]
    fn keeps_non_ascii_text() {
        let doc = parse("\"name\" \"Caf\u{e9} \u{30b2}\u{30fc}\u{30e0}\"").unwrap();
        assert_eq!(
            doc.get_str("name"),
            Some("Caf\u{e9} \u{30b2}\u{30fc}\u{30e0}")
        );
    }
}
