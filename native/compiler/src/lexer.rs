//! Bounded line lexer with original source positions.
//! Reject control bytes and brace syntax before ignoring comment lines.
//! The Python reference preprocesses brace blocks even inside comments.
use crate::MAX_BYTES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub message: &'static str,
}
impl Diagnostic {
    pub(crate) const fn new(line: usize, column: usize, message: &'static str) -> Self {
        Self { line, column, message }
    }
}
impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Line {}, Col {}: {}", self.line, self.column, self.message)
    }
}
impl std::error::Error for Diagnostic {}

pub(crate) struct Token<'a> {
    pub(crate) text: &'a str,
    pub(crate) line: usize,
    pub(crate) indent: usize,
}
impl Token<'_> {
    pub(crate) fn error(&self, message: &'static str) -> Diagnostic {
        Diagnostic::new(self.line, self.indent+1, message)
    }
}

pub(crate) fn lex(raw: &[u8]) -> Result<Vec<Token<'_>>, Diagnostic> {
    if raw.is_empty() || raw.len() > MAX_BYTES {
        return Err(Diagnostic::new(1, 1, "source outside byte bound"));
    }
    let source = std::str::from_utf8(raw).map_err(|_| Diagnostic::new(1, 1, "invalid UTF-8"))?;
    let mut tokens = Vec::new();
    let mut lines = source.split('\n').peekable();
    let mut line = 0;
    while let Some(raw_line) = lines.next() {
        line += 1;
        // CR is accepted only as part of CRLF, never as a bare line ending.
        let raw_line = if lines.peek().is_some() {
            raw_line.strip_suffix('\r').unwrap_or(raw_line)
        } else { raw_line };
        for (offset, b) in raw_line.bytes().enumerate() {
            if !(b' '..=b'~').contains(&b) || matches!(b, b'{' | b'}') {
                return Err(Diagnostic::new(line, offset+1, "unsupported source byte"));
            }
        }
        let trimmed = raw_line.trim_matches(' ');
        if trimmed.is_empty() || trimmed.starts_with('#') { continue; }
        let indent = raw_line.len() - raw_line.trim_start_matches(' ').len();
        if indent % 2 != 0 {
            return Err(Diagnostic::new(line, indent+1, "indentation must be multiples of two spaces"));
        }
        tokens.push(Token { text: trimmed, line, indent });
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_locations_and_crlf() {
        let tokens = lex(b"# note\r\n\r\n  goal: x  \r\nemit rust").unwrap();
        assert_eq!((tokens[0].line, tokens[0].indent, tokens[0].text), (3, 2, "goal: x"));
        assert_eq!(tokens[1].line, 4);
        assert!(lex(b"emit rust\r").is_err());
        assert!(lex(b"# hidden { }").is_err());
        assert!(lex(b"# hidden\t").is_err());
    }
}
