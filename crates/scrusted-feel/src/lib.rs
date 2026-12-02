//! `scrusted-feel`: the FEEL subset of scripted-yaml (SPEC 3), usable on its own.
//!
//! ```
//! use scrusted_feel::{Formula, Value, eval_with};
//!
//! let formula = Formula::parse("if total > 100 then total * 0.9 else total").unwrap();
//! assert_eq!(formula.references()[0].head.as_ref(), "total");
//! let value = eval_with("sum([1, 2, 3]) * 2", [("unused", Value::Null)]).unwrap();
//! assert_eq!(value, Value::from(12));
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod ast;
pub mod builtins;
pub mod eval;
pub mod json;
pub mod lexer;
pub mod parser;
pub mod refs;
pub mod serde_value;
pub mod template;
pub mod temporal;
pub mod value;

use std::sync::Arc;

pub use ast::{Expr, Span};
pub use eval::{Budget, Clock, Env, EvalError, EvalOptions, EvalResult, Limits, MapEnv, evaluate};
pub use parser::ParseError;
pub use refs::Reference;
pub use template::{Template, TemplatePart};
pub use value::{Function, HostError, HostFn, HostValue, Map, Range, Value};

/// One formula: its text, its tree and the names it reads. Parsed once, evaluated many times.
#[derive(Debug, Clone)]
pub struct Formula {
    source: Arc<str>,
    expr: Arc<Expr>,
    refs: Arc<[Reference]>,
}

impl Formula {
    /// Parses a formula, with the refusals of SPEC 3.8 and literal patterns checked (SPEC 3.6).
    pub fn parse(source: &str) -> Result<Formula, ParseError> {
        let expr = parser::parse(source)?;
        check_patterns(&expr)?;
        let refs = refs::references(&expr);
        Ok(Formula { source: source.into(), expr: Arc::new(expr), refs: refs.into() })
    }

    /// The formula as written.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The syntax tree.
    pub fn expr(&self) -> &Arc<Expr> {
        &self.expr
    }

    /// The names it reads, in the order written.
    pub fn references(&self) -> &[Reference] {
        &self.refs
    }

    /// Computes the formula.
    pub fn evaluate(&self, env: &dyn Env, budget: &Budget) -> EvalResult {
        eval::evaluate(&self.expr, env, budget)
    }
}

/// A literal pattern of `replace`, `matches` or `split` that the `regex` crate cannot run is a
/// validation error (SPEC 3.6).
fn check_patterns(expr: &Expr) -> Result<(), ParseError> {
    if let ast::ExprKind::Call(callee, ast::Args::Positional(args)) = &expr.kind
        && let ast::ExprKind::Name(name) = &callee.kind
        && matches!(&**name, "replace" | "matches" | "split")
        && let Some(pattern) = args.get(1)
        && let ast::ExprKind::Text(text) = &pattern.kind
    {
        let flag_at = if &**name == "replace" { 3 } else { 2 };
        let flags = match args.get(flag_at).map(|a| &a.kind) {
            Some(ast::ExprKind::Text(f)) if &**name != "split" => f.to_string(),
            _ => String::new(),
        };
        if let Err(message) = builtins::regex_of(text, &flags) {
            return Err(ParseError { message, span: pattern.span });
        }
    }
    for child in expr.children() {
        check_patterns(child)?;
    }
    Ok(())
}

/// Evaluates a formula against named values, with default options. For tests and small uses.
pub fn eval_with<K: Into<Arc<str>>>(source: &str, names: impl IntoIterator<Item = (K, Value)>) -> Result<Value, String> {
    let formula = Formula::parse(source).map_err(|e| e.message)?;
    let env = MapEnv(names.into_iter().map(|(k, v)| (k.into(), v)).collect());
    let budget = Budget::new(EvalOptions::default());
    formula.evaluate(&env, &budget).map_err(|e| e.message)
}
