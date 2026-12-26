//! Core AST, source span, and diagnostic types for KoiLang.
//!
//! `koiast` is a lightweight, parser-independent crate containing:
//! - Source location primitives ([`Span`], [`LineCol`], [`SourceLocation`], [`LineIndex`], [`Spanned`])
//! - Semantic command structures ([`Value`], [`CompositeValue`], [`Parameter`], [`Command`])
//! - Spanned AST nodes ([`AstCommand`], [`SpannedParameter`], [`SpannedCompositeValue`])
//! - Unified diagnostic rendering ([`Diagnostic`], [`DiagnosticLabel`])

pub mod ast;
pub mod command;
pub mod diagnostic;
pub mod span;

pub use ast::{AstCommand, SpannedCompositeValue, SpannedParameter};
pub use command::{Command, CompositeValue, Parameter, Value};
pub use diagnostic::{Diagnostic, DiagnosticLabel};
pub use span::{LineCol, LineIndex, SourceLocation, Span, Spanned};
