//! The syntax tree of a formula.

use rust_decimal::Decimal;
use std::sync::Arc;

/// A place in a formula, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Span {
    /// First byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
}

impl Span {
    /// A span from `start` to `end`.
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }

    /// The span that covers both.
    pub fn to(self, other: Span) -> Span {
        Span::new(self.start.min(other.start), self.end.max(other.end))
    }
}

/// One node of the tree, with its place.
#[derive(Debug, Clone)]
pub struct Expr {
    /// What it is.
    pub kind: ExprKind,
    /// Where it is.
    pub span: Span,
}

/// Arithmetic operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `**`
    Pow,
}

/// Comparison operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    /// `=`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
}

/// One test of `x in …`.
#[derive(Debug, Clone)]
pub enum Test {
    /// A value: equal to it, an item of it (a list), or within it (a range).
    Value(Expr),
    /// `< 5`, `>= 10`: a comparison with the tested value on the left.
    Compare(CmpOp, Expr),
}

/// One `name in …` of a `for`.
#[derive(Debug, Clone)]
pub struct Iteration {
    /// The loop variable.
    pub name: Arc<str>,
    /// The list, or the start of `a..b`.
    pub source: Expr,
    /// The end of `a..b`.
    pub until: Option<Expr>,
}

/// An argument of a call.
#[derive(Debug, Clone)]
pub enum Args {
    /// `f(1, 2)`
    Positional(Vec<Expr>),
    /// `f(a: 1, b: 2)`
    Named(Vec<(Arc<str>, Expr)>),
}

/// A type after `instance of`.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeName {
    /// A named type: `number`, `string`, `date and time`, `Any`, …
    Named(Arc<str>),
    /// `list<T>`
    List(Box<TypeName>),
    /// `context<a: T>`
    Context(Vec<(Arc<str>, TypeName)>),
    /// `range<T>`
    Range(Box<TypeName>),
    /// `function<T> -> T`
    Function(Vec<TypeName>, Box<TypeName>),
}

/// What a node is.
#[derive(Debug, Clone)]
pub enum ExprKind {
    /// `null`
    Null,
    /// `true`, `false`
    Bool(bool),
    /// A number literal.
    Number(Decimal),
    /// A text literal.
    Text(Arc<str>),
    /// `@"2026-11-25"`
    At(Arc<str>),
    /// `[a, b]`
    List(Vec<Expr>),
    /// `[a..b]`, `(a..b)`, `]a..b[`
    Range {
        /// Lower end.
        start: Box<Expr>,
        /// Upper end.
        end: Box<Expr>,
        /// `[` on the left.
        start_included: bool,
        /// `]` on the right.
        end_included: bool,
    },
    /// `{ a: 1, b: a + 1 }`: later entries read earlier ones.
    Context(Vec<(Arc<str>, Expr)>),
    /// A bare name.
    Name(Arc<str>),
    /// `a.b`
    Path(Box<Expr>, Arc<str>),
    /// `a[b]`
    Filter(Box<Expr>, Box<Expr>),
    /// `f(…)`
    Call(Box<Expr>, Args),
    /// `-a`
    Neg(Box<Expr>),
    /// `a + b` and the other arithmetic.
    Arith(ArithOp, Box<Expr>, Box<Expr>),
    /// `a and b`
    And(Box<Expr>, Box<Expr>),
    /// `a or b`
    Or(Box<Expr>, Box<Expr>),
    /// `a = b` and the other comparisons.
    Compare(CmpOp, Box<Expr>, Box<Expr>),
    /// `a between b and c`
    Between(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `a in …`
    In(Box<Expr>, Vec<Test>),
    /// `a instance of T`
    InstanceOf(Box<Expr>, TypeName),
    /// `if a then b else c`
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `for x in a return b`
    For(Vec<Iteration>, Box<Expr>),
    /// `some` (true) or `every` (false)
    Quantified(bool, Vec<(Arc<str>, Expr)>, Box<Expr>),
    /// `function(a, b) body`
    Function(Arc<[Arc<str>]>, Arc<Expr>),
}

impl Expr {
    /// A node.
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Expr { kind, span }
    }

    /// Calls `visit` on each direct child.
    pub fn children(&self) -> Vec<&Expr> {
        use ExprKind::*;
        match &self.kind {
            Null | Bool(_) | Number(_) | Text(_) | At(_) | Name(_) => vec![],
            List(items) => items.iter().collect(),
            Range { start, end, .. } => vec![start, end],
            Context(entries) => entries.iter().map(|(_, e)| e).collect(),
            Path(a, _) | Neg(a) | InstanceOf(a, _) => vec![a],
            Filter(a, b) | Arith(_, a, b) | And(a, b) | Or(a, b) | Compare(_, a, b) => vec![a, b],
            Call(f, args) => {
                let mut out = vec![&**f];
                match args {
                    Args::Positional(list) => out.extend(list.iter()),
                    Args::Named(list) => out.extend(list.iter().map(|(_, e)| e)),
                }
                out
            }
            Between(a, b, c) | If(a, b, c) => vec![a, b, c],
            In(a, tests) => {
                let mut out = vec![&**a];
                for test in tests {
                    match test {
                        Test::Value(e) | Test::Compare(_, e) => out.push(e),
                    }
                }
                out
            }
            For(its, body) => {
                let mut out = Vec::new();
                for it in its {
                    out.push(&it.source);
                    if let Some(until) = &it.until {
                        out.push(until);
                    }
                }
                out.push(body);
                out
            }
            Quantified(_, its, cond) => {
                let mut out: Vec<&Expr> = its.iter().map(|(_, e)| e).collect();
                out.push(cond);
                out
            }
            Function(_, body) => vec![body],
        }
    }
}
