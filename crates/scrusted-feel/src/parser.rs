//! A hand-written recursive-descent parser for the grammar of SPEC 3.2, with the refusals of SPEC 3.8.

use rust_decimal::Decimal;
use std::str::FromStr;
use std::sync::Arc;

use crate::ast::{Args, ArithOp, CmpOp, Expr, ExprKind, Iteration, Span, Test, TypeName};
use crate::lexer::{Tok, Token, tokenize};

/// Why a formula cannot be parsed: the message and the place.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    /// What is wrong, with the fix where there is one.
    pub message: String,
    /// Where, in bytes.
    pub span: Span,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ParseError {}

const KEYWORDS: &[&str] = &[
    "if",
    "then",
    "else",
    "for",
    "in",
    "return",
    "some",
    "every",
    "satisfies",
    "function",
    "and",
    "or",
    "between",
    "instance",
    "of",
    "true",
    "false",
    "null",
];

/// True when a word is a keyword of the grammar and cannot be a name.
pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

/// Parses one formula.
pub fn parse(source: &str) -> std::result::Result<Expr, ParseError> {
    if source.trim().is_empty() {
        return Err(ParseError { message: "the formula is empty".into(), span: Span::new(0, source.len()) });
    }
    let tokens = tokenize(source).map_err(|e| ParseError { message: e.message, span: e.span })?;
    let mut parser = Parser { tokens, at: 0, source, nest: 0 };
    let expr = parser.expression()?;
    if !matches!(parser.peek(), Tok::End) {
        return Err(parser.unexpected());
    }
    Ok(expr)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    at: usize,
    source: &'a str,
    /// Depth of brackets: a bare `x in 1, 2, 3` takes commas only at depth 0.
    nest: usize,
}

type Result<T> = std::result::Result<T, ParseError>;

impl<'a> Parser<'a> {
    fn peek(&self) -> &Tok {
        &self.tokens[self.at].tok
    }

    fn peek_at(&self, ahead: usize) -> &Tok {
        let index = (self.at + ahead).min(self.tokens.len() - 1);
        &self.tokens[index].tok
    }

    fn span(&self) -> Span {
        self.tokens[self.at].span
    }

    fn prev_span(&self) -> Span {
        self.tokens[self.at.saturating_sub(1)].span
    }

    fn bump(&mut self) -> Token {
        let token = self.tokens[self.at].clone();
        if self.at < self.tokens.len() - 1 {
            self.at += 1;
        }
        token
    }

    fn is_punct(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(q) if *q == p)
    }

    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Name(n) if &**n == w)
    }

    fn eat_punct(&mut self, p: &str) -> bool {
        if self.is_punct(p) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn error(&self, message: impl Into<String>, span: Span) -> ParseError {
        ParseError { message: message.into(), span }
    }

    fn unexpected(&self) -> ParseError {
        let span = self.span();
        match self.peek() {
            Tok::End => self.error("the formula ends too early", span),
            Tok::Punct("=") => self.error("equals is one `=`", span),
            Tok::Punct(":") => self.error("write `if c then a else b`; a value with `: ` in YAML must be quoted", span),
            _ => {
                let near = &self.source[span.start..span.end];
                self.error(format!("not a valid formula (FEEL) at position {}, near \"{}\"", span.start + 1, near), span)
            }
        }
    }

    fn expect_punct(&mut self, p: &str) -> Result<Span> {
        if self.is_punct(p) {
            Ok(self.bump().span)
        } else if matches!(self.peek(), Tok::End) {
            Err(self.error(format!("`{p}` is missing"), self.span()))
        } else {
            Err(self.unexpected())
        }
    }

    fn expect_word(&mut self, w: &str) -> Result<Span> {
        if self.is_word(w) { Ok(self.bump().span) } else { Err(self.unexpected()) }
    }

    fn name(&mut self) -> Result<(Arc<str>, Span)> {
        match self.peek().clone() {
            Tok::Name(n) if !is_keyword(&n) => {
                let span = self.bump().span;
                Ok((n, span))
            }
            _ => Err(self.unexpected()),
        }
    }

    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.nest += 1;
        let out = f(self);
        self.nest -= 1;
        out
    }

    // ── expressions ──

    fn expression(&mut self) -> Result<Expr> {
        let start = self.span();
        if self.is_word("if") {
            self.bump();
            let cond = self.expression()?;
            self.expect_word("then")?;
            let then = self.expression()?;
            if !self.eat_word("else") {
                return Err(self.error("`if` needs an `else`", start.to(self.prev_span())));
            }
            let other = self.expression()?;
            let span = start.to(other.span);
            return Ok(Expr::new(ExprKind::If(Box::new(cond), Box::new(then), Box::new(other)), span));
        }
        if self.is_word("for") {
            self.bump();
            let mut iterations = Vec::new();
            loop {
                let (name, _) = self.name()?;
                self.expect_word("in")?;
                let source = self.expression()?;
                let until = if self.eat_punct("..") { Some(self.expression()?) } else { None };
                iterations.push(Iteration { name, source, until });
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_word("return")?;
            let body = self.expression()?;
            let span = start.to(body.span);
            return Ok(Expr::new(ExprKind::For(iterations, Box::new(body)), span));
        }
        if self.is_word("some") || self.is_word("every") {
            let some = self.is_word("some");
            self.bump();
            let mut iterations = Vec::new();
            loop {
                let (name, _) = self.name()?;
                self.expect_word("in")?;
                let source = self.expression()?;
                iterations.push((name, source));
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_word("satisfies")?;
            let cond = self.expression()?;
            let span = start.to(cond.span);
            return Ok(Expr::new(ExprKind::Quantified(some, iterations, Box::new(cond)), span));
        }
        if self.is_word("function") {
            self.bump();
            self.expect_punct("(")?;
            let mut params = Vec::new();
            if !self.is_punct(")") {
                loop {
                    params.push(self.name()?.0);
                    if !self.eat_punct(",") {
                        break;
                    }
                }
            }
            self.expect_punct(")")?;
            let body = self.expression()?;
            let span = start.to(body.span);
            return Ok(Expr::new(ExprKind::Function(params.into(), Arc::new(body)), span));
        }
        self.disjunction()
    }

    fn disjunction(&mut self) -> Result<Expr> {
        let mut left = self.conjunction()?;
        while self.eat_word("or") {
            let right = self.conjunction()?;
            let span = left.span.to(right.span);
            left = Expr::new(ExprKind::Or(Box::new(left), Box::new(right)), span);
        }
        Ok(left)
    }

    fn conjunction(&mut self) -> Result<Expr> {
        let mut left = self.comparison()?;
        while self.eat_word("and") {
            let right = self.comparison()?;
            let span = left.span.to(right.span);
            left = Expr::new(ExprKind::And(Box::new(left), Box::new(right)), span);
        }
        Ok(left)
    }

    fn compare_op(&self) -> Option<CmpOp> {
        match self.peek() {
            Tok::Punct("=") => Some(CmpOp::Eq),
            Tok::Punct("!=") => Some(CmpOp::Ne),
            Tok::Punct("<") => Some(CmpOp::Lt),
            Tok::Punct("<=") => Some(CmpOp::Le),
            Tok::Punct(">") => Some(CmpOp::Gt),
            Tok::Punct(">=") => Some(CmpOp::Ge),
            _ => None,
        }
    }

    fn comparison(&mut self) -> Result<Expr> {
        let left = self.sum()?;
        if let Some(op) = self.compare_op() {
            let op_span = self.bump().span;
            if op == CmpOp::Eq && self.is_punct("=") {
                return Err(self.error("equals is one `=`", op_span.to(self.span())));
            }
            let right = self.sum()?;
            let span = left.span.to(right.span);
            return Ok(Expr::new(ExprKind::Compare(op, Box::new(left), Box::new(right)), span));
        }
        if self.eat_word("between") {
            let low = self.sum()?;
            self.expect_word("and")?;
            let high = self.sum()?;
            let span = left.span.to(high.span);
            return Ok(Expr::new(ExprKind::Between(Box::new(left), Box::new(low), Box::new(high)), span));
        }
        if self.is_word("in") {
            self.bump();
            let tests = self.in_target()?;
            let span = left.span.to(self.prev_span());
            if self.is_word("and") || self.is_word("or") {
                let word = if self.is_word("and") { "and" } else { "or" };
                return Err(self.error(format!("put the `in` test in brackets: `(x in [..]) {word} y`"), span.to(self.span())));
            }
            return Ok(Expr::new(ExprKind::In(Box::new(left), tests), span));
        }
        if self.is_word("instance") {
            self.bump();
            self.expect_word("of")?;
            let ty = self.type_name()?;
            let span = left.span.to(self.prev_span());
            return Ok(Expr::new(ExprKind::InstanceOf(Box::new(left), ty), span));
        }
        Ok(left)
    }

    fn one_test(&mut self) -> Result<Test> {
        if let Some(op) = self.compare_op() {
            self.bump();
            let value = self.sum()?;
            return Ok(Test::Compare(op, value));
        }
        Ok(Test::Value(self.sum()?))
    }

    fn in_target(&mut self) -> Result<Vec<Test>> {
        if self.is_punct("(") {
            let open = self.bump().span;
            return self.nested(|p| {
                let first = p.one_test()?;
                if let Test::Value(start) = &first
                    && p.is_punct("..")
                {
                    p.bump();
                    let end = p.sum()?;
                    let end_included = if p.eat_punct("]") {
                        true
                    } else {
                        p.expect_punct(")")?;
                        false
                    };
                    let span = open.to(p.prev_span());
                    let range = ExprKind::Range { start: Box::new(start.clone()), end: Box::new(end), start_included: false, end_included };
                    let range = Expr::new(range, span);
                    let range = p.postfix_more(range)?;
                    let range = p.arith_more(range)?;
                    return Ok(vec![Test::Value(range)]);
                }
                let mut tests = vec![first];
                while p.eat_punct(",") {
                    tests.push(p.one_test()?);
                }
                p.expect_punct(")")?;
                Ok(tests)
            });
        }
        let mut tests = vec![self.one_test()?];
        if self.nest == 0 {
            while self.eat_punct(",") {
                tests.push(self.one_test()?);
            }
        }
        Ok(tests)
    }

    fn type_name(&mut self) -> Result<TypeName> {
        let (first, _) = match self.peek().clone() {
            Tok::Name(n) => {
                let span = self.bump().span;
                (n, span)
            }
            _ => return Err(self.unexpected()),
        };
        let mut name = first.to_string();
        for long in ["date and time", "days and time duration", "years and months duration"] {
            let words: Vec<&str> = long.split(' ').collect();
            if words[0] == name && words[1..].iter().enumerate().all(|(k, w)| matches!(self.peek_at(k), Tok::Name(n) if &**n == *w)) {
                for _ in 1..words.len() {
                    self.bump();
                }
                name = long.to_string();
                break;
            }
        }
        if self.is_punct("<") && matches!(name.as_str(), "list" | "context" | "range" | "function") {
            self.bump();
            let ty = match name.as_str() {
                "list" => TypeName::List(Box::new(self.type_name()?)),
                "range" => TypeName::Range(Box::new(self.type_name()?)),
                "context" => {
                    let mut entries = Vec::new();
                    loop {
                        let (key, _) = self.name()?;
                        self.expect_punct(":")?;
                        entries.push((key, self.type_name()?));
                        if !self.eat_punct(",") {
                            break;
                        }
                    }
                    TypeName::Context(entries)
                }
                _ => {
                    let mut params = Vec::new();
                    if !self.is_punct(">") {
                        loop {
                            params.push(self.type_name()?);
                            if !self.eat_punct(",") {
                                break;
                            }
                        }
                    }
                    self.expect_punct(">")?;
                    self.expect_punct("-")?;
                    self.expect_punct(">")?;
                    let result = self.type_name()?;
                    return Ok(TypeName::Function(params, Box::new(result)));
                }
            };
            self.expect_punct(">")?;
            return Ok(ty);
        }
        Ok(TypeName::Named(name.into()))
    }

    fn sum(&mut self) -> Result<Expr> {
        let left = self.product()?;
        self.sum_more(left)
    }

    fn sum_more(&mut self, mut left: Expr) -> Result<Expr> {
        loop {
            let op = match self.peek() {
                Tok::Punct("+") => ArithOp::Add,
                Tok::Punct("-") => ArithOp::Sub,
                _ => return Ok(left),
            };
            self.bump();
            let right = self.product()?;
            let span = left.span.to(right.span);
            left = Expr::new(ExprKind::Arith(op, Box::new(left), Box::new(right)), span);
        }
    }

    /// Continues `*`, `/`, `+`, `-` after a value already parsed.
    fn arith_more(&mut self, left: Expr) -> Result<Expr> {
        let left = self.product_more(left)?;
        self.sum_more(left)
    }

    fn product(&mut self) -> Result<Expr> {
        let left = self.power()?;
        self.product_more(left)
    }

    fn product_more(&mut self, mut left: Expr) -> Result<Expr> {
        loop {
            let op = match self.peek() {
                Tok::Punct("*") => ArithOp::Mul,
                Tok::Punct("/") => ArithOp::Div,
                _ => return Ok(left),
            };
            self.bump();
            let right = self.power()?;
            let span = left.span.to(right.span);
            left = Expr::new(ExprKind::Arith(op, Box::new(left), Box::new(right)), span);
        }
    }

    fn power(&mut self) -> Result<Expr> {
        let mut left = self.unary()?;
        while self.eat_punct("**") {
            let right = self.unary()?;
            let span = left.span.to(right.span);
            left = Expr::new(ExprKind::Arith(ArithOp::Pow, Box::new(left), Box::new(right)), span);
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        if self.is_punct("-") {
            let start = self.bump().span;
            let value = self.unary()?;
            let span = start.to(value.span);
            if let ExprKind::Number(n) = value.kind {
                return Ok(Expr::new(ExprKind::Number(-n), span));
            }
            return Ok(Expr::new(ExprKind::Neg(Box::new(value)), span));
        }
        let primary = self.primary()?;
        self.postfix_more(primary)
    }

    fn postfix_more(&mut self, mut expr: Expr) -> Result<Expr> {
        loop {
            if self.is_punct(".") {
                self.bump();
                let field = match self.peek().clone() {
                    Tok::Name(n) => n,
                    _ => return Err(self.unexpected()),
                };
                let end = self.bump().span;
                let span = expr.span.to(end);
                expr = Expr::new(ExprKind::Path(Box::new(expr), field), span);
            } else if self.is_punct("[") {
                self.bump();
                let inner = self.nested(|p| p.expression())?;
                let end = self.expect_punct("]")?;
                if let ExprKind::Number(n) = &inner.kind
                    && n.is_zero()
                {
                    return Err(self.error("positions start at 1", inner.span));
                }
                if let ExprKind::Call(..) = &inner.kind {
                    let text = &self.source[inner.span.start..inner.span.end];
                    return Err(self.error(format!("compare it: `[{text} = true]`"), inner.span));
                }
                let span = expr.span.to(end);
                expr = Expr::new(ExprKind::Filter(Box::new(expr), Box::new(inner)), span);
            } else if self.is_punct("(") {
                self.bump();
                let args = self.nested(|p| p.arguments())?;
                let end = self.expect_punct(")")?;
                let span = expr.span.to(end);
                expr = Expr::new(ExprKind::Call(Box::new(expr), args), span);
            } else {
                return Ok(expr);
            }
        }
    }

    fn arguments(&mut self) -> Result<Args> {
        if self.is_punct(")") {
            return Ok(Args::Positional(Vec::new()));
        }
        let named = matches!(self.peek(), Tok::Name(_)) && matches!(self.peek_at(1), Tok::Punct(":"));
        if named {
            let mut list = Vec::new();
            loop {
                let name = match self.peek().clone() {
                    Tok::Name(n) => n,
                    _ => return Err(self.unexpected()),
                };
                self.bump();
                self.expect_punct(":")?;
                list.push((name, self.expression()?));
                if !self.eat_punct(",") {
                    break;
                }
            }
            return Ok(Args::Named(list));
        }
        let mut list = Vec::new();
        loop {
            list.push(self.expression()?);
            if !self.eat_punct(",") {
                break;
            }
        }
        Ok(Args::Positional(list))
    }

    fn primary(&mut self) -> Result<Expr> {
        let span = self.span();
        match self.peek().clone() {
            Tok::Number(text) => {
                self.bump();
                let n = Decimal::from_str(&text).map_err(|_| self.error(format!("the number {text} is too large"), span))?;
                Ok(Expr::new(ExprKind::Number(n.normalize()), span))
            }
            Tok::Text(text) => {
                self.bump();
                Ok(Expr::new(ExprKind::Text(text), span))
            }
            Tok::Punct("@") => {
                self.bump();
                match self.peek().clone() {
                    Tok::Text(text) => {
                        let end = self.bump().span;
                        Ok(Expr::new(ExprKind::At(text), span.to(end)))
                    }
                    _ => Err(self.unexpected()),
                }
            }
            Tok::Punct("(") => {
                self.bump();
                self.nested(|p| {
                    let inner = p.expression()?;
                    if p.eat_punct("..") {
                        let end = p.expression()?;
                        let end_included = if p.eat_punct("]") {
                            true
                        } else {
                            p.expect_punct(")")?;
                            false
                        };
                        let span = span.to(p.prev_span());
                        return Ok(Expr::new(
                            ExprKind::Range { start: Box::new(inner), end: Box::new(end), start_included: false, end_included },
                            span,
                        ));
                    }
                    p.expect_punct(")")?;
                    // keep the brackets in the span: `(x in [..]) and y` is fine
                    let mut inner = inner;
                    inner.span = span.to(p.prev_span());
                    Ok(inner)
                })
            }
            Tok::Punct("]") => {
                self.bump();
                self.nested(|p| {
                    let start = p.expression()?;
                    p.expect_punct("..")?;
                    let end = p.expression()?;
                    let end_included = if p.eat_punct("]") {
                        true
                    } else {
                        p.expect_punct("[")?;
                        false
                    };
                    let span = span.to(p.prev_span());
                    Ok(Expr::new(ExprKind::Range { start: Box::new(start), end: Box::new(end), start_included: false, end_included }, span))
                })
            }
            Tok::Punct("[") => {
                self.bump();
                self.nested(|p| {
                    if p.eat_punct("]") {
                        return Ok(Expr::new(ExprKind::List(Vec::new()), span.to(p.prev_span())));
                    }
                    let first = p.expression()?;
                    if p.eat_punct("..") {
                        let end = p.expression()?;
                        let end_included = if p.eat_punct("]") {
                            true
                        } else if p.eat_punct(")") || p.eat_punct("[") {
                            false
                        } else {
                            return Err(p.unexpected());
                        };
                        let span = span.to(p.prev_span());
                        return Ok(Expr::new(
                            ExprKind::Range { start: Box::new(first), end: Box::new(end), start_included: true, end_included },
                            span,
                        ));
                    }
                    let mut items = vec![first];
                    while p.eat_punct(",") {
                        items.push(p.expression()?);
                    }
                    p.expect_punct("]")?;
                    Ok(Expr::new(ExprKind::List(items), span.to(p.prev_span())))
                })
            }
            Tok::Punct("{") => {
                self.bump();
                self.nested(|p| {
                    let mut entries: Vec<(Arc<str>, Expr)> = Vec::new();
                    if !p.is_punct("}") {
                        loop {
                            let key: Arc<str> = match p.peek().clone() {
                                Tok::Name(n) => {
                                    p.bump();
                                    n
                                }
                                Tok::Text(t) => {
                                    p.bump();
                                    t
                                }
                                _ => return Err(p.unexpected()),
                            };
                            p.expect_punct(":")?;
                            let value = p.expression()?;
                            entries.push((key, value));
                            if !p.eat_punct(",") {
                                break;
                            }
                        }
                    }
                    p.expect_punct("}")?;
                    Ok(Expr::new(ExprKind::Context(entries), span.to(p.prev_span())))
                })
            }
            Tok::Name(word) => match &*word {
                "true" | "false" => {
                    self.bump();
                    Ok(Expr::new(ExprKind::Bool(&*word == "true"), span))
                }
                "null" => {
                    self.bump();
                    Ok(Expr::new(ExprKind::Null, span))
                }
                "if" | "for" | "some" | "every" | "function" => self.expression(),
                "not" if !matches!(self.peek_at(1), Tok::Punct("(")) && !matches!(self.peek_at(1), Tok::End) => {
                    let what = match self.peek_at(1) {
                        Tok::Name(n) => n.to_string(),
                        _ => "x".to_string(),
                    };
                    Err(self.error(format!("`not` is a function: write `not({what})`"), span.to(self.tokens[self.at + 1].span)))
                }
                w if is_keyword(w) => Err(self.unexpected()),
                _ => {
                    self.bump();
                    Ok(Expr::new(ExprKind::Name(word), span))
                }
            },
            _ => Err(self.unexpected()),
        }
    }
}
