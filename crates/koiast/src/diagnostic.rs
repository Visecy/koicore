//! Shared diagnostic representation and terminal rendering for parse and runtime errors.

use crate::span::{LineIndex, SourceLocation, Span};
use std::fmt;

/// Highlighted span inside a [`Diagnostic`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticLabel {
    /// Document byte range to highlight.
    pub span: Span,
    /// Optional inline label shown next to the carets.
    pub message: Option<String>,
    /// Primary labels render with `^`; secondary labels render with `-`.
    pub is_primary: bool,
}

impl DiagnosticLabel {
    /// Create a primary highlight label.
    pub fn primary(span: Span, message: impl Into<Option<String>>) -> Self {
        Self {
            span,
            message: message.into(),
            is_primary: true,
        }
    }

    /// Create a secondary highlight label.
    pub fn secondary(span: Span, message: impl Into<Option<String>>) -> Self {
        Self {
            span,
            message: message.into(),
            is_primary: false,
        }
    }
}

/// Structured, human-friendly diagnostic shared by parser and runtime layers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Error category title (e.g. `"SyntaxError"`, `"RuntimeError"`).
    pub title: String,
    /// Concise human-readable error message.
    pub message: String,
    /// Primary source location, if available.
    pub location: Option<SourceLocation>,
    /// Raw source snippet (typically the logical line containing the primary span).
    pub snippet: Option<String>,
    /// Document byte offset where `snippet` starts.
    pub snippet_base_offset: usize,
    /// 1-based physical line number where `snippet` starts.
    pub snippet_start_line: usize,
    /// Highlighted spans within `snippet`.
    pub labels: Vec<DiagnosticLabel>,
    /// Additional context notes (e.g. parser context, script call stack frames).
    pub notes: Vec<String>,
}

impl Diagnostic {
    /// Create a new diagnostic with title and message.
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            location: None,
            snippet: None,
            snippet_base_offset: 0,
            snippet_start_line: 1,
            labels: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Attach a primary [`SourceLocation`].
    pub fn with_location(mut self, location: SourceLocation) -> Self {
        self.location = Some(location);
        self
    }

    /// Attach a raw source snippet starting at `(start_line, base_offset)`.
    pub fn with_snippet(
        mut self,
        snippet: impl Into<String>,
        base_offset: usize,
        start_line: usize,
    ) -> Self {
        self.snippet = Some(snippet.into());
        self.snippet_base_offset = base_offset;
        self.snippet_start_line = start_line.max(1);
        self
    }

    /// Attach a highlight label.
    pub fn with_label(mut self, label: DiagnosticLabel) -> Self {
        self.labels.push(label);
        self
    }

    /// Attach a trailing note line.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.title, self.message)?;

        if let Some(ref loc) = self.location {
            write!(f, "\n  --> {}", loc)?;
        }

        if let Some(ref snippet) = self.snippet {
            let line_index = LineIndex::new(snippet);
            let max_line_no = self
                .snippet_start_line
                .saturating_add(line_index.line_count().saturating_sub(1));
            let gutter_width = max_line_no.to_string().len().max(2);

            let effective_labels: Vec<DiagnosticLabel> = if !self.labels.is_empty() {
                self.labels.clone()
            } else if let Some(ref loc) = self.location {
                vec![DiagnosticLabel::primary(loc.span, None)]
            } else {
                Vec::new()
            };

            if !effective_labels.is_empty() {
                // Determine which snippet lines intersect at least one label.
                let mut rendered_lines: Vec<usize> = Vec::new();
                for label in &effective_labels {
                    let rel_start = label.span.start.saturating_sub(self.snippet_base_offset);
                    let rel_end = label
                        .span
                        .end
                        .saturating_sub(self.snippet_base_offset)
                        .max(rel_start);
                    let start_lc = line_index.line_col(snippet, rel_start);
                    let end_lc = if rel_end > rel_start {
                        line_index.line_col(snippet, rel_end.saturating_sub(1))
                    } else {
                        start_lc
                    };
                    let first_idx = start_lc.line.saturating_sub(1);
                    let last_idx = end_lc.line.saturating_sub(1).max(first_idx);
                    for line_idx in first_idx..=last_idx {
                        if !rendered_lines.contains(&line_idx) {
                            rendered_lines.push(line_idx);
                        }
                    }
                }
                rendered_lines.sort_unstable();

                write!(f, "\n{:>width$} │", "", width = gutter_width)?;

                for &line_idx in &rendered_lines {
                    let Some(line_str) = line_index.line_text(snippet, line_idx) else {
                        continue;
                    };
                    let phys_line = self.snippet_start_line.saturating_add(line_idx);
                    write!(
                        f,
                        "\n{:>width$} │ {}",
                        phys_line,
                        line_str,
                        width = gutter_width
                    )?;

                    let line_char_len = line_str.chars().count();
                    for label in &effective_labels {
                        let rel_start = label.span.start.saturating_sub(self.snippet_base_offset);
                        let rel_end = label
                            .span
                            .end
                            .saturating_sub(self.snippet_base_offset)
                            .max(rel_start);
                        let start_lc = line_index.line_col(snippet, rel_start);
                        let end_lc = line_index.line_col(snippet, rel_end);

                        let start_line_idx = start_lc.line.saturating_sub(1);
                        let end_line_idx = if rel_end > rel_start
                            && end_lc.column == 1
                            && end_lc.line > start_lc.line
                        {
                            end_lc.line.saturating_sub(2)
                        } else {
                            end_lc.line.saturating_sub(1)
                        }
                        .max(start_line_idx);

                        if line_idx < start_line_idx || line_idx > end_line_idx {
                            continue;
                        }

                        let col_start = if line_idx == start_line_idx {
                            start_lc.column.saturating_sub(1).min(line_char_len)
                        } else {
                            0
                        };
                        let col_end = if line_idx == end_line_idx {
                            if rel_end <= rel_start {
                                col_start + 1
                            } else {
                                end_lc
                                    .column
                                    .saturating_sub(1)
                                    .max(col_start + 1)
                                    .min(line_char_len.max(col_start + 1))
                            }
                        } else {
                            line_char_len.max(col_start + 1)
                        };

                        let marker = if label.is_primary { '^' } else { '-' };
                        let pad = " ".repeat(col_start);
                        let carets = marker.to_string().repeat((col_end - col_start).max(1));
                        write!(
                            f,
                            "\n{:>width$} │ {}{}",
                            "",
                            pad,
                            carets,
                            width = gutter_width
                        )?;
                        if line_idx == end_line_idx
                            && let Some(ref msg) = label.message
                            && !msg.is_empty()
                        {
                            write!(f, " {}", msg)?;
                        }
                    }
                }
            }
        }

        for note in &self.notes {
            write!(f, "\n  = note: {}", note)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::span::LineCol;

    #[test]
    fn test_diagnostic_display_single_and_utf8() {
        let snippet = "#say \"你好\" bad";
        let bad_start = snippet.find("bad").unwrap();
        let bad_span = Span::new(bad_start, bad_start + 3);
        let loc = SourceLocation::new(
            "scene.koi",
            bad_span,
            LineCol::new(3, 11),
            LineCol::new(3, 14),
        );
        let diag = Diagnostic::new("RuntimeError", "expected Int, got String")
            .with_location(loc)
            .with_snippet(snippet, 0, 3)
            .with_label(DiagnosticLabel::primary(
                bad_span,
                Some("got String".into()),
            ))
            .with_note("stack: main.koi:1:1 -> scene.koi:3:1");

        let rendered = diag.to_string();
        assert!(rendered.contains("RuntimeError: expected Int, got String"));
        assert!(rendered.contains("--> scene.koi:3:11"));
        assert!(rendered.contains("3 │ #say \"你好\" bad"));
        // 10 spaces before ^^^ aligning under `bad`
        assert!(rendered.contains("│           ^^^ got String"));
        assert!(rendered.contains("= note: stack: main.koi:1:1 -> scene.koi:3:1"));
    }

    #[test]
    fn test_diagnostic_display_defensive_edge_cases() {
        // Inverted span across multiple lines and extreme start line must not panic.
        let diag = Diagnostic::new("Error", "inverted")
            .with_snippet("line1\nline2", 0, usize::MAX)
            .with_label(DiagnosticLabel::primary(
                Span::new(8, 2),
                Some("point".into()),
            ));
        let rendered = diag.to_string();
        assert!(rendered.contains("^ point"));

        // Empty snippet with out-of-bounds span must not panic.
        let empty = Diagnostic::new("Error", "empty")
            .with_snippet("", 0, 1)
            .with_label(DiagnosticLabel::primary(Span::new(100, 200), None));
        assert!(empty.to_string().contains("^"));
    }
}
