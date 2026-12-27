//! KoiLang parser module.
//!
//! Produces spanned [`AstCommand`] nodes (or span-free [`Command`]s) with
//! exact byte spans and 1-based line/character-column locations.

pub mod command_parser;
pub mod decode_buf_reader;
pub mod error;
pub mod input;
mod nom_error;
mod span_input;

pub use error::{ParseError, ParseErrorKind, ParseResult};
pub use input::{BufReadWrapper, FileInputSource, StringInputSource, TextInputSource};
use koiast::{AstCommand, Command, LineIndex, Span, Spanned, SpannedParameter, Value};

use input::Input;
use nom_error::{NomErrorNode, reduce_nom_error};
use span_input::SpanInput;

/// Reverse the writer's newline escaping for `@text` / `@annotation` content.
fn unescape_text_newlines(s: &str) -> String {
    s.replace("\\\n", "\n")
}

/// Configuration for the KoiLang parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParserConfig {
    /// Minimum `#` characters required to identify a command line.
    pub command_threshold: usize,
    /// If `true`, annotation lines are skipped instead of emitted as `@annotation`.
    pub skip_annotations: bool,
    /// If `true`, numeric command names (e.g. `#123`) are converted to `@number`.
    pub convert_number_command: bool,
    /// If `true`, leading whitespace is preserved in `@text` and `@annotation` content.
    pub preserve_indent: bool,
    /// If `true`, empty lines are emitted as empty `@text` commands.
    pub preserve_empty_lines: bool,
}

impl Default for ParserConfig {
    fn default() -> Self {
        Self {
            command_threshold: 1,
            skip_annotations: false,
            convert_number_command: true,
            preserve_indent: false,
            preserve_empty_lines: false,
        }
    }
}

impl ParserConfig {
    /// Create a new parser configuration.
    pub fn new(
        threshold: usize,
        skip_annotations: bool,
        convert_number_command: bool,
        preserve_indent: bool,
        preserve_empty_lines: bool,
    ) -> Self {
        Self {
            command_threshold: threshold,
            skip_annotations,
            convert_number_command,
            preserve_indent,
            preserve_empty_lines,
        }
    }

    /// Set the command threshold.
    pub fn with_command_threshold(mut self, threshold: usize) -> Self {
        self.command_threshold = threshold;
        self
    }

    /// Set whether to skip annotation lines.
    pub fn with_skip_annotations(mut self, skip: bool) -> Self {
        self.skip_annotations = skip;
        self
    }

    /// Set whether to convert numeric command names to `@number`.
    pub fn with_convert_number_command(mut self, convert: bool) -> Self {
        self.convert_number_command = convert;
        self
    }

    /// Set whether to preserve leading indentation in text/annotations.
    pub fn with_preserve_indent(mut self, preserve: bool) -> Self {
        self.preserve_indent = preserve;
        self
    }

    /// Set whether to emit empty lines as empty `@text` commands.
    pub fn with_preserve_empty_lines(mut self, preserve: bool) -> Self {
        self.preserve_empty_lines = preserve;
        self
    }
}

/// Core streaming KoiLang parser producing spanned [`AstCommand`] nodes.
pub struct Parser<T: TextInputSource> {
    input: Input<T>,
    config: ParserConfig,
}

impl<T: TextInputSource> Parser<T> {
    /// Create a new parser with the given input source and configuration.
    pub fn new(input_source: T, config: ParserConfig) -> Self {
        Self {
            input: Input::new(input_source),
            config,
        }
    }

    /// Parse the next command as a span-free semantic [`Command`].
    pub fn next_command(&mut self) -> ParseResult<Option<Command>> {
        self.next_ast().map(|opt| opt.map(AstCommand::into_command))
    }

    /// Parse the next command as a full [`AstCommand`] retaining exact byte spans,
    /// line/column location, and raw logical line text.
    pub fn next_ast(&mut self) -> ParseResult<Option<AstCommand>> {
        loop {
            let line = match self.input.next_line() {
                Ok(Some(line)) => line,
                Ok(None) => return Ok(None),
                Err(e) => {
                    return Err(ParseError::io(
                        e,
                        self.input.as_ref().source_name(),
                        self.input.line_number,
                        self.input.byte_offset,
                    ));
                }
            };

            let filename = self.input.as_ref().source_name();
            let line_text = line.text;
            let base_offset = line.base_offset;
            let start_line = line.start_line;

            // Compute trimmed bounds without allocating.
            let line_no_nl = line_text.trim_end_matches(['\r', '\n']);
            let trimmed_start_str = line_text.trim_start();
            let leading_ws = line_text.len() - trimmed_start_str.len();
            let trimmed = trimmed_start_str.trim_end();

            if trimmed.is_empty() {
                if self.config.preserve_empty_lines {
                    let content = if self.config.preserve_indent {
                        unescape_text_newlines(&line_text)
                            .trim_end_matches(['\r', '\n'])
                            .to_string()
                    } else {
                        String::new()
                    };
                    let span = Span::new(base_offset, base_offset + line_no_nl.len());
                    let index = LineIndex::new(&line_text);
                    let location =
                        index.location(filename, &line_text, start_line, base_offset, span);
                    return Ok(Some(AstCommand {
                        name: Spanned::new("@text".to_string(), span),
                        params: vec![SpannedParameter::Basic(Spanned::new(
                            Value::String(content),
                            span,
                        ))],
                        span,
                        location,
                        raw_text: line_text,
                        snippet_base_offset: base_offset,
                    }));
                }
                continue;
            }

            let hash_count = trimmed.bytes().take_while(|&b| b == b'#').count();

            if hash_count < self.config.command_threshold {
                let unescaped = unescape_text_newlines(&line_text);
                let text_content = if self.config.preserve_indent {
                    unescaped.trim_end().to_string()
                } else {
                    unescaped.trim().to_string()
                };
                let (content_start, content_end) = if self.config.preserve_indent {
                    (base_offset, base_offset + line_no_nl.trim_end().len())
                } else {
                    (
                        base_offset + leading_ws,
                        base_offset + leading_ws + trimmed.len(),
                    )
                };
                let span = Span::new(content_start, content_end);
                let index = LineIndex::new(&line_text);
                let location = index.location(filename, &line_text, start_line, base_offset, span);
                return Ok(Some(AstCommand {
                    name: Spanned::new("@text".to_string(), span),
                    params: vec![SpannedParameter::Basic(Spanned::new(
                        Value::String(text_content),
                        span,
                    ))],
                    span,
                    location,
                    raw_text: line_text,
                    snippet_base_offset: base_offset,
                }));
            } else if hash_count > self.config.command_threshold {
                if self.config.skip_annotations {
                    continue;
                }
                let unescaped = unescape_text_newlines(&line_text);
                let annotation_content = if self.config.preserve_indent {
                    unescaped.trim_end().to_string()
                } else {
                    unescaped
                        .trim()
                        .get(hash_count..)
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                let full_span = Span::new(
                    base_offset + leading_ws,
                    base_offset + leading_ws + trimmed.len(),
                );
                let after_hashes = &trimmed[hash_count..];
                let content_ws = after_hashes.len() - after_hashes.trim_start().len();
                let content_span = if self.config.preserve_indent {
                    Span::new(base_offset, base_offset + line_no_nl.trim_end().len())
                } else {
                    Span::new(
                        base_offset + leading_ws + hash_count + content_ws,
                        base_offset + leading_ws + trimmed.len(),
                    )
                };
                let index = LineIndex::new(&line_text);
                let location =
                    index.location(filename, &line_text, start_line, base_offset, full_span);
                return Ok(Some(AstCommand {
                    name: Spanned::new("@annotation".to_string(), full_span),
                    params: vec![SpannedParameter::Basic(Spanned::new(
                        Value::String(annotation_content),
                        content_span,
                    ))],
                    span: full_span,
                    location,
                    raw_text: line_text,
                    snippet_base_offset: base_offset,
                }));
            } else {
                // hash_count == self.config.command_threshold
                let full_start = base_offset + leading_ws;
                let cmd_rel_start = leading_ws + hash_count;
                let cmd_rel_end = leading_ws + trimmed.len();
                let cmd_slice = &line_text[cmd_rel_start..cmd_rel_end];

                if cmd_slice.is_empty() {
                    return Err(ParseError::empty_command(
                        &filename,
                        &line_text,
                        start_line,
                        base_offset,
                        Span::new(full_start, base_offset + cmd_rel_end),
                    ));
                }

                let span_input = SpanInput::new(cmd_slice, base_offset + cmd_rel_start);
                match command_parser::parse_command_line::<NomErrorNode<'_>>(span_input) {
                    Ok((rest, (mut name, mut params))) => {
                        if !rest.as_str().is_empty() {
                            return Err(ParseError::unexpected_trailing(
                                &filename,
                                &line_text,
                                start_line,
                                base_offset,
                                rest.span(),
                                rest.as_str().to_string(),
                            ));
                        }

                        if self.config.convert_number_command
                            && let Ok(num) = name.node.parse::<i64>()
                        {
                            let num_span = name.span;
                            params.insert(
                                0,
                                SpannedParameter::Basic(Spanned::new(Value::Int(num), num_span)),
                            );
                            name = Spanned::new("@number".to_string(), num_span);
                        }

                        let full_span = Span::new(full_start, base_offset + cmd_rel_end);
                        let index = LineIndex::new(&line_text);
                        let location = index.location(
                            filename,
                            &line_text,
                            start_line,
                            base_offset,
                            full_span,
                        );
                        return Ok(Some(AstCommand {
                            name,
                            params,
                            span: full_span,
                            location,
                            raw_text: line_text,
                            snippet_base_offset: base_offset,
                        }));
                    }
                    Err(nom::Err::Error(e)) | Err(nom::Err::Failure(e)) => {
                        return Err(reduce_nom_error(
                            &filename,
                            &line_text,
                            start_line,
                            base_offset,
                            &e,
                        ));
                    }
                    Err(nom::Err::Incomplete(_)) => {
                        return Err(ParseError::unexpected_eof(
                            &filename,
                            &line_text,
                            start_line,
                            base_offset,
                            Span::empty(base_offset + cmd_rel_end),
                            "command",
                        ));
                    }
                }
            }
        }
    }

    /// Process all commands using a callback returning `Ok(true)` to continue or `Ok(false)` to stop.
    pub fn process_with<F, E>(&mut self, mut handler: F) -> Result<bool, E>
    where
        F: FnMut(Command) -> Result<bool, E>,
        E: From<Box<ParseError>>,
    {
        loop {
            match self.next_command() {
                Ok(Some(command)) => {
                    if !handler(command)? {
                        return Ok(false);
                    }
                }
                Ok(None) => return Ok(true),
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Return the 1-based physical line number currently reached by the parser.
    pub fn current_line(&self) -> usize {
        self.input.line_number
    }
}

impl<T: TextInputSource> AsRef<T> for Parser<T> {
    fn as_ref(&self) -> &T {
        &self.input.source
    }
}

impl<T: TextInputSource> AsMut<T> for Parser<T> {
    fn as_mut(&mut self) -> &mut T {
        &mut self.input.source
    }
}

impl<T: TextInputSource> Iterator for Parser<T> {
    type Item = ParseResult<Command>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.next_command() {
            Ok(Some(cmd)) => Some(Ok(cmd)),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use koiast::{LineCol, Parameter};

    #[test]
    fn test_parser_config_defaults() {
        let config = ParserConfig::default();
        assert_eq!(config.command_threshold, 1);
        assert!(!config.skip_annotations);
        assert!(config.convert_number_command);
        assert!(!config.preserve_indent);
        assert!(!config.preserve_empty_lines);
    }

    #[test]
    fn test_next_ast_spans_and_locations() {
        let src = "#greet \"Alice\" age(20)\nHello world\n## note\n";
        let mut parser = Parser::new(StringInputSource::new(src), ParserConfig::default());

        let c1 = parser.next_ast().unwrap().unwrap();
        assert_eq!(c1.name(), "greet");
        assert_eq!(&src[c1.name_span().start..c1.name_span().end], "greet");
        assert_eq!(c1.location.start, LineCol::new(1, 1));
        assert_eq!(
            &src[c1.arg_span(0).unwrap().start..c1.arg_span(0).unwrap().end],
            "\"Alice\""
        );
        assert_eq!(
            &src[c1.kwarg_span("age").unwrap().start..c1.kwarg_span("age").unwrap().end],
            "age(20)"
        );

        let c2 = parser.next_ast().unwrap().unwrap();
        assert_eq!(c2.name(), "@text");
        assert_eq!(c2.location.start, LineCol::new(2, 1));
        assert_eq!(c2.to_command(), Command::new_text("Hello world"));

        let c3 = parser.next_ast().unwrap().unwrap();
        assert_eq!(c3.name(), "@annotation");
        assert_eq!(c3.location.start, LineCol::new(3, 1));
        assert_eq!(c3.to_command(), Command::new_annotation("note"));

        assert!(parser.next_ast().unwrap().is_none());
    }

    #[test]
    fn test_multiline_continuation_spans_and_error() {
        let src = "#draw \\\n  pos(x: 1,\\\n      y: 2)\n";
        let mut parser = Parser::new(StringInputSource::new(src), ParserConfig::default());
        let ast = parser.next_ast().unwrap().unwrap();
        assert_eq!(ast.location.start, LineCol::new(1, 1));
        assert_eq!(ast.location.end.line, 3);
        let pos_span = ast.kwarg_span("pos").unwrap();
        let pos_loc = ast.location_of(pos_span);
        assert_eq!(pos_loc.start, LineCol::new(2, 3));
        assert_eq!(pos_loc.end, LineCol::new(3, 12));

        // Syntax error on line 2 of continuation
        let bad = "#draw \\\n  color(1, 2 3)\n";
        let mut bad_parser = Parser::new(StringInputSource::new(bad), ParserConfig::default());
        let err = bad_parser.next_ast().unwrap_err();
        assert_eq!(err.location.start.line, 2);
        assert_eq!(err.found.as_deref(), Some("3"));
        let display = err.to_string();
        assert!(display.contains("2 │   color(1, 2 3)"));
    }

    #[test]
    fn test_number_command_ast_and_span() {
        let src = "#114 extra\n";
        let mut parser = Parser::new(StringInputSource::new(src), ParserConfig::default());
        let ast = parser.next_ast().unwrap().unwrap();
        assert_eq!(ast.name(), "@number");
        assert_eq!(&src[ast.name_span().start..ast.name_span().end], "114");
        assert_eq!(
            ast.into_command(),
            Command::new_number(114, vec![Parameter::from("extra")])
        );
    }

    #[test]
    fn test_invalid_number_preserves_reason() {
        let src = "#cmd 99999999999999999999999999999\n";
        let mut parser = Parser::new(StringInputSource::new(src), ParserConfig::default());
        let err = parser.next_ast().unwrap_err();
        assert!(
            matches!(err.kind, ParseErrorKind::InvalidNumber(_)),
            "got {:?}",
            err.kind
        );
        assert!(err.message().contains("invalid number literal"));
    }

    #[test]
    fn test_unterminated_string_error() {
        let src = "#say \"hello\n";
        let mut parser = Parser::new(StringInputSource::new(src), ParserConfig::default());
        let err = parser.next_ast().unwrap_err();
        assert!(matches!(err.kind, ParseErrorKind::UnterminatedString));
        assert!(err.message().contains("unterminated string"));
    }

    #[test]
    fn test_preserve_empty_lines_and_skip_annotations() {
        let src = "#a\n\n## skip\n#b\n";
        let cfg = ParserConfig::default()
            .with_preserve_empty_lines(true)
            .with_skip_annotations(true);
        let mut parser = Parser::new(StringInputSource::new(src), cfg);
        let c1 = parser.next_ast().unwrap().unwrap();
        assert_eq!(c1.name(), "a");
        assert_eq!(c1.location.start.line, 1);

        let c2 = parser.next_ast().unwrap().unwrap();
        assert_eq!(c2.name(), "@text");
        assert_eq!(c2.location.start.line, 2);

        let c3 = parser.next_ast().unwrap().unwrap();
        assert_eq!(c3.name(), "b");
        assert_eq!(c3.location.start.line, 4);
    }

    #[test]
    fn test_preserve_empty_lines_with_preserve_indent() {
        let src = "    \n\t  \r\n\n    hello\n";

        let cfg_with_indent = ParserConfig::default()
            .with_preserve_empty_lines(true)
            .with_preserve_indent(true);
        let mut p1 = Parser::new(StringInputSource::new(src), cfg_with_indent);

        let l1 = p1.next_ast().unwrap().unwrap();
        assert_eq!(l1.name(), "@text");
        assert_eq!(l1.to_command().params()[0], Parameter::from("    "));
        assert_eq!(l1.span, Span::new(0, 4));

        let l2 = p1.next_ast().unwrap().unwrap();
        assert_eq!(l2.name(), "@text");
        assert_eq!(l2.to_command().params()[0], Parameter::from("\t  "));

        let l3 = p1.next_ast().unwrap().unwrap();
        assert_eq!(l3.name(), "@text");
        assert_eq!(l3.to_command().params()[0], Parameter::from(""));

        let l4 = p1.next_ast().unwrap().unwrap();
        assert_eq!(l4.name(), "@text");
        assert_eq!(l4.to_command().params()[0], Parameter::from("    hello"));
        assert!(p1.next_ast().unwrap().is_none());

        // Without preserve_indent, whitespace-only lines collapse to empty string.
        let cfg_without_indent = ParserConfig::default()
            .with_preserve_empty_lines(true)
            .with_preserve_indent(false);
        let mut p2 = Parser::new(StringInputSource::new("    \n"), cfg_without_indent);
        let w1 = p2.next_ast().unwrap().unwrap();
        assert_eq!(w1.name(), "@text");
        assert_eq!(w1.to_command().params()[0], Parameter::from(""));
    }
}
