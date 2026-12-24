//! Tokenizer for `grub.cfg`.
//!
//! GRUB's config language is shell-like but not quite POSIX shell. The
//! tokens we need to recognize for the Proxmox use case are:
//!
//! * Word - bareword, possibly containing `$var` / `${var}` references.
//! * SingleQuoted - `'...'` (literal, no escapes).
//! * DoubleQuoted - `"..."` (escapes: `\"`, `\$`, `\\`, `\`).
//! * BraceOpen `{` and BraceClose `}` - block delimiters for menuentry
//!   and submenu.
//! * Newline - statement separator.
//! * Semicolon `;` - alternate statement separator inside e.g.
//!   `if [ x = y ]; then`.
//!
//! Comments (`# ...` to end of line) are skipped. Line continuations
//! (`\` at end of line) are collapsed. Tabs are whitespace.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    /// A bareword. May contain `$var` references - we preserve them
    /// verbatim and let the resolver substitute.
    Word(String),

    /// Single-quoted string. Literal contents, no escapes.
    SingleQuoted(String),

    /// Double-quoted string. Escapes have been applied.
    DoubleQuoted(String),

    /// `{`
    BraceOpen,

    /// `}`
    BraceClose,

    /// Statement separator: `\n` or `;`. Multiple consecutive
    /// separators collapse into one to simplify the parser.
    Sep,

    /// End-of-input.
    Eof,
}

impl Token {
    /// Get the string value of a Word, SingleQuoted, or DoubleQuoted
    /// token. Returns None for other variants.
    pub fn as_string_value(&self) -> Option<&str> {
        match self {
            Token::Word(s) | Token::SingleQuoted(s) | Token::DoubleQuoted(s) => Some(s),
            _ => None,
        }
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::Word(s) => write!(f, "Word({s:?})"),
            Token::SingleQuoted(s) => write!(f, "SingleQuoted({s:?})"),
            Token::DoubleQuoted(s) => write!(f, "DoubleQuoted({s:?})"),
            Token::BraceOpen => f.write_str("`{`"),
            Token::BraceClose => f.write_str("`}`"),
            Token::Sep => f.write_str("Sep"),
            Token::Eof => f.write_str("Eof"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpannedToken {
    pub tok: Token,
    pub pos: Position,
}

#[derive(Debug, thiserror::Error)]
pub enum LexError {
    #[error("unterminated single-quoted string starting at line {0}")]
    UnterminatedSingleQuote(usize),

    #[error("unterminated double-quoted string starting at line {0}")]
    UnterminatedDoubleQuote(usize),

    #[error("unexpected character {ch:?} at line {line}, column {col}")]
    UnexpectedChar { ch: char, line: usize, col: usize },
}

pub struct Lexer<'a> {
    bytes: &'a [u8],
    idx: usize,
    line: usize,
    col: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            idx: 0,
            line: 1,
            col: 1,
        }
    }

    fn pos(&self) -> Position {
        Position {
            line: self.line,
            column: self.col,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.idx).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.idx + offset).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.idx += 1;
        if b == b'\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(b)
    }

    fn skip_inline_ws_and_comments(&mut self) {
        loop {
            match self.peek() {
                Some(b' ' | b'\t') => {
                    self.bump();
                }
                Some(b'\\') if self.peek_at(1) == Some(b'\n') => {
                    // Line continuation: consume both chars, treat as
                    // whitespace so the next token reads as if on the
                    // same logical line.
                    self.bump();
                    self.bump();
                }
                Some(b'#') => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                _ => break,
            }
        }
    }

    /// Read the next significant token, collapsing runs of separators.
    pub fn next_token(&mut self) -> Result<SpannedToken, LexError> {
        // First, walk over any leading whitespace + comments. Newlines
        // become a single Sep we yield once.
        let mut produced_sep = false;
        loop {
            self.skip_inline_ws_and_comments();
            match self.peek() {
                Some(b'\n' | b';') => {
                    produced_sep = true;
                    self.bump();
                }
                _ => break,
            }
        }
        if produced_sep {
            return Ok(SpannedToken {
                tok: Token::Sep,
                pos: self.pos(),
            });
        }

        let start = self.pos();
        let Some(c) = self.peek() else {
            return Ok(SpannedToken {
                tok: Token::Eof,
                pos: start,
            });
        };
        match c {
            b'{' => {
                self.bump();
                Ok(SpannedToken {
                    tok: Token::BraceOpen,
                    pos: start,
                })
            }
            b'}' => {
                self.bump();
                Ok(SpannedToken {
                    tok: Token::BraceClose,
                    pos: start,
                })
            }
            b'\'' => {
                let quoted = self.read_single_quoted(start)?;
                self.extend_into_word(quoted, start)
            }
            b'"' => {
                let quoted = self.read_double_quoted(start)?;
                self.extend_into_word(quoted, start)
            }
            _ => self.read_word(start, Vec::new()),
        }
    }

    /// A quoted string that something follows with no space (`'It'"'"'s'`)
    /// is one word, as GRUB reads it, so the tail isn't dropped.
    fn extend_into_word(
        &mut self,
        quoted: SpannedToken,
        start: Position,
    ) -> Result<SpannedToken, LexError> {
        let at_boundary = match self.peek() {
            None | Some(b' ' | b'\t' | b'\n' | b';' | b'{' | b'}') => true,
            Some(b'\\') => self.peek_at(1) == Some(b'\n'),
            Some(_) => false,
        };
        if at_boundary {
            return Ok(quoted);
        }
        let prefix = match &quoted.tok {
            Token::SingleQuoted(s) | Token::DoubleQuoted(s) => s.clone().into_bytes(),
            _ => Vec::new(),
        };
        self.read_word(start, prefix)
    }

    fn read_single_quoted(&mut self, start: Position) -> Result<SpannedToken, LexError> {
        self.bump(); // opening '
        let mut buf = Vec::new();
        loop {
            match self.peek() {
                None => return Err(LexError::UnterminatedSingleQuote(start.line)),
                Some(b'\'') => {
                    self.bump();
                    return Ok(SpannedToken {
                        tok: Token::SingleQuoted(text_of(&buf)),
                        pos: start,
                    });
                }
                Some(b) => {
                    buf.push(b);
                    self.bump();
                }
            }
        }
    }

    fn read_double_quoted(&mut self, start: Position) -> Result<SpannedToken, LexError> {
        self.bump(); // opening "
        let mut buf = Vec::new();
        loop {
            match self.peek() {
                None => return Err(LexError::UnterminatedDoubleQuote(start.line)),
                Some(b'"') => {
                    self.bump();
                    return Ok(SpannedToken {
                        tok: Token::DoubleQuoted(text_of(&buf)),
                        pos: start,
                    });
                }
                Some(b'\\') => {
                    // Escape sequences inside double quotes per GRUB
                    // mkconfig conventions: \", \$, \\, \`, plus \<nl>
                    // for line continuation.
                    let next = self.peek_at(1);
                    match next {
                        // The byte was just peeked, so it is the one pushed.
                        Some(escaped @ (b'"' | b'$' | b'\\' | b'`')) => {
                            self.bump(); // \
                            self.bump();
                            buf.push(escaped);
                        }
                        Some(b'\n') => {
                            self.bump();
                            self.bump();
                        }
                        _ => {
                            buf.push(b'\\');
                            self.bump();
                        }
                    }
                }
                Some(b) => {
                    buf.push(b);
                    self.bump();
                }
            }
        }
    }

    fn read_word(&mut self, start: Position, prefix: Vec<u8>) -> Result<SpannedToken, LexError> {
        // `start` lags the cursor when a quoted string came first, and that
        // word is never empty even if its pieces are.
        let continued = start != self.pos();
        let mut buf = prefix;
        loop {
            match self.peek() {
                None | Some(b' ' | b'\t' | b'\n' | b';' | b'{' | b'}') => break,
                Some(b'\\') if self.peek_at(1) == Some(b'\n') => {
                    self.bump();
                    self.bump();
                    break;
                }
                Some(b'\\') => {
                    let next = self.peek_at(1);
                    if let Some(n) = next {
                        self.bump();
                        self.bump();
                        buf.push(n);
                    } else {
                        buf.push(b'\\');
                        self.bump();
                    }
                }
                // `${name}` is a variable reference inside the word, not a block
                // opener. Hand-written loopback entries use it on linux lines.
                Some(b'$') if self.peek_at(1) == Some(b'{') => {
                    buf.push(b'$');
                    self.bump();
                    let mut depth = 0usize;
                    while let Some(b) = self.peek() {
                        if b == b'\n' {
                            break;
                        }
                        buf.push(b);
                        self.bump();
                        match b {
                            b'{' => depth += 1,
                            b'}' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                // Embedded quote in the middle of a word: GRUB allows
                // shell-like concatenation `foo'bar' = "foobar"`.
                // Handle the simple case of a quote run mid-word.
                Some(b'\'') => {
                    let inner = self.read_single_quoted(self.pos())?;
                    if let Token::SingleQuoted(s) = inner.tok {
                        buf.extend_from_slice(s.as_bytes());
                    }
                }
                Some(b'"') => {
                    let inner = self.read_double_quoted(self.pos())?;
                    if let Token::DoubleQuoted(s) = inner.tok {
                        buf.extend_from_slice(s.as_bytes());
                    }
                }
                Some(b) => {
                    buf.push(b);
                    self.bump();
                }
            }
        }
        // A leading word might actually be empty - for example if the
        // input starts with a stray `\<nl>`. Treat empty as Eof to
        // avoid an infinite loop; the next call resets and tries again.
        if buf.is_empty() && !continued {
            return Ok(SpannedToken {
                tok: Token::Eof,
                pos: start,
            });
        }
        Ok(SpannedToken {
            tok: Token::Word(text_of(&buf)),
            pos: start,
        })
    }
}

/// The source is a `&str`, so the bytes collected for one token are whole
/// UTF-8 sequences. Collecting bytes and decoding once keeps non-ASCII text
/// intact, where pushing each byte as a `char` turned "é" into "Ã©".
fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Tokenize an entire input string into a vec for batch parsing. Used by
/// the parser; tests can also exercise the tokenizer directly via this.
pub fn tokenize(src: &str) -> Result<Vec<SpannedToken>, LexError> {
    let mut lx = Lexer::new(src);
    let mut out = Vec::new();
    loop {
        let tok = lx.next_token()?;
        let is_eof = matches!(tok.tok, Token::Eof);
        out.push(tok);
        if is_eof {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn toks(s: &str) -> Vec<Token> {
        tokenize(s).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn simple_command() {
        assert_eq!(
            toks("set default=0"),
            vec![
                Token::Word("set".into()),
                Token::Word("default=0".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn single_quoted_preserves_dollar() {
        assert_eq!(
            toks("echo 'foo $bar'"),
            vec![
                Token::Word("echo".into()),
                Token::SingleQuoted("foo $bar".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn double_quoted_handles_escapes() {
        assert_eq!(
            toks(r#"echo "say \"hi\" \\\$x""#),
            vec![
                Token::Word("echo".into()),
                Token::DoubleQuoted(r#"say "hi" \$x"#.into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn braces_and_newlines() {
        assert_eq!(
            toks("menuentry 'x' {\n  linux /foo\n}\n"),
            vec![
                Token::Word("menuentry".into()),
                Token::SingleQuoted("x".into()),
                Token::BraceOpen,
                Token::Sep,
                Token::Word("linux".into()),
                Token::Word("/foo".into()),
                Token::Sep,
                Token::BraceClose,
                Token::Sep,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn comments_skipped() {
        // A leading comment line ends with a newline, which produces
        // one logical Sep before the first real content. The parser
        // tolerates leading Seps via skip_seps.
        assert_eq!(
            toks("# a comment\nset x=1 # trailing comment\n"),
            vec![
                Token::Sep,
                Token::Word("set".into()),
                Token::Word("x=1".into()),
                Token::Sep,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn semicolon_is_separator() {
        assert_eq!(
            toks("if [ x ]; then echo y; fi"),
            vec![
                Token::Word("if".into()),
                Token::Word("[".into()),
                Token::Word("x".into()),
                Token::Word("]".into()),
                Token::Sep,
                Token::Word("then".into()),
                Token::Word("echo".into()),
                Token::Word("y".into()),
                Token::Sep,
                Token::Word("fi".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn line_continuation_joins() {
        assert_eq!(
            toks("foo bar\\\nbaz\n"),
            vec![
                Token::Word("foo".into()),
                Token::Word("bar".into()),
                Token::Word("baz".into()),
                Token::Sep,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn unterminated_quote_errors() {
        assert!(matches!(
            tokenize("echo 'unclosed").unwrap_err(),
            LexError::UnterminatedSingleQuote(_)
        ));
        assert!(matches!(
            tokenize("echo \"unclosed").unwrap_err(),
            LexError::UnterminatedDoubleQuote(_)
        ));
    }

    #[test]
    fn concatenated_word_with_quotes() {
        // GRUB allows: set root='lvmid/xxx' - that's a Word containing
        // the literal characters. Our concatenation handling produces a
        // single Word.
        let t = toks("set root='lvmid/xxx'");
        assert_eq!(
            t,
            vec![
                Token::Word("set".into()),
                Token::Word("root=lvmid/xxx".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn a_quoted_string_followed_by_more_text_is_one_word() {
        assert_eq!(
            toks("'It'\"'\"'s' 'a' b '' \"\"x"),
            vec![
                Token::Word("It's".into()),
                Token::SingleQuoted("a".into()),
                Token::Word("b".into()),
                Token::SingleQuoted(String::new()),
                Token::Word("x".into()),
                Token::Eof,
            ]
        );
        assert_eq!(
            toks("''\"\" a"),
            vec![
                Token::Word(String::new()),
                Token::Word("a".into()),
                Token::Eof
            ]
        );
    }
}
