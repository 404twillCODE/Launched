//! Minimal Valve KeyValues (text VDF/ACF) parser. Tolerant: malformed input
//! yields an error rather than a panic, and unknown shapes are skipped.

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(items) => items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn path(&self, path: &[&str]) -> Option<&Value> {
        let mut cur = self;
        for p in path {
            cur = cur.get(p)?;
        }
        Some(cur)
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn str_of(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }
    pub fn i64_of(&self, key: &str) -> Option<i64> {
        self.str_of(key).and_then(|s| s.trim().parse().ok())
    }
    pub fn entries(&self) -> &[(String, Value)] {
        match self {
            Value::Obj(items) => items,
            _ => &[],
        }
    }
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

#[derive(Debug, PartialEq)]
enum Tok {
    Str(String),
    Open,
    Close,
    Eof,
}

impl<'a> Lexer<'a> {
    fn next(&mut self) -> Result<Tok, String> {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.i + 1 < self.s.len() && self.s[self.i] == b'/' && self.s[self.i + 1] == b'/' {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
                continue;
            }
            break;
        }
        let Some(&c) = self.s.get(self.i) else {
            return Ok(Tok::Eof);
        };
        match c {
            b'{' => {
                self.i += 1;
                Ok(Tok::Open)
            }
            b'}' => {
                self.i += 1;
                Ok(Tok::Close)
            }
            b'"' => {
                self.i += 1;
                let mut out: Vec<u8> = Vec::new();
                loop {
                    let Some(&c) = self.s.get(self.i) else {
                        return Err("unterminated string".into());
                    };
                    self.i += 1;
                    match c {
                        b'"' => break,
                        b'\\' => {
                            let Some(&n) = self.s.get(self.i) else {
                                return Err("dangling escape".into());
                            };
                            self.i += 1;
                            out.push(match n {
                                b'n' => b'\n',
                                b't' => b'\t',
                                b'\\' => b'\\',
                                b'"' => b'"',
                                other => other,
                            });
                        }
                        c => out.push(c),
                    }
                }
                Ok(Tok::Str(String::from_utf8_lossy(&out).into_owned()))
            }
            _ => {
                // unquoted token
                let start = self.i;
                while self.i < self.s.len()
                    && !self.s[self.i].is_ascii_whitespace()
                    && !matches!(self.s[self.i], b'{' | b'}' | b'"')
                {
                    self.i += 1;
                }
                Ok(Tok::Str(
                    String::from_utf8_lossy(&self.s[start..self.i]).into_owned(),
                ))
            }
        }
    }
}

/// Parses a document. The result is an `Obj` of the top-level key/values.
pub fn parse(text: &str) -> Result<Value, String> {
    let mut lx = Lexer {
        s: text.as_bytes(),
        i: 0,
    };
    let v = parse_obj(&mut lx, 0, true)?;
    Ok(Value::Obj(v))
}

fn parse_obj(lx: &mut Lexer, depth: usize, top: bool) -> Result<Vec<(String, Value)>, String> {
    if depth > 64 {
        return Err("nesting too deep".into());
    }
    let mut items = Vec::new();
    loop {
        match lx.next()? {
            Tok::Eof => {
                return if top {
                    Ok(items)
                } else {
                    Err("unexpected end of file".into())
                };
            }
            Tok::Close => {
                return if top {
                    Err("unbalanced '}'".into())
                } else {
                    Ok(items)
                };
            }
            Tok::Open => return Err("unexpected '{'".into()),
            Tok::Str(key) => match lx.next()? {
                Tok::Str(val) => items.push((key, Value::Str(val))),
                Tok::Open => {
                    let sub = parse_obj(lx, depth + 1, false)?;
                    items.push((key, Value::Obj(sub)));
                }
                _ => return Err(format!("missing value for key '{key}'")),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_acf() {
        let v = parse("\"AppState\"\n{\n\t\"appid\"\t\"431960\"\n\t\"name\" \"Wallpaper \\\"Engine\\\"\"\n\t\"Depots\" { \"1\" { \"size\" \"5\" } }\n}\n").unwrap();
        let s = v.get("AppState").unwrap();
        assert_eq!(s.str_of("appid"), Some("431960"));
        assert_eq!(s.str_of("name"), Some("Wallpaper \"Engine\""));
        assert_eq!(s.path(&["Depots", "1"]).unwrap().i64_of("size"), Some(5));
    }

    #[test]
    fn windows_paths_unescape() {
        let v = parse("\"a\" { \"path\" \"D:\\\\SteamLibrary\" }").unwrap();
        assert_eq!(
            v.path(&["a"]).unwrap().str_of("path"),
            Some("D:\\SteamLibrary")
        );
    }

    #[test]
    fn corrupt_input_errors_not_panics() {
        assert!(parse("\"a\" { \"b\" ").is_err());
        assert!(parse("}").is_err());
        assert!(parse("\"unterminated").is_err());
        assert!(parse("").is_ok());
        let deep = "\"a\" {".repeat(200);
        assert!(parse(&deep).is_err());
    }
}
