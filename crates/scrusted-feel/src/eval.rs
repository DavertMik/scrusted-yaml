//! The evaluator: walks a parsed formula, reading names through an [`Env`] only when the branch
//! that holds them runs (SPEC 2.3, 4.4), with the error rules of SPEC 3.4 and the limits of SPEC 7.

use chrono::{Duration, FixedOffset, NaiveDate, Timelike};
use rust_decimal::Decimal;
use rust_decimal::prelude::{MathematicalOps, ToPrimitive};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;

use crate::ast::{Args, ArithOp, CmpOp, Expr, ExprKind, Span, Test, TypeName};
use crate::builtins;
use crate::refs::path_of;
use crate::temporal::{self, DateTime, ParsedDuration, Time};
use crate::value::{Function, Map, Origin, Range, Value, type_name};

/// Why a formula could not be computed.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalError {
    /// What went wrong.
    pub message: String,
    /// Where in the formula, when known.
    pub span: Option<Span>,
}

impl EvalError {
    /// An error with a message.
    pub fn new(message: impl Into<String>) -> Self {
        EvalError { message: message.into(), span: None }
    }

    /// The same error, placed at `span` unless it already has a place.
    pub fn at(mut self, span: Span) -> Self {
        if self.span.is_none() {
            self.span = Some(span);
        }
        self
    }
}

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EvalError {}

/// The result of evaluating.
pub type EvalResult<T = Value> = Result<T, EvalError>;

/// How far evaluation may go (SPEC 7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Evaluation steps per resolve.
    pub steps: u64,
    /// Depth of nested calls and expressions.
    pub depth: u32,
    /// Items in one list built by a formula.
    pub list_items: usize,
    /// Bytes in one text built by a formula.
    pub text_bytes: usize,
    /// Time per resolve, checked every 1 024 steps.
    pub time: std::time::Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { steps: 1_000_000, depth: 128, list_items: 100_000, text_bytes: 1 << 20, time: std::time::Duration::from_millis(50) }
    }
}

impl Limits {
    /// No limits, for tests.
    pub fn none() -> Self {
        Limits { steps: u64::MAX, depth: u32::MAX, list_items: usize::MAX, text_bytes: usize::MAX, time: std::time::Duration::MAX }
    }
}

/// What `now()` and `today()` read (SPEC 3.6).
pub type Clock = Arc<dyn Fn() -> chrono::DateTime<FixedOffset> + Send + Sync>;

/// The clock of the system.
pub fn system_clock() -> Clock {
    Arc::new(|| chrono::Local::now().fixed_offset())
}

/// Options of one evaluation (or of one whole resolve).
#[derive(Clone, Default)]
pub struct EvalOptions {
    /// `now()` and `today()`; the system clock when None.
    pub clock: Option<Clock>,
    /// Every "null, not reported" case of SPEC 3.4 is an error.
    pub strict_nulls: bool,
    /// The limits of SPEC 7.
    pub limits: Limits,
}

impl std::fmt::Debug for EvalOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EvalOptions").field("strict_nulls", &self.strict_nulls).field("limits", &self.limits).finish()
    }
}

/// The counters of one resolve, shared by every formula it computes.
pub struct Budget {
    steps: Cell<u64>,
    depth: Cell<u32>,
    started: Instant,
    /// The options in force.
    pub options: EvalOptions,
}

impl Budget {
    /// A fresh budget.
    pub fn new(options: EvalOptions) -> Self {
        Budget { steps: Cell::new(0), depth: Cell::new(0), started: Instant::now(), options }
    }

    fn step(&self) -> EvalResult<()> {
        let steps = self.steps.get() + 1;
        self.steps.set(steps);
        let limits = &self.options.limits;
        if steps > limits.steps {
            return Err(EvalError::new(format!("the formula takes more than {} steps", limits.steps)));
        }
        if steps.is_multiple_of(1024) && self.started.elapsed() > limits.time {
            return Err(EvalError::new(format!("the formulas take longer than {} ms", limits.time.as_millis())));
        }
        Ok(())
    }

    /// Enters one level of nesting.
    pub fn enter(&self) -> EvalResult<()> {
        let depth = self.depth.get() + 1;
        if depth > self.options.limits.depth {
            return Err(EvalError::new(format!("the formula nests deeper than {} levels", self.options.limits.depth)));
        }
        self.depth.set(depth);
        Ok(())
    }

    /// Leaves one level of nesting.
    pub fn leave(&self) {
        self.depth.set(self.depth.get().saturating_sub(1));
    }

    /// Checks the size of a list a formula built.
    pub fn check_list(&self, len: usize) -> EvalResult<()> {
        if len > self.options.limits.list_items {
            return Err(EvalError::new(format!("a list of more than {} items", self.options.limits.list_items)));
        }
        Ok(())
    }

    /// Checks the length of a text a formula built.
    pub fn check_text(&self, len: usize) -> EvalResult<()> {
        if len > self.options.limits.text_bytes {
            return Err(EvalError::new(format!("a text longer than {} bytes", self.options.limits.text_bytes)));
        }
        Ok(())
    }

    /// The current moment.
    pub fn now(&self) -> chrono::DateTime<FixedOffset> {
        match &self.options.clock {
            Some(clock) => clock(),
            None => chrono::Local::now().fixed_offset(),
        }
    }

    /// Null, or an error under `strict_nulls`.
    pub fn soft_null(&self, why: impl FnOnce() -> String) -> EvalResult {
        if self.options.strict_nulls { Err(EvalError::new(format!("{} (strict nulls)", why()))) } else { Ok(Value::Null) }
    }
}

/// Where the names of a formula come from: the file, the variables, the functions.
pub trait Env {
    /// The value of `head.path…`. The environment follows as much of the path as it holds itself
    /// and says how many names it used; the evaluator reads the rest as fields of the value.
    /// None: the name is not known here.
    fn read(&self, budget: &Budget, head: &str, path: &[Arc<str>]) -> EvalResult<Option<(Value, usize)>>;

    /// A function by name, from the file or the application. None: a built-in, or unknown.
    fn function(&self, _budget: &Budget, _name: &str) -> EvalResult<Option<Value>> {
        Ok(None)
    }

    /// A token for this place, kept by the functions a formula makes here.
    fn origin(&self) -> Option<Origin> {
        None
    }

    /// The environment at the place a token names, for the body of a function made there.
    fn at(&self, _origin: &Origin) -> Option<Box<dyn Env + '_>> {
        None
    }
}

/// An environment of plain values by name; paths read fields.
#[derive(Debug, Clone, Default)]
pub struct MapEnv(pub Map);

impl Env for MapEnv {
    fn read(&self, _budget: &Budget, head: &str, _path: &[Arc<str>]) -> EvalResult<Option<(Value, usize)>> {
        Ok(self.0.get(head).map(|v| (v.clone(), 0)))
    }

    fn function(&self, _budget: &Budget, name: &str) -> EvalResult<Option<Value>> {
        Ok(match self.0.get(name) {
            Some(v @ Value::Function(_)) => Some(v.clone()),
            _ => None,
        })
    }
}

#[derive(Clone)]
enum Frame {
    Local(Arc<str>, Value),
    Item(Value),
}

/// Local names in scope: loop variables, parameters, context entries, the item of a filter.
#[derive(Clone, Default)]
pub struct Locals(Vec<Frame>);

impl Locals {
    fn get(&self, name: &str) -> Option<Value> {
        for frame in self.0.iter().rev() {
            match frame {
                Frame::Local(n, v) if &**n == name => return Some(v.clone()),
                Frame::Item(Value::Map(m)) => {
                    if let Some(v) = m.get(name) {
                        return Some(v.clone());
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn has_local(&self, name: &str) -> bool {
        self.0.iter().any(|f| matches!(f, Frame::Local(n, _) if &**n == name))
    }

    fn in_filter(&self) -> bool {
        self.0.iter().any(|f| matches!(f, Frame::Item(_)))
    }

    fn push(&mut self, name: Arc<str>, value: Value) {
        self.0.push(Frame::Local(name, value));
    }

    fn pop(&mut self) {
        self.0.pop();
    }

    fn snapshot(&self) -> Vec<(Arc<str>, Value)> {
        self.0
            .iter()
            .filter_map(|f| match f {
                Frame::Local(n, v) => Some((n.clone(), v.clone())),
                Frame::Item(_) => None,
            })
            .collect()
    }
}

/// Evaluates formulas against one environment.
pub struct Evaluator<'a> {
    /// The counters and options.
    pub budget: &'a Budget,
    env: &'a dyn Env,
}

/// Evaluates a parsed formula.
pub fn evaluate(expr: &Expr, env: &dyn Env, budget: &Budget) -> EvalResult {
    Evaluator { budget, env }.eval(expr, &mut Locals::default())
}

/// Calls a function value with arguments, as a formula would.
pub fn call_function(f: &Value, args: Vec<Value>, env: &dyn Env, budget: &Budget) -> EvalResult {
    let ev = Evaluator { budget, env };
    ev.call(f, CallArgs::Positional(args), &mut Locals::default(), None)
}

/// Arguments of a call, computed.
pub enum CallArgs {
    /// By position.
    Positional(Vec<Value>),
    /// By name.
    Named(Vec<(Arc<str>, Value)>),
}

fn arith_word(op: ArithOp) -> &'static str {
    match op {
        ArithOp::Add => "add",
        ArithOp::Sub => "subtract",
        ArithOp::Mul => "multiply",
        ArithOp::Div => "divide",
        ArithOp::Pow => "exponentiate",
    }
}

fn shown(v: &Value) -> String {
    match v {
        Value::String(s) => format!("\"{s}\""),
        other => other.to_feel_string(),
    }
}

/// True for values `if` and the quantifiers take as "yes": anything but false and null (as `feelin`).
pub fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Bool(false) | Value::Null)
}

enum Flow {
    Continue,
    Stop,
    Null,
}

enum FilterKind {
    Test,
    Text,
    Index,
    Nothing,
}

fn filter_kind(expr: &Expr) -> FilterKind {
    use ExprKind::*;
    match &expr.kind {
        Compare(..) | Between(..) | In(..) | InstanceOf(..) | And(..) | Or(..) | Quantified(..) => FilterKind::Test,
        Text(_) => FilterKind::Text,
        Number(_) | Neg(_) | Arith(..) | Bool(_) | Name(_) | Path(..) | Call(..) | Filter(..) | If(..) | For(..) => FilterKind::Index,
        _ => FilterKind::Nothing,
    }
}

impl<'a> Evaluator<'a> {
    /// An evaluator over an environment.
    pub fn new(env: &'a dyn Env, budget: &'a Budget) -> Self {
        Evaluator { budget, env }
    }

    fn soft(&self, why: impl FnOnce() -> String) -> EvalResult {
        self.budget.soft_null(why)
    }

    /// Evaluates one node.
    pub fn eval(&self, expr: &Expr, locals: &mut Locals) -> EvalResult {
        self.budget.step().map_err(|e| e.at(expr.span))?;
        self.budget.enter().map_err(|e| e.at(expr.span))?;
        let out = self.eval_inner(expr, locals).map_err(|e| e.at(expr.span));
        self.budget.leave();
        out
    }

    fn eval_inner(&self, expr: &Expr, locals: &mut Locals) -> EvalResult {
        use ExprKind::*;
        match &expr.kind {
            Null => Ok(Value::Null),
            Bool(b) => Ok(Value::Bool(*b)),
            Number(n) => Ok(Value::Number(*n)),
            Text(t) => Ok(Value::String(t.clone())),
            At(text) => temporal_literal(text),
            List(items) => {
                self.budget.check_list(items.len())?;
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.eval(item, locals)?);
                }
                Ok(Value::List(out.into()))
            }
            Range { start, end, start_included, end_included } => {
                let start = self.eval(start, locals)?;
                let end = self.eval(end, locals)?;
                make_range(start, end, *start_included, *end_included)
            }
            Context(entries) => {
                let mut map = Map::new();
                let mut pushed = 0;
                let mut result = Ok(());
                for (key, value) in entries {
                    match self.eval(value, locals) {
                        Ok(v) => {
                            locals.push(key.clone(), v.clone());
                            pushed += 1;
                            map.insert(key.clone(), v);
                        }
                        Err(e) => {
                            result = Err(e);
                            break;
                        }
                    }
                }
                for _ in 0..pushed {
                    locals.pop();
                }
                result.map(|_| Value::Map(Arc::new(map)))
            }
            Name(_) | Path(..) => self.eval_path(expr, locals),
            Filter(list, cond) => self.eval_filter(list, cond, locals),
            Call(callee, args) => self.eval_call(callee, args, locals),
            Neg(inner) => {
                let v = self.eval(inner, locals)?;
                match v {
                    Value::Number(n) => Ok(Value::Number(-n)),
                    Value::DayTimeDuration(d) => Ok(Value::DayTimeDuration(-d)),
                    Value::YearMonthDuration(m) => Ok(Value::YearMonthDuration(-m)),
                    other => Err(EvalError::new(format!("can't negate {}", shown(&other)))),
                }
            }
            Arith(op, a, b) => {
                let left = self.eval(a, locals)?;
                let right = self.eval(b, locals)?;
                self.arith(*op, left, right)
            }
            And(a, b) => {
                // both sides are read, as FEEL defines `and`; only `if` is lazy (SPEC 2.3)
                let left = self.eval(a, locals)?;
                let right = self.eval(b, locals)?;
                match (left.as_bool(), right.as_bool()) {
                    (Some(false), _) | (_, Some(false)) => Ok(Value::Bool(false)),
                    (Some(true), Some(true)) => Ok(Value::Bool(true)),
                    _ => self.soft(|| "`and` of a value that is not true or false".into()),
                }
            }
            Or(a, b) => {
                let left = self.eval(a, locals)?;
                let right = self.eval(b, locals)?;
                match (left.as_bool(), right.as_bool()) {
                    (Some(true), _) | (_, Some(true)) => Ok(Value::Bool(true)),
                    (Some(false), Some(false)) => Ok(Value::Bool(false)),
                    _ => self.soft(|| "`or` of a value that is not true or false".into()),
                }
            }
            Compare(op, a, b) => {
                let left = self.eval(a, locals)?;
                let right = self.eval(b, locals)?;
                self.compare(*op, &left, &right)
            }
            Between(x, low, high) => {
                let x = self.eval(x, locals)?;
                let low = self.eval(low, locals)?;
                let high = self.eval(high, locals)?;
                if low.is_null() || high.is_null() {
                    return self.soft(|| "`between` with a null end".into());
                }
                let range = crate::value::Range { start: low, end: high, start_included: true, end_included: true };
                match range.includes(&x) {
                    Some(b) => Ok(Value::Bool(b)),
                    None => self.soft(|| format!("{} is not comparable with the ends of `between`", shown(&x))),
                }
            }
            In(x, tests) => {
                let x = self.eval(x, locals)?;
                self.eval_in(&x, tests, locals)
            }
            InstanceOf(x, ty) => {
                let x = self.eval(x, locals)?;
                Ok(Value::Bool(instance_of(&x, ty)))
            }
            If(c, t, e) => {
                let c = self.eval(c, locals)?;
                if c.is_null() && self.budget.options.strict_nulls {
                    return Err(EvalError::new("the condition of `if` is null (strict nulls)"));
                }
                if truthy(&c) { self.eval(t, locals) } else { self.eval(e, locals) }
            }
            For(iterations, body) => {
                let mut partial: Vec<Value> = Vec::new();
                let ok = self.iterate(iterations, 0, locals, &mut |ev, locals| {
                    locals.push("partial".into(), Value::List(partial.clone().into()));
                    let v = ev.eval(body, locals);
                    locals.pop();
                    partial.push(v?);
                    ev.budget.check_list(partial.len())?;
                    Ok(true)
                })?;
                if let Flow::Null = ok {
                    return Ok(Value::Null);
                }
                Ok(Value::List(partial.into()))
            }
            Quantified(some, iterations, cond) => {
                let mut found = !*some;
                let its: Vec<crate::ast::Iteration> =
                    iterations.iter().map(|(n, e)| crate::ast::Iteration { name: n.clone(), source: e.clone(), until: None }).collect();
                let some = *some;
                let ok = self.iterate(&its, 0, locals, &mut |ev, locals| {
                    let v = truthy(&ev.eval(cond, locals)?);
                    if some && v {
                        found = true;
                        return Ok(false);
                    }
                    if !some && !v {
                        found = false;
                        return Ok(false);
                    }
                    Ok(true)
                })?;
                if let Flow::Null = ok {
                    return Ok(Value::Null);
                }
                Ok(Value::Bool(found))
            }
            Function(params, body) => Ok(Value::Function(Arc::new(crate::value::Function::Feel {
                params: params.clone(),
                body: body.clone(),
                captured: Arc::new(locals.snapshot()),
                origin: self.env.origin(),
                name: None,
            }))),
        }
    }

    /// Runs `each` for every combination of the iterations.
    fn iterate(
        &self,
        its: &[crate::ast::Iteration],
        at: usize,
        locals: &mut Locals,
        each: &mut dyn FnMut(&Self, &mut Locals) -> EvalResult<bool>,
    ) -> EvalResult<Flow> {
        if at == its.len() {
            return Ok(if each(self, locals)? { Flow::Continue } else { Flow::Stop });
        }
        let it = &its[at];
        let source = self.eval(&it.source, locals)?;
        let items: Vec<Value> = match &it.until {
            Some(until) => {
                let until = self.eval(until, locals)?;
                match (source.as_number(), until.as_number()) {
                    (Some(a), Some(b)) => number_steps(a, b, true, true),
                    _ => return Err(EvalError::new("`a..b` in a `for` needs two numbers")),
                }
            }
            None => match source {
                Value::Null => return Ok(Flow::Null),
                Value::List(list) => list.to_vec(),
                Value::Range(r) => match (r.start.as_number(), r.end.as_number()) {
                    (Some(a), Some(b)) => number_steps(a, b, r.start_included, r.end_included),
                    _ => return Err(EvalError::new("only a range of numbers can be iterated")),
                },
                // as feelin: iterating over something that is not a list gives null
                _ => return Ok(Flow::Null),
            },
        };
        self.budget.check_list(items.len())?;
        for item in items {
            locals.push(it.name.clone(), item);
            let flow = self.iterate(its, at + 1, locals, each);
            locals.pop();
            match flow? {
                Flow::Continue => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Continue)
    }

    fn eval_path(&self, expr: &Expr, locals: &mut Locals) -> EvalResult {
        if let Some((head, path, _)) = path_of(expr) {
            let (start, used) = if let Some(local) = locals.get(head) {
                (local, 0)
            } else if let Some((value, used)) = self.env.read(self.budget, head, &path)? {
                (value, used)
            } else if locals.in_filter() {
                // a field the item does not have
                return self.soft(|| format!("the item has no field \"{head}\""));
            } else if builtins::is_builtin(head) {
                (Value::Function(Arc::new(Function::Builtin(builtins::canonical(head)))), 0)
            } else {
                return Err(EvalError::new(format!("unknown name \"{head}\"")));
            };
            let mut value = start;
            for field in &path[used..] {
                value = self.field(value, field)?;
            }
            return Ok(value);
        }
        match &expr.kind {
            ExprKind::Path(base, field) => {
                let v = self.eval(base, locals)?;
                self.field(v, field)
            }
            _ => unreachable!("eval_path on a node that is no path"),
        }
    }

    /// Reads one field of a value, as `a.b` does.
    pub fn field(&self, value: Value, name: &str) -> EvalResult {
        match value {
            Value::Null => self.soft(|| format!("\"{name}\" of null")),
            Value::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items.iter() {
                    out.push(self.field(item.clone(), name)?);
                }
                Ok(Value::List(out.into()))
            }
            Value::Map(map) => match map.get(name) {
                Some(v) => Ok(v.clone()),
                None => self.soft(|| format!("no key \"{name}\"")),
            },
            Value::Host(host) => {
                let v = host.read().map_err(|e| EvalError::new(e.0))?;
                self.field(v, name)
            }
            other => match property(&other, name) {
                Some(v) => Ok(v),
                // as scripted-yaml reports it: a field of text, a number or a boolean is a mistake
                None => Err(EvalError::new(format!("property \"{name}\" not found in {} {}", type_name(&other), shown(&other)))),
            },
        }
    }

    fn eval_filter(&self, list: &Expr, cond: &Expr, locals: &mut Locals) -> EvalResult {
        let target = self.eval(list, locals)?;
        if target.is_null() {
            return self.soft(|| "a filter of null".into());
        }
        let items: Arc<[Value]> = match &target {
            Value::List(items) => items.clone(),
            other => vec![other.clone()].into(),
        };
        match filter_kind(cond) {
            FilterKind::Test => {
                let mut out = Vec::new();
                for item in items.iter() {
                    locals.push("item".into(), item.clone());
                    locals.0.push(Frame::Item(item.clone()));
                    let r = self.eval(cond, locals);
                    locals.pop();
                    locals.pop();
                    match r? {
                        Value::Bool(true) => out.push(item.clone()),
                        Value::Range(range) if range.includes(item) == Some(true) => out.push(item.clone()),
                        _ => {}
                    }
                }
                Ok(Value::List(out.into()))
            }
            FilterKind::Text => {
                let wanted = self.eval(cond, locals)?;
                Ok(Value::List(items.iter().filter(|v| v.feel_eq(&wanted) == Some(true)).cloned().collect()))
            }
            FilterKind::Index => {
                let index = self.eval(cond, locals)?;
                match index {
                    Value::Bool(true) => Ok(target),
                    Value::Bool(false) => Ok(Value::List(Vec::new().into())),
                    Value::Number(n) => {
                        let len = items.len() as i64;
                        let Some(i) = n.to_i64().filter(|i| Decimal::from(*i) == n) else {
                            return self.soft(|| format!("position {n} is not a whole number"));
                        };
                        let at = if i < 0 { len + i } else { i - 1 };
                        if i == 0 || at < 0 || at >= len {
                            return self.soft(|| format!("there is no position {i} in a list of {len}"));
                        }
                        Ok(items[at as usize].clone())
                    }
                    _ => Ok(Value::List(Vec::new().into())),
                }
            }
            FilterKind::Nothing => self.soft(|| "a filter that is neither a condition nor a position".into()),
        }
    }

    fn eval_call(&self, callee: &Expr, args: &Args, locals: &mut Locals) -> EvalResult {
        let computed = match args {
            Args::Positional(list) => {
                let mut out = Vec::with_capacity(list.len());
                for a in list {
                    out.push(self.eval(a, locals)?);
                }
                CallArgs::Positional(out)
            }
            Args::Named(list) => {
                let mut out = Vec::with_capacity(list.len());
                for (n, a) in list {
                    out.push((n.clone(), self.eval(a, locals)?));
                }
                CallArgs::Named(out)
            }
        };
        if let ExprKind::Name(name) = &callee.kind {
            if locals.has_local(name) {
                let f = locals.get(name).unwrap_or(Value::Null);
                return self.call(&f, computed, locals, Some(name));
            }
            if let Some(f) = self.env.function(self.budget, name)? {
                return self.call(&f, computed, locals, Some(name));
            }
            if builtins::is_builtin(name) {
                return builtins::call(self, builtins::canonical(name), computed, locals);
            }
            if let Some((f, 0)) = self.env.read(self.budget, name, &[])? {
                return self.call(&f, computed, locals, Some(name));
            }
            if builtins::is_unimplemented(name) {
                return Err(EvalError::new(format!("the range function \"{name}\" is not available")));
            }
            return Err(EvalError::new(format!("unknown function \"{name}\"")));
        }
        let f = self.eval(callee, locals)?;
        self.call(&f, computed, locals, None)
    }

    /// Calls a function value.
    pub fn call(&self, f: &Value, args: CallArgs, locals: &mut Locals, name: Option<&str>) -> EvalResult {
        let Value::Function(func) = f else {
            return Err(EvalError::new(format!(
                "cannot call {}: it is not a function",
                name.map(|n| format!("\"{n}\"")).unwrap_or_else(|| shown(f))
            )));
        };
        self.budget.enter()?;
        let out = self.call_inner(func, args, locals);
        self.budget.leave();
        out
    }

    fn call_inner(&self, func: &Function, args: CallArgs, locals: &mut Locals) -> EvalResult {
        match func {
            Function::Builtin(name) => builtins::call(self, name, args, locals),
            Function::Host { name, call } => {
                let args = match args {
                    CallArgs::Positional(list) => list,
                    CallArgs::Named(_) => {
                        return Err(EvalError::new(format!("the function \"{name}\" takes its arguments by position")));
                    }
                };
                call(&args).map_err(|e| EvalError::new(format!("the function \"{name}\" failed: {e}")))
            }
            Function::Feel { params, body, captured, origin, name } => {
                let mut inner = Locals(captured.iter().map(|(n, v)| Frame::Local(n.clone(), v.clone())).collect());
                match args {
                    CallArgs::Positional(list) => {
                        let mut list = list.into_iter();
                        for p in params.iter() {
                            inner.push(p.clone(), list.next().unwrap_or(Value::Null));
                        }
                    }
                    CallArgs::Named(list) => {
                        for p in params.iter() {
                            let v = list.iter().find(|(n, _)| n == p).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
                            inner.push(p.clone(), v);
                        }
                        if let Some((n, _)) = list.iter().find(|(n, _)| !params.contains(n)) {
                            return Err(EvalError::new(format!("the function has no parameter \"{n}\"")));
                        }
                    }
                }
                let rebased = origin.as_ref().and_then(|o| self.env.at(o));
                let result = match &rebased {
                    Some(env) => Evaluator { budget: self.budget, env: &**env }.eval(body, &mut inner),
                    None => self.eval(body, &mut inner),
                };
                result.map_err(|e| match name {
                    Some(n) => EvalError { message: format!("in the function \"{n}\": {}", e.message), span: None },
                    None => e,
                })
            }
        }
    }

    fn eval_in(&self, x: &Value, tests: &[Test], locals: &mut Locals) -> EvalResult {
        let mut values: Vec<(Option<CmpOp>, Value)> = Vec::new();
        for test in tests {
            match test {
                Test::Value(e) => values.push((None, self.eval(e, locals)?)),
                Test::Compare(op, e) => values.push((Some(*op), self.eval(e, locals)?)),
            }
        }
        if values.len() == 1 && values[0].0.is_none() {
            match &values[0].1 {
                Value::Null => return self.soft(|| "`in` null".into()),
                Value::List(items) => values = items.iter().map(|v| (None, v.clone())).collect(),
                _ => {}
            }
        }
        let mut unknown = false;
        for (op, test) in values {
            let result = match op {
                Some(op) => self.compare(op, x, &test)?.as_bool(),
                None => match &test {
                    Value::Range(r) => r.includes(x),
                    other => Some(other.feel_eq(x).unwrap_or(false)),
                },
            };
            match result {
                Some(true) => return Ok(Value::Bool(true)),
                Some(false) => {}
                None => unknown = true,
            }
        }
        if unknown { self.soft(|| "`in` a test that cannot be compared".into()) } else { Ok(Value::Bool(false)) }
    }

    fn compare(&self, op: CmpOp, left: &Value, right: &Value) -> EvalResult {
        match op {
            CmpOp::Eq | CmpOp::Ne => match left.feel_eq(right) {
                Some(b) => Ok(Value::Bool(if op == CmpOp::Eq { b } else { !b })),
                None => self.soft(|| format!("{} and {} cannot be compared", shown(left), shown(right))),
            },
            _ => {
                let ord = left.feel_cmp(right);
                match ord {
                    Some(o) => Ok(Value::Bool(match op {
                        CmpOp::Lt => o.is_lt(),
                        CmpOp::Le => o.is_le(),
                        CmpOp::Gt => o.is_gt(),
                        _ => o.is_ge(),
                    })),
                    None => self.soft(|| format!("{} and {} cannot be compared", shown(left), shown(right))),
                }
            }
        }
    }

    fn arith(&self, op: ArithOp, left: Value, right: Value) -> EvalResult {
        let invalid = || EvalError::new(format!("can't {} {} to {}", arith_word(op), shown(&right), shown(&left)));
        use Value::*;
        let out = match (op, &left, &right) {
            (_, Number(a), Number(b)) => {
                let r = match op {
                    ArithOp::Add => a.checked_add(*b),
                    ArithOp::Sub => a.checked_sub(*b),
                    ArithOp::Mul => a.checked_mul(*b),
                    ArithOp::Div => {
                        if b.is_zero() {
                            return Err(EvalError::new(format!("can't divide {} by zero", shown(&left))));
                        }
                        a.checked_div(*b)
                    }
                    ArithOp::Pow => power(*a, *b),
                };
                match r {
                    Some(n) => Number(n.normalize()),
                    None => return Err(EvalError::new(format!("the result of {} is too large", arith_word(op)))),
                }
            }
            (ArithOp::Add, String(a), String(b)) => {
                self.budget.check_text(a.len() + b.len())?;
                let mut s = std::string::String::with_capacity(a.len() + b.len());
                s.push_str(a);
                s.push_str(b);
                String(s.into())
            }
            (ArithOp::Mul | ArithOp::Div, DayTimeDuration(_) | YearMonthDuration(_), _)
            | (ArithOp::Mul, Number(_), DayTimeDuration(_) | YearMonthDuration(_)) => match duration_arith(op, &left, &right) {
                Some(v) => v,
                None => return Err(invalid()),
            },
            (ArithOp::Add | ArithOp::Sub, _, _) => {
                let sign = if op == ArithOp::Add { 1 } else { -1 };
                match temporal_arith(&left, &right, sign) {
                    Some(v) => v,
                    None => return Err(invalid()),
                }
            }
            _ => return Err(invalid()),
        };
        Ok(out)
    }
}

fn nanos(d: &Duration) -> Decimal {
    Decimal::from(d.num_seconds()) * Decimal::from(1_000_000_000) + Decimal::from(d.subsec_nanos())
}

fn from_nanos(n: Decimal) -> Option<Duration> {
    let whole = n.round().to_i64()?;
    Some(Duration::nanoseconds(whole))
}

/// Duration times or divided by a number, and a duration divided by a duration.
fn duration_arith(op: ArithOp, left: &Value, right: &Value) -> Option<Value> {
    use Value::*;
    match (op, left, right) {
        (ArithOp::Mul, DayTimeDuration(d), Number(n)) | (ArithOp::Mul, Number(n), DayTimeDuration(d)) => {
            from_nanos(nanos(d).checked_mul(*n)?).map(DayTimeDuration)
        }
        (ArithOp::Div, DayTimeDuration(d), Number(n)) if !n.is_zero() => from_nanos(nanos(d).checked_div(*n)?).map(DayTimeDuration),
        (ArithOp::Div, DayTimeDuration(a), DayTimeDuration(b)) if !b.is_zero() => Some(Number(nanos(a).checked_div(nanos(b))?.normalize())),
        (ArithOp::Mul, YearMonthDuration(m), Number(n)) | (ArithOp::Mul, Number(n), YearMonthDuration(m)) => {
            Some(YearMonthDuration((Decimal::from(*m) * *n).trunc().to_i64()?))
        }
        (ArithOp::Div, YearMonthDuration(m), Number(n)) if !n.is_zero() => {
            Some(YearMonthDuration((Decimal::from(*m) / *n).trunc().to_i64()?))
        }
        (ArithOp::Div, YearMonthDuration(a), YearMonthDuration(b)) if *b != 0 => {
            Some(Number((Decimal::from(*a) / Decimal::from(*b)).normalize()))
        }
        _ => None,
    }
}

fn number_steps(a: Decimal, b: Decimal, start_included: bool, end_included: bool) -> Vec<Value> {
    let mut out = Vec::new();
    let step = if a > b { Decimal::NEGATIVE_ONE } else { Decimal::ONE };
    let mut i = a;
    loop {
        let first = i == a;
        let last = i == b;
        if !(first && !start_included) && !(last && !end_included) {
            out.push(Value::Number(i));
        }
        if last || out.len() > 10_000_000 {
            break;
        }
        if (step.is_sign_positive() && i > b) || (step.is_sign_negative() && i < b) {
            break;
        }
        i += step;
        if (step.is_sign_positive() && i > b) || (step.is_sign_negative() && i < b) {
            break;
        }
    }
    out
}

fn power(a: Decimal, b: Decimal) -> Option<Decimal> {
    if b.fract().is_zero() {
        let e = b.to_i64()?;
        if e >= 0 {
            let mut r = Decimal::ONE;
            for _ in 0..e.min(4096) {
                r = r.checked_mul(a)?;
            }
            Some(r)
        } else {
            let mut r = Decimal::ONE;
            for _ in 0..(-e).min(4096) {
                r = r.checked_mul(a)?;
            }
            Decimal::ONE.checked_div(r)
        }
    } else {
        a.checked_powd(b)
    }
}

/// Makes a range value, as `[a..b]` does.
pub fn make_range(start: Value, end: Value, start_included: bool, end_included: bool) -> EvalResult {
    let ok = |v: &Value| {
        matches!(
            v,
            Value::Null
                | Value::Number(_)
                | Value::String(_)
                | Value::Date(_)
                | Value::Time(_)
                | Value::DateTime(_)
                | Value::DayTimeDuration(_)
                | Value::YearMonthDuration(_)
        )
    };
    let same = start.is_null() || end.is_null() || std::mem::discriminant(&start) == std::mem::discriminant(&end);
    if !ok(&start) || !ok(&end) || !same {
        return Err(EvalError::new(format!("unsupported range: {}..{}", start.to_feel_string(), end.to_feel_string())));
    }
    let start_included = start_included && !start.is_null();
    let end_included = end_included && !end.is_null();
    Ok(Value::Range(Arc::new(Range { start, end, start_included, end_included })))
}

/// `@"…"`: a date, time, date-time or duration.
pub fn temporal_literal(text: &str) -> EvalResult {
    let bytes = text.as_bytes();
    let value = if text.starts_with('P') || text.starts_with("-P") {
        temporal::parse_duration(text).map(|d| match d {
            ParsedDuration::DayTime(d) => Value::DayTimeDuration(d),
            ParsedDuration::YearMonth(m) => Value::YearMonthDuration(m),
        })
    } else if bytes.len() >= 8 && bytes[2] == b':' && bytes[5] == b':' {
        temporal::parse_time(text).map(Value::Time)
    } else if text.contains('T') {
        temporal::parse_date_time(text).map(Value::DateTime)
    } else {
        temporal::parse_date(text).map(Value::Date)
    };
    value.ok_or_else(|| EvalError::new(format!("@\"{text}\" is not a valid temporal literal")))
}

/// Date + duration and the other arithmetic on dates, times and durations. None: not defined.
pub fn temporal_arith(left: &Value, right: &Value, sign: i64) -> Option<Value> {
    use Value::*;
    let signed = |d: &Duration| if sign > 0 { Some(*d) } else { Duration::zero().checked_sub(d) };
    let shift_dt = |dt: &temporal::DateTime, d: &Duration| -> Option<Value> {
        Some(DateTime(temporal::DateTime { date_time: dt.date_time.checked_add_signed(signed(d)?)?, offset: dt.offset }))
    };
    let months_dt = |dt: &temporal::DateTime, m: i64| -> Option<Value> {
        let date = temporal::add_months(dt.date_time.date(), m)?;
        Some(DateTime(temporal::DateTime { date_time: date.and_time(dt.date_time.time()), offset: dt.offset }))
    };
    match (left, right) {
        (DayTimeDuration(a), DayTimeDuration(b)) => Some(DayTimeDuration(a.checked_add(&signed(b)?)?)),
        (YearMonthDuration(a), YearMonthDuration(b)) => Some(YearMonthDuration(a.checked_add(sign.checked_mul(*b)?)?)),
        (Date(d), DayTimeDuration(dur)) => Some(Date(d.and_hms_opt(0, 0, 0)?.checked_add_signed(signed(dur)?)?.date())),
        (DayTimeDuration(dur), Date(d)) if sign > 0 => Some(Date(d.and_hms_opt(0, 0, 0)?.checked_add_signed(*dur)?.date())),
        (Date(d), YearMonthDuration(m)) => temporal::add_months(*d, sign * m).map(Date),
        (YearMonthDuration(m), Date(d)) if sign > 0 => temporal::add_months(*d, *m).map(Date),
        (DateTime(dt), DayTimeDuration(dur)) => shift_dt(dt, dur),
        (DayTimeDuration(dur), DateTime(dt)) if sign > 0 => shift_dt(dt, dur),
        (DateTime(dt), YearMonthDuration(m)) => months_dt(dt, sign * m),
        (YearMonthDuration(m), DateTime(dt)) if sign > 0 => months_dt(dt, *m),
        (Time(t), DayTimeDuration(dur)) => {
            let (time, _) = t.time.overflowing_add_signed(signed(dur)?);
            Some(Time(temporal::Time { time, offset: t.offset }))
        }
        (DayTimeDuration(dur), Time(t)) if sign > 0 => {
            let (time, _) = t.time.overflowing_add_signed(*dur);
            Some(Time(temporal::Time { time, offset: t.offset }))
        }
        (Date(a), Date(b)) if sign < 0 => Some(DayTimeDuration(a.signed_duration_since(*b))),
        (DateTime(a), DateTime(b)) if sign < 0 => {
            if a.offset.is_some() != b.offset.is_some() {
                return None;
            }
            Some(DayTimeDuration(a.utc().signed_duration_since(b.utc())))
        }
        (Date(a), DateTime(b)) if sign < 0 => {
            let a = temporal::DateTime { date_time: a.and_hms_opt(0, 0, 0)?, offset: b.offset };
            Some(DayTimeDuration(a.utc().signed_duration_since(b.utc())))
        }
        (DateTime(a), Date(b)) if sign < 0 => {
            let b = temporal::DateTime { date_time: b.and_hms_opt(0, 0, 0)?, offset: a.offset };
            Some(DayTimeDuration(a.utc().signed_duration_since(b.utc())))
        }
        (Time(a), Time(b)) if sign < 0 => {
            let secs = |t: &temporal::Time| {
                t.time.num_seconds_from_midnight() as i64 * 1_000_000_000 + t.time.nanosecond() as i64
                    - t.offset.map(|o| o.local_minus_utc() as i64 * 1_000_000_000).unwrap_or(0)
            };
            Some(DayTimeDuration(Duration::nanoseconds(secs(a) - secs(b))))
        }
        _ => None,
    }
}

/// `x.year` and the other properties of dates, times, durations and ranges.
pub fn property(value: &Value, name: &str) -> Option<Value> {
    use chrono::Datelike;
    let date_props = |d: &NaiveDate| -> Option<Value> {
        Some(match name {
            "year" => Value::from(d.year() as i64),
            "month" => Value::from(d.month() as i64),
            "day" => Value::from(d.day() as i64),
            "weekday" => Value::from(d.weekday().number_from_monday() as i64),
            _ => return None,
        })
    };
    let time_props = |t: &Time| -> Option<Value> {
        Some(match name {
            "hour" => Value::from(t.time.hour() as i64),
            "minute" => Value::from(t.time.minute() as i64),
            "second" => Value::from(t.time.second() as i64),
            "time offset" | "time_offset" => match t.offset {
                Some(o) => Value::DayTimeDuration(Duration::seconds(o.local_minus_utc() as i64)),
                None => Value::Null,
            },
            "timezone" => Value::Null,
            _ => return None,
        })
    };
    match value {
        Value::Date(d) => date_props(d),
        Value::Time(t) => time_props(t),
        Value::DateTime(DateTime { date_time, offset }) => {
            date_props(&date_time.date()).or_else(|| time_props(&Time { time: date_time.time(), offset: *offset }))
        }
        Value::DayTimeDuration(d) => {
            let total = d.num_seconds();
            Some(match name {
                "days" => Value::from(total / 86_400),
                "hours" => Value::from((total % 86_400) / 3600),
                "minutes" => Value::from((total % 3600) / 60),
                "seconds" => Value::from(total % 60),
                _ => return None,
            })
        }
        Value::YearMonthDuration(m) => Some(match name {
            "years" => Value::from(m / 12),
            "months" => Value::from(m % 12),
            _ => return None,
        }),
        Value::Range(r) => Some(match name {
            "start" => r.start.clone(),
            "end" => r.end.clone(),
            "start included" | "start_included" => Value::Bool(r.start_included),
            "end included" | "end_included" => Value::Bool(r.end_included),
            _ => return None,
        }),
        _ => None,
    }
}

/// `x instance of T`.
pub fn instance_of(value: &Value, ty: &TypeName) -> bool {
    match ty {
        TypeName::Named(name) => match &**name {
            "Any" => !value.is_null(),
            "Null" | "null" => value.is_null(),
            "number" => matches!(value, Value::Number(_)),
            "string" => matches!(value, Value::String(_)),
            "boolean" => matches!(value, Value::Bool(_)),
            "date" => matches!(value, Value::Date(_)),
            "time" => matches!(value, Value::Time(_)),
            "date and time" => matches!(value, Value::DateTime(_)),
            "days and time duration" => matches!(value, Value::DayTimeDuration(_)),
            "years and months duration" => matches!(value, Value::YearMonthDuration(_)),
            "list" => matches!(value, Value::List(_)),
            "context" => matches!(value, Value::Map(_)),
            "range" => matches!(value, Value::Range(_)),
            "function" => matches!(value, Value::Function(_)),
            _ => false,
        },
        TypeName::List(inner) => match value {
            Value::List(items) => items.iter().all(|v| v.is_null() || instance_of(v, inner)),
            _ => false,
        },
        TypeName::Context(entries) => match value {
            Value::Map(map) => entries.iter().all(|(k, t)| map.get(k).is_some_and(|v| instance_of(v, t))),
            _ => false,
        },
        TypeName::Range(inner) => match value {
            Value::Range(r) => [&r.start, &r.end].iter().all(|v| v.is_null() || instance_of(v, inner)),
            _ => false,
        },
        TypeName::Function(..) => matches!(value, Value::Function(_)),
    }
}
