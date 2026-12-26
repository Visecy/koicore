//! User-facing, flat parse error structures backed by [`koiast::Diagnostic`].

use koiast::{Diagnostic, DiagnosticLabel, LineIndex, SourceLocation, Span};
use std::fmt;
use std::io;

/// Result type for parsing operations (boxed to keep `Result` small on the stack).
pub type ParseResult<T> = Result<T, Box<ParseError>>;

/// Semantic category of a [`ParseError`].
#[derive(Debug)]
pub enum ParseErrorKind {
    /// Command prefix (`#`) with nothing following it.
    EmptyCommand,
    /// Invalid command name after `#`.
    InvalidCommandName,
    /// Unexpected token encountered while parsing a command or parameter.
    UnexpectedToken,
    /// Unterminated string literal (missing closing `"`).
    UnterminatedString,
    /// Invalid escape sequence inside a string literal.
    InvalidEscape,
    /// Invalid integer or floating-point literal (preserves underlying parse error).
    InvalidNumber(String),
    /// Unexpected end of line or input while more tokens were expected.
    UnexpectedEof,
    /// Underlying I/O failure while reading from the input source.
    Io(io::Error),
}

impl ParseErrorKind {
    /// Short machine-readable kind identifier (useful for FFI / Python bindings).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::EmptyCommand => "empty_command",
            Self::InvalidCommandName => "invalid_command_name",
            Self::UnexpectedToken => "unexpected_token",
            Self::UnterminatedString => "unterminated_string",
            Self::InvalidEscape => "invalid_escape",
            Self::InvalidNumber(_) => "invalid_number",
            Self::UnexpectedEof => "unexpected_eof",
            Self::Io(_) => "io",
        }
    }

    /// Diagnostic display title.
    pub fn title(&self) -> &'static str {
        match self {
            Self::EmptyCommand
            | Self::InvalidCommandName
            | Self::UnterminatedString
            | Self::InvalidEscape
            | Self::InvalidNumber(_) => "SyntaxError",
            Self::UnexpectedToken => "UnexpectedTokenError",
            Self::UnexpectedEof => "UnexpectedEofError",
            Self::Io(_) => "IOError",
        }
    }
}

/// Structured, human-friendly parsing error with exact [`SourceLocation`] and snippet.
#[derive(Debug)]
pub struct ParseError {
    /// Error category.
    pub kind: ParseErrorKind,
    /// Exact source location (filename, byte span, 1-based start/end line & char column).
    pub location: SourceLocation,
    /// Raw logical line snippet containing the error, if available.
    pub snippet: Option<String>,
    /// Document byte offset where `snippet` starts.
    pub snippet_base_offset: usize,
    /// 1-based physical line number where `snippet` starts.
    pub snippet_start_line: usize,
    /// Expected tokens or syntax elements at the failure point.
    pub expected: Vec<String>,
    /// Actual offending token encountered, if any.
    pub found: Option<String>,
    /// Human-readable parsing context notes (outermost to innermost).
    pub context: Vec<String>,
}

impl ParseError {
    /// Create an [`ParseErrorKind::EmptyCommand`] error.
    pub fn empty_command(
        filename: &str,
        snippet: &str,
        base_line: usize,
        base_offset: usize,
        span: Span,
    ) -> Box<Self> {
        let index = LineIndex::new(snippet);
        let location = index.location(filename, snippet, base_line, base_offset, span);
        Box::new(Self {
            kind: ParseErrorKind::EmptyCommand,
            location,
            snippet: Some(snippet.to_string()),
            snippet_base_offset: base_offset,
            snippet_start_line: base_line,
            expected: vec!["command name".into()],
            found: None,
            context: Vec::new(),
        })
    }

    /// Create an [`ParseErrorKind::UnexpectedToken`] error for unconsumed trailing input.
    pub fn unexpected_trailing(
        filename: &str,
        snippet: &str,
        base_line: usize,
        base_offset: usize,
        span: Span,
        remaining: String,
    ) -> Box<Self> {
        let index = LineIndex::new(snippet);
        let location = index.location(filename, snippet, base_line, base_offset, span);
        Box::new(Self {
            kind: ParseErrorKind::UnexpectedToken,
            location,
            snippet: Some(snippet.to_string()),
            snippet_base_offset: base_offset,
            snippet_start_line: base_line,
            expected: vec!["end of command".into()],
            found: Some(remaining),
            context: Vec::new(),
        })
    }

    /// Create an [`ParseErrorKind::UnexpectedEof`] error.
    pub fn unexpected_eof(
        filename: &str,
        snippet: &str,
        base_line: usize,
        base_offset: usize,
        span: Span,
        expected: impl Into<String>,
    ) -> Box<Self> {
        let index = LineIndex::new(snippet);
        let location = index.location(filename, snippet, base_line, base_offset, span);
        Box::new(Self {
            kind: ParseErrorKind::UnexpectedEof,
            location,
            snippet: Some(snippet.to_string()),
            snippet_base_offset: base_offset,
            snippet_start_line: base_line,
            expected: vec![expected.into()],
            found: None,
            context: Vec::new(),
        })
    }

    /// Create an [`ParseErrorKind::Io`] error.
    pub fn io(
        error: io::Error,
        filename: impl Into<String>,
        line: usize,
        offset: usize,
    ) -> Box<Self> {
        Box::new(Self {
            kind: ParseErrorKind::Io(error),
            location: SourceLocation::point(filename, offset, line, 1),
            snippet: None,
            snippet_base_offset: offset,
            snippet_start_line: line,
            expected: Vec::new(),
            found: None,
            context: Vec::new(),
        })
    }

    /// Exact byte span of this error.
    #[inline]
    pub const fn span(&self) -> Span {
        self.location.span
    }

    /// Borrow the full [`SourceLocation`].
    #[inline]
    pub fn location(&self) -> &SourceLocation {
        &self.location
    }

    /// 1-based starting line number (for convenience / FFI).
    #[inline]
    pub fn line(&self) -> Option<usize> {
        Some(self.location.start.line)
    }

    /// 1-based `(line, column)` starting position (for convenience / FFI).
    #[inline]
    pub fn position(&self) -> Option<(usize, usize)> {
        Some((self.location.start.line, self.location.start.column))
    }

    /// Human-readable single-line summary message (without snippet formatting).
    pub fn message(&self) -> String {
        match &self.kind {
            ParseErrorKind::EmptyCommand => "empty command line".to_string(),
            ParseErrorKind::InvalidCommandName => match &self.found {
                Some(tok) => format!("invalid command name '{}'", tok),
                None => "expected command name".to_string(),
            },
            ParseErrorKind::UnterminatedString => "unterminated string literal".to_string(),
            ParseErrorKind::InvalidEscape => match &self.found {
                Some(tok) => format!("invalid escape sequence near '{}'", tok),
                None => "invalid escape sequence".to_string(),
            },
            ParseErrorKind::InvalidNumber(reason) => format!("invalid number literal: {}", reason),
            ParseErrorKind::UnexpectedToken => {
                let exp = format_expected(&self.expected);
                match (&self.found, exp) {
                    (Some(tok), Some(e)) => format!("expected {}, found '{}'", e, tok),
                    (Some(tok), None) => format!("unexpected token '{}'", tok),
                    (None, Some(e)) => format!("expected {}", e),
                    (None, None) => "unexpected token".to_string(),
                }
            }
            ParseErrorKind::UnexpectedEof => match format_expected(&self.expected) {
                Some(e) => format!("unexpected end of input, expected {}", e),
                None => "unexpected end of input".to_string(),
            },
            ParseErrorKind::Io(err) => err.to_string(),
        }
    }

    /// Convert this error into a [`Diagnostic`] for rich rendering.
    pub fn to_diagnostic(&self) -> Diagnostic {
        let mut diag =
            Diagnostic::new(self.kind.title(), self.message()).with_location(self.location.clone());

        if let Some(ref snippet) = self.snippet {
            let inline = format_expected(&self.expected).map(|e| format!("expected {}", e));
            diag = diag
                .with_snippet(
                    snippet.clone(),
                    self.snippet_base_offset,
                    self.snippet_start_line,
                )
                .with_label(DiagnosticLabel::primary(self.location.span, inline));
        }

        for ctx in &self.context {
            diag = diag.with_note(ctx.clone());
        }

        diag
    }
}

fn format_expected(expected: &[String]) -> Option<String> {
    match expected.len() {
        0 => None,
        1 => Some(expected[0].clone()),
        2 => Some(format!("{} or {}", expected[0], expected[1])),
        _ => {
            let init = expected[..expected.len() - 1].join(", ");
            Some(format!("{}, or {}", init, expected[expected.len() - 1]))
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_diagnostic())
    }
}

impl std::error::Error for ParseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ParseErrorKind::Io(err) => Some(err),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_error_display_and_diagnostic() {
        let err = ParseError::empty_command("scene.koi", "#\n", 1, 0, Span::new(0, 1));
        assert_eq!(err.kind.as_str(), "empty_command");
        assert_eq!(err.message(), "empty command line");
        assert_eq!(err.position(), Some((1, 1)));
        let rendered = err.to_string();
        assert!(rendered.contains("SyntaxError: empty command line"));
        assert!(rendered.contains("--> scene.koi:1:1"));
        assert!(rendered.contains("1 │ #"));
    }

    #[test]
    fn test_parse_error_utf8_caret_alignment() {
        let snippet = "#say \"你好\" bad\n";
        let bad_off = snippet.find("bad").unwrap();
        let err = ParseError::unexpected_trailing(
            "utf8.koi",
            snippet,
            2,
            10,
            Span::new(10 + bad_off, 10 + bad_off + 3),
            "bad".into(),
        );
        assert_eq!(err.position(), Some((2, 11)));
        let rendered = err.to_string();
        assert!(rendered.contains("utf8.koi:2:11"));
        assert!(rendered.contains("^^^"));
    }
}
