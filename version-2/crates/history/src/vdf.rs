//! Minimal reader for Valve's text KeyValues files (`localconfig.vdf`, `appmanifest_*.acf`).

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Text(String),
    Map(Vec<(String, Node)>),
}

impl Node {
    /// Child by key, ignoring ASCII case as Steam does.
    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(entries) => entries
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            Node::Text(_) => None,
        }
    }

    pub fn path(&self, keys: &[&str]) -> Option<&Node> {
        keys.iter().try_fold(self, |node, key| node.get(key))
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Node::Text(s) => Some(s),
            Node::Map(_) => None,
        }
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.text(key)?.trim().parse().ok()
    }

    pub fn entries(&self) -> &[(String, Node)] {
        match self {
            Node::Map(entries) => entries,
            Node::Text(_) => &[],
        }
    }
}

enum Token {
    Str(String),
    Open,
    Close,
}

fn tokens(src: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => return Err("unterminated escape".into()),
                        },
                        Some(ch) => s.push(ch),
                        None => return Err("unterminated string".into()),
                    }
                }
                out.push(Token::Str(s));
            }
            '/' if chars.peek() == Some(&'/') => {
                for ch in chars.by_ref() {
                    if ch == '\n' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() || c == '\u{feff}' => {}
            _ => {
                // unquoted token
                let mut s = String::from(c);
                while let Some(&ch) = chars.peek() {
                    if ch.is_whitespace() || ch == '{' || ch == '}' || ch == '"' {
                        break;
                    }
                    s.push(ch);
                    chars.next();
                }
                out.push(Token::Str(s));
            }
        }
    }
    Ok(out)
}

/// Parses a whole file into a root map.
pub fn parse(src: &str) -> Result<Node, String> {
    let tokens = tokens(src)?;
    let mut stack: Vec<Vec<(String, Node)>> = vec![Vec::new()];
    let mut keys: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    for token in tokens {
        match token {
            Token::Str(s) => match pending.take() {
                None => pending = Some(s),
                Some(key) => stack
                    .last_mut()
                    .ok_or("unbalanced braces")?
                    .push((key, Node::Text(s))),
            },
            Token::Open => {
                keys.push(pending.take().ok_or("block without a key")?);
                stack.push(Vec::new());
                if stack.len() > 64 {
                    return Err("nesting too deep".into());
                }
            }
            Token::Close => {
                if pending.is_some() {
                    return Err("key without a value".into());
                }
                let map = stack.pop().ok_or("unbalanced braces")?;
                let key = keys.pop().ok_or("unbalanced braces")?;
                stack
                    .last_mut()
                    .ok_or("unbalanced braces")?
                    .push((key, Node::Map(map)));
            }
        }
    }
    if stack.len() != 1 || pending.is_some() {
        return Err("unexpected end of file".into());
    }
    Ok(Node::Map(stack.pop().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_blocks_case_insensitively() {
        let v = parse(
            "\"Root\"\n{\n  \"apps\" { \"10\" { \"LastPlayed\" \"1700000000\" \"Playtime\" \"90\" } }\n  // note\n  \"Name\" \"A \\\"quoted\\\" name\"\n}\n",
        )
        .unwrap();
        let app = v.path(&["root", "Apps", "10"]).unwrap();
        assert_eq!(app.int("lastplayed"), Some(1_700_000_000));
        assert_eq!(app.int("Playtime"), Some(90));
        assert_eq!(
            v.get("Root").unwrap().text("name"),
            Some("A \"quoted\" name")
        );
        assert!(parse("\"a\" { \"b\" ").is_err());
        assert!(parse("\"a\" }").is_err());
    }
}
