//! Private `nom` error tree collector and reducer.
//!
//! Collects nom parse failures internally during command parsing, then reduces
//! the tree at the deepest failure offset into a flat, user-facing [`ParseError`].

use crate::parser::error::{ParseError, ParseErrorKind};
use crate::parser::span_input::SpanInput;
use koiast::{LineIndex, Span};
use nom::error::{ContextError, ErrorKind, FromExternalError, ParseError as NomParseError};
use std::fmt::Display;

#[derive(Clone, Debug, Eq, PartialEq)]
enum NomErrorKind {
    Context(&'static str),
    Char(char),
    Nom(ErrorKind),
    External(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct NomErrorNode<'a> {
    offset: usize,
    remaining: &'a str,
    kind: NomErrorKind,
    children: Vec<NomErrorNode<'a>>,
}

impl<'a> NomParseError<SpanInput<'a>> for NomErrorNode<'a> {
    fn from_error_kind(input: SpanInput<'a>, kind: ErrorKind) -> Self {
        Self {
            offset: input.offset(),
            remaining: input.as_str(),
            kind: NomErrorKind::Nom(kind),
            children: Vec::new(),
        }
    }

    fn append(input: SpanInput<'a>, kind: ErrorKind, mut other: Self) -> Self {
        match (kind, &other.kind) {
            (ErrorKind::Alt, NomErrorKind::Nom(ErrorKind::Alt)) => {
                other.offset = input.offset();
                other.remaining = input.as_str();
                other
            }
            _ => {
                other.children.push(Self::from_error_kind(input, kind));
                other
            }
        }
    }

    fn from_char(input: SpanInput<'a>, c: char) -> Self {
        Self {
            offset: input.offset(),
            remaining: input.as_str(),
            kind: NomErrorKind::Char(c),
            children: Vec::new(),
        }
    }

    fn or(mut self, mut other: Self) -> Self {
        match (&self.kind, &other.kind) {
            (NomErrorKind::Nom(ErrorKind::Alt), NomErrorKind::Nom(ErrorKind::Alt)) => {
                self.children.extend(other.children);
                self
            }
            (NomErrorKind::Nom(ErrorKind::Alt), _) => {
                self.children.push(other);
                self
            }
            (_, NomErrorKind::Nom(ErrorKind::Alt)) => {
                other.children.push(self);
                other
            }
            _ => Self {
                offset: self.offset,
                remaining: self.remaining,
                kind: NomErrorKind::Nom(ErrorKind::Alt),
                children: vec![self, other],
            },
        }
    }
}

impl<'a> ContextError<SpanInput<'a>> for NomErrorNode<'a> {
    fn add_context(input: SpanInput<'a>, ctx: &'static str, other: Self) -> Self {
        Self {
            offset: input.offset(),
            remaining: input.as_str(),
            kind: NomErrorKind::Context(ctx),
            children: vec![other],
        }
    }
}

impl<'a, E: Display> FromExternalError<SpanInput<'a>, E> for NomErrorNode<'a> {
    fn from_external_error(input: SpanInput<'a>, _kind: ErrorKind, e: E) -> Self {
        Self {
            offset: input.offset(),
            remaining: input.as_str(),
            kind: NomErrorKind::External(e.to_string()),
            children: Vec::new(),
        }
    }
}

struct FailureLeaf<'a> {
    offset: usize,
    remaining: &'a str,
    kind: &'a NomErrorKind,
    contexts: Vec<&'static str>,
}

fn collect_leaves<'a>(
    node: &'a NomErrorNode<'a>,
    ctx_stack: &mut Vec<&'static str>,
    out: &mut Vec<FailureLeaf<'a>>,
) {
    let pushed = if let NomErrorKind::Context(c) = node.kind {
        ctx_stack.push(c);
        true
    } else {
        false
    };

    if node.children.is_empty() {
        out.push(FailureLeaf {
            offset: node.offset,
            remaining: node.remaining,
            kind: &node.kind,
            contexts: ctx_stack.clone(),
        });
    } else {
        for child in &node.children {
            collect_leaves(child, ctx_stack, out);
        }
    }

    if pushed {
        ctx_stack.pop();
    }
}

fn push_unique(vec: &mut Vec<String>, item: String) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

fn describe_context(ctx: &str) -> String {
    match ctx {
        "command_name" => "command name".into(),
        "parameter" => "parameter".into(),
        "composite_parameter" => "composite parameter".into(),
        "basic_value" => "value".into(),
        "string" => "string literal".into(),
        "escape" => "escape sequence".into(),
        "integer" => "integer".into(),
        "float" => "float".into(),
        "literal" => "identifier".into(),
        "boolean" => "boolean".into(),
        "list" => "list".into(),
        "dictionary" => "dictionary".into(),
        other => other.replace('_', " "),
    }
}

fn extract_found_token(remaining: &str) -> (Option<String>, usize) {
    if remaining.is_empty() {
        return (None, 0);
    }
    let trimmed = remaining.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return (None, 0);
    }
    // Highlight up to the next whitespace or delimiter, or at least one UTF-8 char.
    let mut end = 0;
    for (idx, ch) in trimmed.char_indices() {
        if idx > 0 && (ch.is_whitespace() || matches!(ch, '(' | ')' | ',' | ':')) {
            break;
        }
        end = idx + ch.len_utf8();
        if idx == 0 && matches!(ch, '(' | ')' | ',' | ':') {
            break;
        }
    }
    let tok = trimmed.get(..end).unwrap_or(trimmed);
    (Some(tok.to_string()), tok.len())
}

/// Reduce a `NomErrorNode` tree into a flat, user-facing [`ParseError`].
pub(crate) fn reduce_nom_error(
    filename: &str,
    snippet: &str,
    base_line: usize,
    base_offset: usize,
    root: &NomErrorNode<'_>,
) -> Box<ParseError> {
    let mut leaves = Vec::new();
    let mut ctx_stack = Vec::new();
    collect_leaves(root, &mut ctx_stack, &mut leaves);

    // If any branch produced an external parse error (e.g. integer overflow), prefer it
    // over deeper speculative branches (like float looking for '.' at end of digits).
    let external_leaf = leaves
        .iter()
        .find(|l| matches!(l.kind, NomErrorKind::External(_)));

    let (target_offset, deepest): (usize, Vec<&FailureLeaf<'_>>) = if let Some(ext) = external_leaf
    {
        (ext.offset, vec![ext])
    } else {
        let max_offset = leaves.iter().map(|l| l.offset).max().unwrap_or(root.offset);
        let list = leaves.iter().filter(|l| l.offset == max_offset).collect();
        (max_offset, list)
    };

    let remaining = deepest
        .first()
        .map(|l| l.remaining)
        .unwrap_or(root.remaining);
    let (found, found_len) = extract_found_token(remaining);

    let mut expected = Vec::new();
    let mut external_msg: Option<String> = None;
    let mut in_string = false;
    let mut in_escape = false;
    let mut in_command_name = false;
    let mut best_contexts: Vec<&'static str> = Vec::new();

    for leaf in &deepest {
        if leaf.contexts.len() > best_contexts.len() {
            best_contexts = leaf.contexts.clone();
        }
        if leaf.contexts.contains(&"string") {
            in_string = true;
        }
        if leaf.contexts.contains(&"escape") {
            in_escape = true;
        }
        if leaf.contexts.contains(&"command_name") {
            in_command_name = true;
        }

        match leaf.kind {
            NomErrorKind::External(msg) => {
                if external_msg.is_none() {
                    external_msg = Some(msg.clone());
                }
            }
            NomErrorKind::Char(c) => {
                push_unique(&mut expected, format!("'{}'", c));
            }
            NomErrorKind::Context(c) => {
                push_unique(&mut expected, describe_context(c));
            }
            NomErrorKind::Nom(_) => {
                if let Some(&last_ctx) = leaf.contexts.last() {
                    push_unique(&mut expected, describe_context(last_ctx));
                }
            }
        }
    }

    let kind = if let Some(msg) = external_msg {
        ParseErrorKind::InvalidNumber(msg)
    } else if in_escape {
        ParseErrorKind::InvalidEscape
    } else if in_string && found.is_none() {
        expected.clear();
        expected.push("'\"'".into());
        ParseErrorKind::UnterminatedString
    } else if in_command_name {
        ParseErrorKind::InvalidCommandName
    } else if found.is_none() {
        ParseErrorKind::UnexpectedEof
    } else {
        ParseErrorKind::UnexpectedToken
    };

    let context: Vec<String> = best_contexts
        .iter()
        .map(|c| format!("while parsing {}", describe_context(c)))
        .collect();

    let span = Span::new(target_offset, target_offset + found_len);
    let line_index = LineIndex::new(snippet);
    let location = line_index.location(filename, snippet, base_line, base_offset, span);

    Box::new(ParseError {
        kind,
        location,
        snippet: Some(snippet.to_string()),
        snippet_base_offset: base_offset,
        snippet_start_line: base_line,
        expected,
        found,
        context,
    })
}
