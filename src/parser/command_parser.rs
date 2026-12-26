//! Nom-based command parser producing spanned AST nodes directly via [`SpanInput`].

use nom::{
    IResult, Parser,
    branch::alt,
    bytes::complete::{is_not, tag, take_while, take_while_m_n, take_while1},
    character::complete::{char, digit1, multispace1},
    combinator::{cut, map, map_opt, map_res, opt, recognize, value, verify},
    error::{ContextError, FromExternalError, ParseError as NomParseError, context},
    multi::{fold_many0, many0, many1, separated_list1},
    sequence::{delimited, pair, preceded, separated_pair},
};
use std::str::FromStr;

use crate::parser::span_input::{SpanInput, spanned};
use koiast::{Span, Spanned, SpannedCompositeValue, SpannedParameter, Value};

/// Parse a Python-style escaped character: `\n`, `\t`, `\r`, `\x41`, `\u0041`, etc.
fn parse_escaped_char<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, char, E>
where
    E: NomParseError<SpanInput<'a>> + ContextError<SpanInput<'a>>,
{
    preceded(
        char('\\'),
        context(
            "escape",
            cut(alt((
                value('\n', char('n')),
                value('\r', char('r')),
                value('\t', char('t')),
                value('\x0B', char('v')),
                value('\x07', char('a')),
                value('\x08', char('b')),
                value('\x0C', char('f')),
                value('\\', char('\\')),
                value('"', char('"')),
                value('\'', char('\'')),
                preceded(
                    char('x'),
                    map_opt(
                        take_while_m_n(2, 2, |c: char| c.is_ascii_hexdigit()),
                        |hex: SpanInput<'a>| {
                            u32::from_str_radix(hex.as_str(), 16)
                                .ok()
                                .and_then(char::from_u32)
                        },
                    ),
                ),
                preceded(
                    char('u'),
                    map_opt(
                        take_while_m_n(4, 4, |c: char| c.is_ascii_hexdigit()),
                        |hex: SpanInput<'a>| {
                            u32::from_str_radix(hex.as_str(), 16)
                                .ok()
                                .and_then(char::from_u32)
                        },
                    ),
                ),
                preceded(
                    char('U'),
                    map_opt(
                        take_while_m_n(8, 8, |c: char| c.is_ascii_hexdigit()),
                        |hex: SpanInput<'a>| {
                            u32::from_str_radix(hex.as_str(), 16)
                                .ok()
                                .and_then(char::from_u32)
                        },
                    ),
                ),
                map_opt(
                    take_while_m_n(1, 3, |c: char| c.is_digit(8)),
                    |octal: SpanInput<'a>| {
                        u32::from_str_radix(octal.as_str(), 8)
                            .ok()
                            .and_then(char::from_u32)
                    },
                ),
            ))),
        ),
    )
    .parse(input)
}

fn parse_string_literal<'a, E: NomParseError<SpanInput<'a>>>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, &'a str, E> {
    map(
        verify(is_not("\"\\"), |s: &SpanInput<'a>| !s.as_str().is_empty()),
        |s: SpanInput<'a>| s.as_str(),
    )
    .parse(input)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StringFragment<'a> {
    Literal(&'a str),
    EscapedChar(char),
    LineContinuation,
}

fn parse_line_continuation<'a, E: NomParseError<SpanInput<'a>>>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, (), E> {
    map((char('\\'), char('\n')), |_| ()).parse(input)
}

fn parse_string_fragment<'a, E>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, StringFragment<'a>, E>
where
    E: NomParseError<SpanInput<'a>> + ContextError<SpanInput<'a>>,
{
    alt((
        map(parse_string_literal, StringFragment::Literal),
        map(parse_line_continuation, |_| {
            StringFragment::LineContinuation
        }),
        map(parse_escaped_char, StringFragment::EscapedChar),
    ))
    .parse(input)
}

fn parse_string<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, Value, E>
where
    E: NomParseError<SpanInput<'a>> + ContextError<SpanInput<'a>>,
{
    let build_string = fold_many0(
        parse_string_fragment,
        String::new,
        |mut string, fragment| {
            match fragment {
                StringFragment::Literal(s) => string.push_str(s),
                StringFragment::EscapedChar(c) => string.push(c),
                StringFragment::LineContinuation => {}
            }
            string
        },
    );

    context(
        "string",
        preceded(
            char('"'),
            cut((map(build_string, Value::String), char('"'))),
        ),
    )
    .map(|(val, _)| val)
    .parse(input)
}

fn parse_decimal_int<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, i64, E>
where
    E: NomParseError<SpanInput<'a>> + FromExternalError<SpanInput<'a>, std::num::ParseIntError>,
{
    map_res(
        recognize(pair(opt(char('-')), digit1)),
        |s: SpanInput<'a>| i64::from_str(s.as_str()),
    )
    .parse(input)
}

fn parse_hex_int<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, i64, E>
where
    E: NomParseError<SpanInput<'a>> + FromExternalError<SpanInput<'a>, std::num::ParseIntError>,
{
    preceded(
        tag("0x"),
        map_res(
            take_while1(|c: char| c.is_ascii_hexdigit()),
            |s: SpanInput<'a>| i64::from_str_radix(s.as_str(), 16),
        ),
    )
    .parse(input)
}

fn parse_bin_int<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, i64, E>
where
    E: NomParseError<SpanInput<'a>> + FromExternalError<SpanInput<'a>, std::num::ParseIntError>,
{
    preceded(
        tag("0b"),
        map_res(
            take_while1(|c: char| c == '0' || c == '1'),
            |s: SpanInput<'a>| i64::from_str_radix(s.as_str(), 2),
        ),
    )
    .parse(input)
}

fn parse_oct_int<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, i64, E>
where
    E: NomParseError<SpanInput<'a>> + FromExternalError<SpanInput<'a>, std::num::ParseIntError>,
{
    preceded(
        tag("0o"),
        map_res(
            take_while1(|c: char| c.is_ascii_digit()),
            |s: SpanInput<'a>| i64::from_str_radix(s.as_str(), 8),
        ),
    )
    .parse(input)
}

fn parse_integer<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, Value, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>,
{
    context(
        "integer",
        alt((
            map(parse_hex_int, Value::Int),
            map(parse_bin_int, Value::Int),
            map(parse_oct_int, Value::Int),
            map(parse_decimal_int, Value::Int),
        )),
    )
    .parse(input)
}

fn digit0<'a, E: NomParseError<SpanInput<'a>>>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, SpanInput<'a>, E> {
    take_while(|c: char| c.is_ascii_digit())(input)
}

fn float_exp<'a, E: NomParseError<SpanInput<'a>>>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, SpanInput<'a>, E> {
    recognize((
        alt((char('e'), char('E'))),
        opt(alt((char('+'), char('-')))),
        digit1,
    ))
    .parse(input)
}

fn parse_float<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, Value, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseFloatError>,
{
    context(
        "float",
        map_res(
            recognize((
                opt(char('-')),
                alt((
                    recognize((digit1, char('.'), digit0, opt(float_exp))),
                    recognize((char('.'), digit1, opt(float_exp))),
                    recognize((digit1, float_exp)),
                )),
            )),
            |s: SpanInput<'a>| f64::from_str(s.as_str()).map(Value::Float),
        ),
    )
    .parse(input)
}

fn parse_literal_str<'a, E: NomParseError<SpanInput<'a>>>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, SpanInput<'a>, E> {
    recognize(pair(
        take_while1(|c: char| c.is_ascii_alphabetic() || c == '_'),
        take_while(|c: char| c.is_ascii_alphanumeric() || c == '_'),
    ))
    .parse(input)
}

/// Parse an identifier or boolean keyword (`true` / `false`) without splitting `true_flag`.
fn parse_literal_or_bool<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, Value, E>
where
    E: NomParseError<SpanInput<'a>> + ContextError<SpanInput<'a>>,
{
    context(
        "literal",
        map(parse_literal_str, |s: SpanInput<'a>| match s.as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            other => Value::String(other.to_string()),
        }),
    )
    .parse(input)
}

fn parse_basic_value<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, Spanned<Value>, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>
        + FromExternalError<SpanInput<'a>, std::num::ParseFloatError>,
{
    context(
        "basic_value",
        spanned(alt((
            parse_string,
            parse_float,
            parse_integer,
            parse_literal_or_bool,
        ))),
    )
    .parse(input)
}

fn parse_single_param<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, SpannedParameter, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>
        + FromExternalError<SpanInput<'a>, std::num::ParseFloatError>,
{
    map(parse_basic_value, SpannedParameter::Basic).parse(input)
}

fn parse_value_list<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, Vec<Spanned<Value>>, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>
        + FromExternalError<SpanInput<'a>, std::num::ParseFloatError>,
{
    context(
        "list",
        separated_list1(
            preceded(parse_whitespace_with_continuation, char(',')),
            preceded(parse_whitespace_with_continuation, parse_basic_value),
        ),
    )
    .parse(input)
}

#[allow(clippy::type_complexity)]
fn parse_dict<'a, E>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, Vec<(Spanned<String>, Spanned<Value>)>, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>
        + FromExternalError<SpanInput<'a>, std::num::ParseFloatError>,
{
    context(
        "dictionary",
        separated_list1(
            preceded(parse_whitespace_with_continuation, char(',')),
            preceded(
                parse_whitespace_with_continuation,
                separated_pair(
                    spanned(map(parse_literal_str, |v: SpanInput<'a>| {
                        v.as_str().to_string()
                    })),
                    preceded(parse_whitespace_with_continuation, char(':')),
                    preceded(parse_whitespace_with_continuation, cut(parse_basic_value)),
                ),
            ),
        ),
    )
    .parse(input)
}

fn parse_composite_param<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, SpannedParameter, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>
        + FromExternalError<SpanInput<'a>, std::num::ParseFloatError>,
{
    let start = input.offset();
    let (remaining, (name, body)) = context(
        "composite_parameter",
        (
            spanned(map(parse_literal_str, |v: SpanInput<'a>| {
                v.as_str().to_string()
            })),
            delimited(
                (char('('), parse_whitespace_with_continuation),
                cut(spanned(alt((
                    map(parse_dict, SpannedCompositeValue::Dict),
                    map(parse_value_list, |mut values| {
                        if values.len() == 1 {
                            SpannedCompositeValue::Single(values.remove(0))
                        } else {
                            SpannedCompositeValue::List(values)
                        }
                    }),
                )))),
                cut((parse_whitespace_with_continuation, char(')'))),
            ),
        ),
    )
    .parse(input)?;
    let end = remaining.offset();

    Ok((
        remaining,
        SpannedParameter::Composite {
            name,
            value: body,
            span: Span::new(start, end),
        },
    ))
}

fn parse_parameter<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, SpannedParameter, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>
        + FromExternalError<SpanInput<'a>, std::num::ParseFloatError>,
{
    context(
        "parameter",
        alt((parse_composite_param, parse_single_param)),
    )
    .parse(input)
}

fn parse_command_name<'a, E>(input: SpanInput<'a>) -> IResult<SpanInput<'a>, Spanned<String>, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>,
{
    context(
        "command_name",
        cut(spanned(alt((
            map(parse_literal_str, |v: SpanInput<'a>| v.as_str().to_string()),
            map(parse_decimal_int, |n| n.to_string()),
        )))),
    )
    .parse(input)
}

fn parse_whitespace_with_continuation<'a, E: NomParseError<SpanInput<'a>>>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, SpanInput<'a>, E> {
    recognize(many0(alt((multispace1, tag("\\\n"))))).parse(input)
}

fn parse_whitespace_with_continuation1<'a, E: NomParseError<SpanInput<'a>>>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, SpanInput<'a>, E> {
    recognize(many1(alt((multispace1, tag("\\\n"))))).parse(input)
}

/// Parsed command name and parameter list with exact byte spans.
pub(crate) type ParsedSpannedCommand = (Spanned<String>, Vec<SpannedParameter>);

/// Parse a complete command line (without leading `#` prefix) into spanned name and parameters.
pub(crate) fn parse_command_line<'a, E>(
    input: SpanInput<'a>,
) -> IResult<SpanInput<'a>, ParsedSpannedCommand, E>
where
    E: NomParseError<SpanInput<'a>>
        + ContextError<SpanInput<'a>>
        + FromExternalError<SpanInput<'a>, std::num::ParseIntError>
        + FromExternalError<SpanInput<'a>, std::num::ParseFloatError>,
{
    (
        parse_command_name,
        many0(preceded(
            parse_whitespace_with_continuation1,
            cut(parse_parameter),
        )),
    )
        .parse(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::nom_error::NomErrorNode;

    fn parse_ok(s: &str, base: usize) -> ParsedSpannedCommand {
        let (rest, parsed) =
            parse_command_line::<NomErrorNode<'_>>(SpanInput::new(s, base)).unwrap();
        assert_eq!(rest.as_str(), "");
        parsed
    }

    #[test]
    fn test_spanned_command_and_params() {
        let src = "draw Line 2 pos(x: 10, y: 20) color(255, 0) flag(true) true_story";
        let base = 1; // pretend leading '#' at byte 0
        let (name, params) = parse_ok(src, base);

        assert_eq!(name.node, "draw");
        assert_eq!(name.span, Span::new(1, 5));

        assert_eq!(params.len(), 6);
        assert_eq!(params[0].span(), Span::new(6, 10)); // "Line"
        assert_eq!(params[1].span(), Span::new(11, 12)); // "2"

        // pos(x: 10, y: 20)
        match &params[2] {
            SpannedParameter::Composite { name, value, span } => {
                assert_eq!(name.node, "pos");
                assert_eq!(&src[name.span.start - base..name.span.end - base], "pos");
                assert_eq!(
                    &src[span.start - base..span.end - base],
                    "pos(x: 10, y: 20)"
                );
                if let SpannedCompositeValue::Dict(entries) = &value.node {
                    assert_eq!(entries[0].0.node, "x");
                    assert_eq!(
                        &src[entries[0].1.span.start - base..entries[0].1.span.end - base],
                        "10"
                    );
                    assert_eq!(entries[1].0.node, "y");
                    assert_eq!(
                        &src[entries[1].1.span.start - base..entries[1].1.span.end - base],
                        "20"
                    );
                } else {
                    panic!("expected dict");
                }
            }
            _ => panic!("expected composite"),
        }

        // true_story stays identifier String, not split into Bool(true) + "_story"
        match &params[5] {
            SpannedParameter::Basic(v) => {
                assert_eq!(v.node, Value::String("true_story".into()));
                assert_eq!(&src[v.span.start - base..v.span.end - base], "true_story");
            }
            _ => panic!("expected basic"),
        }
    }

    #[test]
    fn test_escapes_and_continuations() {
        let src = "say \"Hello\\n\\x41\\U0001F602\" \\\npos(x: 1,\\\ny: 2)";
        let (name, params) = parse_ok(src, 0);
        assert_eq!(name.node, "say");
        assert_eq!(params.len(), 2);
        match &params[0] {
            SpannedParameter::Basic(v) => assert_eq!(v.node, Value::String("Hello\nA😂".into())),
            _ => panic!("expected string"),
        }
    }
}
