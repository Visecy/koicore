//! Source span and line/column location primitives for KoiLang.

use std::fmt;
use std::ops::Deref;

/// Half-open UTF-8 byte range `[start, end)` within a source document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Span {
    /// Inclusive start byte offset.
    pub start: usize,
    /// Exclusive end byte offset.
    pub end: usize,
}

impl Span {
    /// Create a new byte span `[start, end)`.
    #[inline]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Create an empty (point) span at `offset`.
    #[inline]
    pub const fn empty(offset: usize) -> Self {
        Self {
            start: offset,
            end: offset,
        }
    }

    /// Byte length covered by this span.
    #[inline]
    pub const fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Returns `true` if `start >= end`.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    /// Merge two spans into the smallest span covering both.
    #[inline]
    pub const fn merge(self, other: Self) -> Self {
        let start = if self.start < other.start {
            self.start
        } else {
            other.start
        };
        let end = if self.end > other.end {
            self.end
        } else {
            other.end
        };
        Self { start, end }
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// 1-based line number and 1-based UTF-8 character column number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LineCol {
    /// 1-based line number.
    pub line: usize,
    /// 1-based UTF-8 character column.
    pub column: usize,
}

impl LineCol {
    /// Create a new 1-based `(line, column)` location.
    #[inline]
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

impl Default for LineCol {
    fn default() -> Self {
        Self { line: 1, column: 1 }
    }
}

impl fmt::Display for LineCol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// Complete human-readable and byte-accurate source location.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SourceLocation {
    /// Source filename or logical identifier (e.g. `"main.koi"` or `"<string>"`).
    pub filename: String,
    /// Exact byte span in the source document.
    pub span: Span,
    /// 1-based starting line and character column.
    pub start: LineCol,
    /// 1-based ending line and character column (exclusive).
    pub end: LineCol,
}

impl SourceLocation {
    /// Construct a new [`SourceLocation`].
    pub fn new(filename: impl Into<String>, span: Span, start: LineCol, end: LineCol) -> Self {
        Self {
            filename: filename.into(),
            span,
            start,
            end,
        }
    }

    /// Construct a point location at `line:column` with an empty byte span.
    pub fn point(filename: impl Into<String>, offset: usize, line: usize, column: usize) -> Self {
        let pos = LineCol::new(line, column);
        Self {
            filename: filename.into(),
            span: Span::empty(offset),
            start: pos,
            end: pos,
        }
    }
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}",
            self.filename, self.start.line, self.start.column
        )
    }
}

/// Wrapper pairing an AST node with its exact source [`Span`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Spanned<T> {
    /// The wrapped syntax node.
    pub node: T,
    /// Exact byte span of the node.
    pub span: Span,
}

impl<T> Spanned<T> {
    /// Wrap a node with a byte span.
    #[inline]
    pub const fn new(node: T, span: Span) -> Self {
        Self { node, span }
    }

    /// Transform the wrapped node while preserving its span.
    #[inline]
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Spanned<U> {
        Spanned {
            node: f(self.node),
            span: self.span,
        }
    }

    /// Consume the wrapper and return the inner node.
    #[inline]
    pub fn into_inner(self) -> T {
        self.node
    }
}

impl<T> Deref for Spanned<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.node
    }
}

impl<T> AsRef<T> for Spanned<T> {
    #[inline]
    fn as_ref(&self) -> &T {
        &self.node
    }
}

/// Fast byte-offset to 1-based `(line, char_column)` lookup index over a text slice.
#[derive(Debug, Clone)]
pub struct LineIndex {
    /// Byte offsets where each line begins (always starts with `0`).
    line_starts: Vec<usize>,
}

impl LineIndex {
    /// Build a line index over `text`.
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Self { line_starts }
    }

    /// Number of lines indexed.
    #[inline]
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Return the byte start offset of the 0-based line index.
    #[inline]
    pub fn line_start(&self, line_idx: usize) -> Option<usize> {
        self.line_starts.get(line_idx).copied()
    }

    /// Return the slice of text (without trailing `\r`/`\n`) for the 0-based line index.
    pub fn line_text<'a>(&self, text: &'a str, line_idx: usize) -> Option<&'a str> {
        let start = *self.line_starts.get(line_idx)?;
        let end = self
            .line_starts
            .get(line_idx + 1)
            .copied()
            .unwrap_or(text.len());
        let raw = text.get(start..end).unwrap_or("");
        Some(raw.trim_end_matches(['\r', '\n']))
    }

    /// Convert a byte offset relative to `text` into a 1-based [`LineCol`] (character column).
    pub fn line_col(&self, text: &str, rel_byte_offset: usize) -> LineCol {
        let clamped = clamp_to_char_boundary(text, rel_byte_offset.min(text.len()));
        let line_idx = match self.line_starts.binary_search(&clamped) {
            Ok(idx) => idx,
            Err(idx) => idx.saturating_sub(1),
        };
        let line_start = self.line_starts.get(line_idx).copied().unwrap_or(0);
        let col = match text.get(line_start..clamped) {
            Some(prefix) => prefix.chars().count() + 1,
            None => {
                let safe_start = clamp_to_char_boundary(text, line_start.min(clamped));
                text.get(safe_start..clamped)
                    .map(|s| s.chars().count() + 1)
                    .unwrap_or(1)
            }
        };
        LineCol::new(line_idx + 1, col)
    }

    /// Map a document-level [`Span`] falling inside a snippet starting at
    /// `(base_line, base_offset)` into a complete [`SourceLocation`].
    pub fn location(
        &self,
        filename: impl Into<String>,
        snippet: &str,
        base_line: usize,
        base_offset: usize,
        span: Span,
    ) -> SourceLocation {
        let rel_start = span.start.saturating_sub(base_offset);
        let rel_end = span.end.saturating_sub(base_offset);
        let mut start = self.line_col(snippet, rel_start);
        let mut end = self.line_col(snippet, rel_end);
        let line_delta = base_line.saturating_sub(1);
        start.line = start.line.saturating_add(line_delta);
        end.line = end.line.saturating_add(line_delta);
        SourceLocation::new(filename, span, start, end)
    }
}

fn clamp_to_char_boundary(text: &str, mut offset: usize) -> usize {
    if offset > text.len() {
        offset = text.len();
    }
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_line_index_ascii_and_utf8() {
        let text = "#say \"你好\" 42\n#next ok";
        let idx = LineIndex::new(text);

        // '#' at byte 0 -> line 1, col 1
        assert_eq!(idx.line_col(text, 0), LineCol::new(1, 1));
        // '4' in "42": `#say "` (6 bytes, 6 chars) + `你好` (6 bytes, 2 chars) + `" ` (2 bytes, 2 chars) = byte 14, char 10 -> col 11
        let offset_42 = text.find("42").unwrap();
        assert_eq!(idx.line_col(text, offset_42), LineCol::new(1, 11));

        // Second line '#'
        let offset_next = text.find("#next").unwrap();
        assert_eq!(idx.line_col(text, offset_next), LineCol::new(2, 1));
    }

    #[test]
    fn test_line_index_location_with_base() {
        let snippet = "#draw pos(\\\n  x: 10)";
        let idx = LineIndex::new(snippet);
        let base_offset = 100;
        let x_off = snippet.find("x: 10").unwrap();
        let loc = idx.location(
            "scene.koi",
            snippet,
            5,
            base_offset,
            Span::new(base_offset + x_off, base_offset + x_off + 5),
        );
        assert_eq!(loc.filename, "scene.koi");
        assert_eq!(loc.start, LineCol::new(6, 3));
        assert_eq!(loc.end, LineCol::new(6, 8));
        assert_eq!(loc.to_string(), "scene.koi:6:3");
    }

    #[test]
    fn test_line_index_defensive_boundaries() {
        // Mismatched text where a cached line_start lands inside a multibyte UTF-8 char
        let idx = LineIndex::new("a\nbcd");
        let mismatched = "你好";
        let lc = idx.line_col(mismatched, 4);
        assert!(lc.line >= 1 && lc.column >= 1);

        // Extreme base_line does not overflow
        let loc = idx.location("max.koi", "a\nbcd", usize::MAX, 0, Span::new(2, 5));
        assert_eq!(loc.start.line, usize::MAX);
    }
}
