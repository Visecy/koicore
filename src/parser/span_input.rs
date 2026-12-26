//! Zero-allocation byte-offset-tracking input wrapper for `nom 8.0`.
//!
//! [`SpanInput`] pairs a `&'a str` slice with its starting byte offset in the
//! source document. Slicing updates the offset with O(1) integer addition and
//! performs no newline scanning on the parsing hot path.

use koiast::{Span, Spanned};
use nom::{AsBytes, Compare, CompareResult, FindSubstring, FindToken, IResult, Input, Offset};
use std::ops::Deref;
use std::str::{CharIndices, Chars};

/// A `&str` slice annotated with its starting UTF-8 byte offset in the source document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpanInput<'a> {
    slice: &'a str,
    offset: usize,
}

impl<'a> SpanInput<'a> {
    /// Create a new [`SpanInput`] starting at `offset` bytes from the document start.
    #[inline]
    pub const fn new(slice: &'a str, offset: usize) -> Self {
        Self { slice, offset }
    }

    /// Underlying string slice.
    #[inline]
    pub const fn as_str(&self) -> &'a str {
        self.slice
    }

    /// Starting byte offset of this slice in the source document.
    #[inline]
    pub const fn offset(&self) -> usize {
        self.offset
    }

    /// Full byte [`Span`] covered by this slice.
    #[inline]
    pub const fn span(&self) -> Span {
        Span::new(self.offset, self.offset + self.slice.len())
    }
}

impl<'a> Deref for SpanInput<'a> {
    type Target = str;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.slice
    }
}

impl<'a> AsRef<str> for SpanInput<'a> {
    #[inline]
    fn as_ref(&self) -> &str {
        self.slice
    }
}

impl<'a> AsBytes for SpanInput<'a> {
    #[inline]
    fn as_bytes(&self) -> &[u8] {
        self.slice.as_bytes()
    }
}

impl<'a> Offset for SpanInput<'a> {
    #[inline]
    fn offset(&self, second: &Self) -> usize {
        second.offset.saturating_sub(self.offset)
    }
}

impl<'a, 'b> Compare<&'b str> for SpanInput<'a> {
    #[inline]
    fn compare(&self, t: &'b str) -> CompareResult {
        self.slice.compare(t)
    }

    #[inline]
    fn compare_no_case(&self, t: &'b str) -> CompareResult {
        self.slice.compare_no_case(t)
    }
}

impl<'a, 'b> FindSubstring<&'b str> for SpanInput<'a> {
    #[inline]
    fn find_substring(&self, substr: &'b str) -> Option<usize> {
        self.slice.find_substring(substr)
    }
}

impl<'a> FindToken<char> for SpanInput<'a> {
    #[inline]
    fn find_token(&self, token: char) -> bool {
        self.slice.find_token(token)
    }
}

impl<'a> Input for SpanInput<'a> {
    type Item = char;
    type Iter = Chars<'a>;
    type IterIndices = CharIndices<'a>;

    #[inline]
    fn input_len(&self) -> usize {
        self.slice.len()
    }

    #[inline]
    fn take(&self, index: usize) -> Self {
        Self {
            slice: &self.slice[..index],
            offset: self.offset,
        }
    }

    #[inline]
    fn take_from(&self, index: usize) -> Self {
        Self {
            slice: &self.slice[index..],
            offset: self.offset + index,
        }
    }

    #[inline]
    fn take_split(&self, index: usize) -> (Self, Self) {
        let (prefix, suffix) = self.slice.split_at(index);
        (
            Self {
                slice: suffix,
                offset: self.offset + index,
            },
            Self {
                slice: prefix,
                offset: self.offset,
            },
        )
    }

    #[inline]
    fn position<P>(&self, predicate: P) -> Option<usize>
    where
        P: Fn(Self::Item) -> bool,
    {
        self.slice.position(predicate)
    }

    #[inline]
    fn iter_elements(&self) -> Self::Iter {
        self.slice.chars()
    }

    #[inline]
    fn iter_indices(&self) -> Self::IterIndices {
        self.slice.char_indices()
    }

    #[inline]
    fn slice_index(&self, count: usize) -> Result<usize, nom::Needed> {
        self.slice.slice_index(count)
    }
}

/// Combinator that wraps any [`nom::Parser`] over [`SpanInput`] to capture its exact [`Span`].
#[inline]
pub(crate) fn spanned<'a, O, E, P>(
    mut parser: P,
) -> impl nom::Parser<SpanInput<'a>, Output = Spanned<O>, Error = E>
where
    P: nom::Parser<SpanInput<'a>, Output = O, Error = E>,
    E: nom::error::ParseError<SpanInput<'a>>,
{
    move |input: SpanInput<'a>| -> IResult<SpanInput<'a>, Spanned<O>, E> {
        let start = input.offset();
        let (rest, node) = parser.parse(input)?;
        let end = rest.offset();
        Ok((rest, Spanned::new(node, Span::new(start, end))))
    }
}
