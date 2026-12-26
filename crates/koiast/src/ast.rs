//! Spanned AST structures produced by the KoiLang parser.
//!
//! Every parsed node carries its exact document-level [`Span`], while supporting
//! cheap conversion into span-free semantic [`Command`] / [`Parameter`] types.

use crate::command::{Command, CompositeValue, Parameter, Value};
use crate::span::{LineIndex, SourceLocation, Span, Spanned};

/// Spanned composite parameter value.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SpannedCompositeValue {
    /// Single value inside `name(value)`.
    Single(Spanned<Value>),
    /// List of values inside `name(v1, v2, ...)`.
    List(Vec<Spanned<Value>>),
    /// Dictionary entries inside `name(k1: v1, k2: v2, ...)`.
    Dict(Vec<(Spanned<String>, Spanned<Value>)>),
}

impl SpannedCompositeValue {
    /// Convert into a span-free [`CompositeValue`].
    pub fn into_composite_value(self) -> CompositeValue {
        match self {
            Self::Single(v) => CompositeValue::Single(v.node),
            Self::List(items) => CompositeValue::List(items.into_iter().map(|s| s.node).collect()),
            Self::Dict(entries) => {
                CompositeValue::Dict(entries.into_iter().map(|(k, v)| (k.node, v.node)).collect())
            }
        }
    }

    /// Clone into a span-free [`CompositeValue`].
    pub fn to_composite_value(&self) -> CompositeValue {
        match self {
            Self::Single(v) => CompositeValue::Single(v.node.clone()),
            Self::List(items) => {
                CompositeValue::List(items.iter().map(|s| s.node.clone()).collect())
            }
            Self::Dict(entries) => CompositeValue::Dict(
                entries
                    .iter()
                    .map(|(k, v)| (k.node.clone(), v.node.clone()))
                    .collect(),
            ),
        }
    }
}

/// Spanned command parameter.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SpannedParameter {
    /// Positional basic value with exact token span.
    Basic(Spanned<Value>),
    /// Named composite parameter with spans for name, value body, and full `name(...)`.
    Composite {
        /// Parameter key identifier with span.
        name: Spanned<String>,
        /// Parameter value body with span (covering the inner content or `(...)`).
        value: Spanned<SpannedCompositeValue>,
        /// Full byte span from the start of `name` through the closing `)`.
        span: Span,
    },
}

impl SpannedParameter {
    /// Return the full byte span of this parameter.
    #[inline]
    pub const fn span(&self) -> Span {
        match self {
            Self::Basic(v) => v.span,
            Self::Composite { span, .. } => *span,
        }
    }

    /// Convert into a span-free [`Parameter`].
    pub fn into_parameter(self) -> Parameter {
        match self {
            Self::Basic(v) => Parameter::Basic(v.node),
            Self::Composite { name, value, .. } => {
                Parameter::Composite(name.node, value.node.into_composite_value())
            }
        }
    }

    /// Clone into a span-free [`Parameter`].
    pub fn to_parameter(&self) -> Parameter {
        match self {
            Self::Basic(v) => Parameter::Basic(v.node.clone()),
            Self::Composite { name, value, .. } => {
                Parameter::Composite(name.node.clone(), value.node.to_composite_value())
            }
        }
    }
}

/// A parsed KoiLang command retaining exact spans, source location, and raw logical line text.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AstCommand {
    /// Command name with its exact span.
    pub name: Spanned<String>,
    /// Command parameters with exact spans.
    pub params: Vec<SpannedParameter>,
    /// Full byte span of this command.
    pub span: Span,
    /// Human-readable file + start/end line/column location.
    pub location: SourceLocation,
    /// Raw logical line text from the input source (used for diagnostics & patching).
    pub raw_text: String,
    /// Document byte offset where `raw_text` begins.
    pub snippet_base_offset: usize,
}

impl AstCommand {
    /// Command name string slice.
    #[inline]
    pub fn name(&self) -> &str {
        &self.name.node
    }

    /// Exact byte span of the command name.
    #[inline]
    pub const fn name_span(&self) -> Span {
        self.name.span
    }

    /// Exact byte span of the `index`-th positional (`Basic`) argument, if present.
    pub fn arg_span(&self, index: usize) -> Option<Span> {
        self.params
            .iter()
            .filter_map(|p| match p {
                SpannedParameter::Basic(v) => Some(v.span),
                SpannedParameter::Composite { .. } => None,
            })
            .nth(index)
    }

    /// Full byte span (`key(...)`) of the last named parameter matching `key`, if present.
    pub fn kwarg_span(&self, key: &str) -> Option<Span> {
        self.params.iter().rev().find_map(|p| match p {
            SpannedParameter::Composite { name, span, .. } if name.node == key => Some(*span),
            _ => None,
        })
    }

    /// Inner value span of the last named parameter matching `key`, if present.
    pub fn kwarg_value_span(&self, key: &str) -> Option<Span> {
        self.params.iter().rev().find_map(|p| match p {
            SpannedParameter::Composite { name, value, .. } if name.node == key => Some(value.span),
            _ => None,
        })
    }

    /// Compute the [`SourceLocation`] for any sub-span within this command's logical line.
    pub fn location_of(&self, sub_span: Span) -> SourceLocation {
        let index = LineIndex::new(&self.raw_text);
        index.location(
            self.location.filename.clone(),
            &self.raw_text,
            self.location.start.line,
            self.snippet_base_offset,
            sub_span,
        )
    }

    /// Consume this AST command and produce a span-free semantic [`Command`].
    pub fn into_command(self) -> Command {
        Command::new(
            self.name.node,
            self.params
                .into_iter()
                .map(SpannedParameter::into_parameter)
                .collect(),
        )
    }

    /// Clone this AST command into a span-free semantic [`Command`].
    pub fn to_command(&self) -> Command {
        Command::new(
            self.name.node.clone(),
            self.params
                .iter()
                .map(SpannedParameter::to_parameter)
                .collect(),
        )
    }
}

impl From<AstCommand> for Command {
    fn from(ast: AstCommand) -> Self {
        ast.into_command()
    }
}
