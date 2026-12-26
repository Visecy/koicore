# Phase C: `koiast` Crate, `koicore v0.3` Span/AST/Diagnostic Refactor & Wrapper Integration

**Date:** 2026-12-26
**Scope:** `koicore` (including new `koiast`, `koicore_ffi`, `koicli`), `koilang-rs`, `koilang-py`

## Goals

1. Extract a zero-heavy-dependency AST crate (`koiast`) under `koicore/crates/koiast` holding location primitives (`Span`, `LineCol`, `SourceLocation`, `LineIndex`, `Spanned<T>`), semantic command types (`Value`, `CompositeValue`, `Parameter`, `Command`), spanned AST nodes (`AstCommand`, `SpannedParameter`, `SpannedCompositeValue`), and a shared `Diagnostic` renderer.
2. Refactor `koicore` (`v0.3.0`) to produce exact byte & line/column spans directly from `nom 8.0` via a zero-copy `SpanInput<'a>` wrapper, and replace the leaky `TracebackEntry` / `ErrorInfo` tree with a flat, user-facing `ParseError` backed by `koiast::Diagnostic`.
3. Propagate `AstCommand`, parameter-level spans, real `file:line:col` call stacks, and unified diagnostics through `koicore_ffi`, `koicli`, `koilang-rs`, and `koilang-py`.
