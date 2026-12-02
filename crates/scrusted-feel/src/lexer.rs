//! Tokens of a formula (SPEC 3.2, lexical rules).

use logos::Logos;
use std::sync::Arc;

use crate::ast::Span;

/// A token as `logos` reads it, before multi-word names are joined.
#[derive(Logos, Debug, Clone, PartialEq)]
#[logos(skip r"[ \t\r\n\f]+")]
#[logos(skip(r"//[^\n]*", allow_greedy = true))]
#[logos(skip r"/\*([^*]|\*+[^*/])*\*+/")]
enum Raw {
    #[regex(r"[0-9]+(\.[0-9]+)?|\.[0-9]+", priority = 3)]
    Number,
    #[regex(r#""([^"\\]|\\.)*""#)]
    Text,
    #[regex(r"[\p{L}_][\p{L}\p{N}_]*")]
    Name,
    #[token("+")]
    Plus,
    #[token("-")]
    Minus,
    #[token("**")]
    Power,
    #[token("*")]
    Star,
    #[token("/")]
    Slash,
    #[token("=")]
    Eq,
    #[token("!=")]
    NotEq,
    #[token("<")]
    Lt,
    #[token("<=")]
    Le,
    #[token(">")]
    Gt,
    #[token(">=")]
    Ge,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token(",")]
    Comma,
    #[token("..")]
    DotDot,
    #[token(".")]
    Dot,
    #[token(":")]
    Colon,
    #[token("@")]
    At,
    #[token("&&")]
    AndAnd,
    #[token("||")]
    OrOr,
    #[token("!")]
    Bang,
    #[token("?")]
    Question,
    #[regex(r"'([^'\\]|\\.)*'?")]
    Single,
    #[token("/*")]
    OpenComment,
    #[regex(r#""([^"\\]|\\.)*"#, priority = 1)]
    OpenText,
}

/// One token of a formula.
#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// A number as written: `12`, `12.5`, `.5`.
    Number(Arc<str>),
    /// A text literal, escapes already read.
    Text(Arc<str>),
    /// A name, a keyword, or a multi-word built-in function name.
    Name(Arc<str>),
    /// Punctuation and operators.
    Punct(&'static str),
    /// The end of the formula.
    End,
}

/// A token and its place in the formula.
#[derive(Debug, Clone)]
pub struct Token {
    /// What it is.
    pub tok: Tok,
    /// Where it is, in bytes.
    pub span: Span,
}

/// A lexical error: the message and the place.
#[derive(Debug, Clone)]
pub struct LexError {
    /// Why the text is not a formula.
    pub message: String,
    /// Where.
    pub span: Span,
}

/// The multi-word built-in function names, longest first. They are joined into one name only when
/// `(` follows (SPEC 3.2).
pub const MULTI_WORD: &[&str] = &[
    "years and months duration",
    "days and time duration",
    "round half down",
    "substring before",
    "substring after",
    "overlaps before",
    "overlaps after",
    "distinct values",
    "string length",
    "list contains",
    "insert before",
    "list replace",
    "date and time",
    "context merge",
    "round half up",
    "month of year",
    "week of year",
    "get entries",
    "context put",
    "day of year",
    "day of week",
    "starts with",
    "string join",
    "upper case",
    "lower case",
    "finished by",
    "started by",
    "round down",
    "ends with",
    "get value",
    "round up",
    "index of",
    "met by",
];

fn unescape(body: &str, span: Span) -> Result<Arc<str>, LexError> {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\'') => out.push('\''),
            Some(kind @ ('u' | 'U')) => {
                let width = if kind == 'u' { 4 } else { 6 };
                let hex: String = chars.by_ref().take(width).collect();
                let mut code = u32::from_str_radix(&hex, 16).ok();
                // a UTF-16 surrogate pair: \uD83D\uDC0E
                if let Some(high @ 0xD800..=0xDBFF) = code {
                    let rest = chars.as_str();
                    if let Some(low_hex) = rest.strip_prefix("\\u").and_then(|r| r.get(..4))
                        && let Ok(low @ 0xDC00..=0xDFFF) = u32::from_str_radix(low_hex, 16)
                    {
                        code = Some(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00));
                        for _ in 0..6 {
                            chars.next();
                        }
                    }
                }
                match code.and_then(char::from_u32) {
                    Some(ch) => out.push(ch),
                    None => {
                        return Err(LexError { message: format!("\\{kind}{hex} is not a character"), span });
                    }
                }
            }
            // A regular expression in a text keeps its backslash: "^release/\d+".
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    Ok(out.into())
}

/// Splits a formula into tokens. Multi-word built-in names followed by `(` become one name.
pub fn tokenize(source: &str) -> Result<Vec<Token>, LexError> {
    let mut raw = Vec::new();
    let mut lexer = Raw::lexer(source);
    while let Some(next) = lexer.next() {
        let range = lexer.span();
        let span = Span::new(range.start, range.end);
        let slice = lexer.slice();
        let tok = match next {
            Ok(Raw::Number) => Tok::Number(slice.into()),
            Ok(Raw::Text) => Tok::Text(unescape(&slice[1..slice.len() - 1], span)?),
            Ok(Raw::Name) => Tok::Name(slice.into()),
            Ok(Raw::Plus) => Tok::Punct("+"),
            Ok(Raw::Minus) => Tok::Punct("-"),
            Ok(Raw::Power) => Tok::Punct("**"),
            Ok(Raw::Star) => Tok::Punct("*"),
            Ok(Raw::Slash) => Tok::Punct("/"),
            Ok(Raw::Eq) => Tok::Punct("="),
            Ok(Raw::NotEq) => Tok::Punct("!="),
            Ok(Raw::Lt) => Tok::Punct("<"),
            Ok(Raw::Le) => Tok::Punct("<="),
            Ok(Raw::Gt) => Tok::Punct(">"),
            Ok(Raw::Ge) => Tok::Punct(">="),
            Ok(Raw::LParen) => Tok::Punct("("),
            Ok(Raw::RParen) => Tok::Punct(")"),
            Ok(Raw::LBracket) => Tok::Punct("["),
            Ok(Raw::RBracket) => Tok::Punct("]"),
            Ok(Raw::LBrace) => Tok::Punct("{"),
            Ok(Raw::RBrace) => Tok::Punct("}"),
            Ok(Raw::Comma) => Tok::Punct(","),
            Ok(Raw::DotDot) => Tok::Punct(".."),
            Ok(Raw::Dot) => Tok::Punct("."),
            Ok(Raw::Colon) => Tok::Punct(":"),
            Ok(Raw::At) => Tok::Punct("@"),
            Ok(Raw::AndAnd) | Ok(Raw::OrOr) | Ok(Raw::Bang) => {
                return Err(LexError { message: "write `and`, `or`, `not(a)`".into(), span });
            }
            Ok(Raw::Question) => {
                return Err(LexError { message: "write `if c then a else b`".into(), span });
            }
            Ok(Raw::Single) => return Err(LexError { message: "text is in double quotes".into(), span }),
            Ok(Raw::OpenComment) => return Err(LexError { message: "the comment `/*` is not closed".into(), span }),
            Ok(Raw::OpenText) => return Err(LexError { message: "the text is not closed with `\"`".into(), span }),
            Err(()) => {
                let message = match slice {
                    "$" => "a name cannot hold `$`: variables are read as `vars.NAME`".to_string(),
                    "`" => "text is in double quotes".to_string(),
                    _ => format!("`{slice}` is not part of a formula"),
                };
                return Err(LexError { message, span });
            }
        };
        raw.push(Token { tok, span });
    }
    Ok(join_names(raw, source.len()))
}

/// Joins `date and time (` into one name, longest first.
fn join_names(raw: Vec<Token>, len: usize) -> Vec<Token> {
    let mut out = Vec::with_capacity(raw.len() + 1);
    let mut i = 0;
    'outer: while i < raw.len() {
        if let Tok::Name(_) = raw[i].tok {
            for name in MULTI_WORD {
                let words: Vec<&str> = name.split(' ').collect();
                let n = words.len();
                if i + n > raw.len() {
                    continue;
                }
                let fits = words
                    .iter()
                    .enumerate()
                    .all(|(k, word)| matches!(raw.get(i + k), Some(Token { tok: Tok::Name(w), .. }) if &**w == *word));
                let call = matches!(raw.get(i + n), Some(Token { tok: Tok::Punct("("), .. }));
                if fits && call {
                    out.push(Token { tok: Tok::Name((*name).into()), span: Span::new(raw[i].span.start, raw[i + n - 1].span.end) });
                    i += n;
                    continue 'outer;
                }
            }
        }
        out.push(raw[i].clone());
        i += 1;
    }
    out.push(Token { tok: Tok::End, span: Span::new(len, len) });
    out
}
