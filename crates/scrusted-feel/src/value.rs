//! The values formulas compute with (SPEC 3.3).

use chrono::{Duration, NaiveDate};
use indexmap::IndexMap;
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use std::any::Any;
use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use crate::ast::Expr;
use crate::temporal::{self, DateTime, Time};

/// A map of values; key order is kept as written.
pub type Map = IndexMap<Arc<str>, Value>;

/// An opaque token an environment gives a function value, so that the function's body later
/// reads names where it was written (SPEC 4.7).
pub type Origin = Arc<dyn Any + Send + Sync>;

/// A function an application passes, called with the computed arguments.
pub type HostFn = Arc<dyn Fn(&[Value]) -> Result<Value, HostError> + Send + Sync>;

/// What a host function or a marker's value reports when it fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostError(pub String);

impl HostError {
    /// An error with this message.
    pub fn new(message: impl Into<String>) -> Self {
        HostError(message.into())
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HostError {}

impl From<String> for HostError {
    fn from(message: String) -> Self {
        HostError(message)
    }
}

impl From<&str> for HostError {
    fn from(message: &str) -> Self {
        HostError(message.into())
    }
}

/// What a marker function returned when it is not a plain value: kept, and read only when a
/// formula reads the marked key (SPEC 5.7).
pub trait HostValue: Send + Sync + Any + fmt::Debug {
    /// Called when a formula reads the marked key. At most once per resolve.
    fn read(&self) -> Result<Value, HostError>;

    /// The value in a JSON result. None: shown as its debug text.
    fn serialize(&self) -> Option<serde_json::Value> {
        None
    }
}

/// A function value: written in FEEL, built in, or passed by the application.
#[derive(Clone)]
pub enum Function {
    /// `function(a, b) body`
    Feel {
        /// Parameter names.
        params: Arc<[Arc<str>]>,
        /// The body.
        body: Arc<Expr>,
        /// The local names in scope where it was written.
        captured: Arc<Vec<(Arc<str>, Value)>>,
        /// Where it was written, for the environment.
        origin: Option<Origin>,
        /// The name it goes by, for messages: a `$functions` key.
        name: Option<Arc<str>>,
    },
    /// A built-in function by name.
    Builtin(&'static str),
    /// A function the application passes.
    Host {
        /// Its name, for messages.
        name: Arc<str>,
        /// The function.
        call: HostFn,
    },
}

impl fmt::Debug for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Function::Feel { params, name, .. } => write!(f, "function {}({})", name.as_deref().unwrap_or(""), params.join(", ")),
            Function::Builtin(name) => write!(f, "built-in {name}"),
            Function::Host { name, .. } => write!(f, "host {name}"),
        }
    }
}

/// A range: `[1..5]`, `(1..5)`, `< 5`. A missing end is `Null`.
#[derive(Debug, Clone, PartialEq)]
pub struct Range {
    /// Lower end; null when open.
    pub start: Value,
    /// Upper end; null when open.
    pub end: Value,
    /// The lower end is part of it.
    pub start_included: bool,
    /// The upper end is part of it.
    pub end_included: bool,
}

/// A value of a formula.
#[derive(Clone)]
pub enum Value {
    /// `null`
    Null,
    /// `true`, `false`
    Bool(bool),
    /// A decimal number.
    Number(Decimal),
    /// Text.
    String(Arc<str>),
    /// A list.
    List(Arc<[Value]>),
    /// A map (a FEEL context), key order kept.
    Map(Arc<Map>),
    /// A date.
    Date(NaiveDate),
    /// A time of day.
    Time(Time),
    /// A date and time.
    DateTime(DateTime),
    /// `P1DT12H`
    DayTimeDuration(Duration),
    /// `P1Y2M`, in months.
    YearMonthDuration(i64),
    /// A range.
    Range(Arc<Range>),
    /// A function.
    Function(Arc<Function>),
    /// What a marker function returned (SPEC 5.7).
    Host(Arc<dyn HostValue>),
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Host(h) => write!(f, "Host({h:?})"),
            Value::Function(func) => write!(f, "{func:?}"),
            Value::String(s) => write!(f, "{s:?}"),
            other => f.write_str(&other.to_feel_string()),
        }
    }
}

impl PartialEq for Value {
    /// FEEL's `=`, where null (not comparable) counts as not equal.
    fn eq(&self, other: &Self) -> bool {
        self.feel_eq(other) == Some(true)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Self {
        Value::Number(Decimal::from(n))
    }
}

impl From<i32> for Value {
    fn from(n: i32) -> Self {
        Value::Number(Decimal::from(n))
    }
}

impl From<usize> for Value {
    fn from(n: usize) -> Self {
        Value::Number(Decimal::from(n))
    }
}

impl From<Decimal> for Value {
    fn from(n: Decimal) -> Self {
        Value::Number(n.normalize())
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::String(s.into())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::String(s.into())
    }
}

impl From<Vec<Value>> for Value {
    fn from(list: Vec<Value>) -> Self {
        Value::List(list.into())
    }
}

impl From<Map> for Value {
    fn from(map: Map) -> Self {
        Value::Map(Arc::new(map))
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map(Into::into).unwrap_or(Value::Null)
    }
}

/// The FEEL name of a value's type, for messages: `number`, `string`, `list`, …
pub fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::List(_) => "list",
        Value::Map(_) => "context",
        Value::Date(_) => "date",
        Value::Time(_) => "time",
        Value::DateTime(_) => "date and time",
        Value::DayTimeDuration(_) => "days and time duration",
        Value::YearMonthDuration(_) => "years and months duration",
        Value::Range(_) => "range",
        Value::Function(_) => "function",
        Value::Host(_) => "host value",
    }
}

/// Prints a number as JavaScript's `String(n)` does, so text matches scripted-yaml: `1.5`, `1e+21`.
pub fn format_number(n: &Decimal) -> String {
    let n = n.normalize();
    if n.is_zero() {
        return "0".into();
    }
    let abs = n.abs();
    let big = Decimal::from_i128_with_scale(1, 0) * Decimal::from(10u64.pow(18)) * Decimal::from(1000);
    let small = Decimal::new(1, 6);
    if abs < big && abs >= small {
        return n.to_string();
    }
    // exponent form: digits d.ddd e±x
    let digits: String = abs.mantissa().to_string();
    let digits = digits.trim_end_matches('0');
    let exponent = abs.mantissa().to_string().len() as i64 - 1 - abs.scale() as i64;
    let mut out = String::new();
    if n.is_sign_negative() {
        out.push('-');
    }
    out.push_str(&digits[..1]);
    if digits.len() > 1 {
        out.push('.');
        out.push_str(&digits[1..]);
    }
    out.push('e');
    if exponent >= 0 {
        out.push('+');
    }
    out.push_str(&exponent.to_string());
    out
}

fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

impl Value {
    /// A text value.
    pub fn text(s: impl Into<Arc<str>>) -> Value {
        Value::String(s.into())
    }

    /// A map value from pairs.
    pub fn map<K: Into<Arc<str>>>(pairs: impl IntoIterator<Item = (K, Value)>) -> Value {
        Value::Map(Arc::new(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect()))
    }

    /// True for `null`.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// The text, when it is text.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// The boolean, when it is one.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The number, when it is one.
    pub fn as_number(&self) -> Option<Decimal> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// The items, when it is a list.
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    /// The entries, when it is a map.
    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    /// A number from an `f64`; null when it is not finite.
    pub fn from_f64(f: f64) -> Value {
        Decimal::from_f64(f).map(|d| Value::Number(d.normalize())).unwrap_or(Value::Null)
    }

    /// The number as `f64`.
    pub fn to_f64(&self) -> Option<f64> {
        self.as_number().and_then(|d| d.to_f64())
    }

    /// FEEL's `string(x)`: text as it is, everything else as FEEL prints it.
    pub fn to_feel_string(&self) -> String {
        self.show(false)
    }

    /// Text as it is; any other value as JSON-like text, the way `{{ }}` renders it.
    pub fn to_text(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::String(s) => s.to_string(),
            Value::List(_) | Value::Map(_) => crate::json::to_json(self).to_string(),
            Value::Host(h) => h.serialize().map(|j| j.to_string()).unwrap_or_else(|| format!("{h:?}")),
            Value::Bool(_) | Value::Number(_) => self.to_feel_string(),
            // JSON.stringify of a temporal value: its text in quotes
            other => format!("\"{}\"", other.to_feel_string()),
        }
    }

    fn show(&self, wrap: bool) -> String {
        match self {
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => format_number(n),
            Value::String(s) => {
                if wrap {
                    quote(s)
                } else {
                    s.to_string()
                }
            }
            Value::List(items) => {
                let parts: Vec<String> = items.iter().map(|v| v.show(true)).collect();
                format!("[{}]", parts.join(", "))
            }
            Value::Map(map) => {
                let parts: Vec<String> = map
                    .iter()
                    .map(|(k, v)| {
                        let key = if k.chars().all(|c| c.is_alphanumeric() || c == '_') { k.to_string() } else { quote(k) };
                        format!("{key}: {}", v.show(true))
                    })
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
            Value::Date(d) => temporal::format_date(d),
            Value::Time(t) => temporal::format_time(t),
            Value::DateTime(dt) => temporal::format_date_time(dt),
            Value::DayTimeDuration(d) => temporal::format_day_time(d),
            Value::YearMonthDuration(m) => temporal::format_year_month(*m),
            Value::Range(_) => "<range>".into(),
            Value::Function(_) => "<function>".into(),
            Value::Host(h) => format!("{h:?}"),
        }
    }

    /// FEEL's `=`: Some(true) or Some(false), or None when the two cannot be compared
    /// (different types: `"5" = 5`).
    pub fn feel_eq(&self, other: &Value) -> Option<bool> {
        feel_equals(self, other, false)
    }

    /// FEEL's `is`: the same type and the same value.
    pub fn same(&self, other: &Value) -> bool {
        feel_equals(self, other, true) == Some(true)
    }

    /// FEEL's `<`, `>`: an order, or None when the two cannot be ordered.
    pub fn feel_cmp(&self, other: &Value) -> Option<Ordering> {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => Some(a.cmp(b)),
            (Value::String(a), Value::String(b)) => Some(utf16_cmp(a, b)),
            (Value::Date(a), Value::Date(b)) => Some(a.cmp(b)),
            (Value::Time(a), Value::Time(b)) => a.compare(b),
            (Value::DateTime(a), Value::DateTime(b)) => a.compare(b),
            (Value::DayTimeDuration(a), Value::DayTimeDuration(b)) => Some(a.cmp(b)),
            (Value::YearMonthDuration(a), Value::YearMonthDuration(b)) => Some(a.cmp(b)),
            _ => None,
        }
    }
}

/// Orders text as JavaScript does: by UTF-16 code units.
fn utf16_cmp(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

fn feel_equals(a: &Value, b: &Value, strict: bool) -> Option<bool> {
    // feelin: a list of fewer than two items is compared as its only item
    let a = unwrap_single(a);
    let b = unwrap_single(b);
    match (a, b) {
        (Value::Null, Value::Null) => Some(true),
        (Value::Null, _) | (_, Value::Null) => Some(false),
        (Value::Bool(x), Value::Bool(y)) => Some(x == y),
        (Value::Number(x), Value::Number(y)) => Some(x == y),
        (Value::String(x), Value::String(y)) => Some(x == y),
        (Value::List(x), Value::List(y)) => {
            if x.len() != y.len() {
                return Some(false);
            }
            Some(x.iter().zip(y.iter()).all(|(p, q)| feel_equals(p, q, strict) == Some(true)))
        }
        (Value::Map(x), Value::Map(y)) => {
            if x.len() != y.len() {
                return Some(false);
            }
            Some(x.iter().all(|(k, v)| y.get(k).is_some_and(|w| feel_equals(v, w, strict) == Some(true))))
        }
        (Value::Date(x), Value::Date(y)) => Some(x == y),
        (Value::Time(x), Value::Time(y)) => {
            if x.offset.is_some() != y.offset.is_some() {
                return Some(false);
            }
            if strict && x.offset != y.offset {
                return Some(false);
            }
            Some(x.compare(y) == Some(Ordering::Equal))
        }
        (Value::DateTime(x), Value::DateTime(y)) => {
            if x.offset.is_some() != y.offset.is_some() {
                return Some(false);
            }
            if strict && x.offset != y.offset {
                return Some(false);
            }
            Some(x.compare(y) == Some(Ordering::Equal))
        }
        (Value::Date(_) | Value::Time(_) | Value::DateTime(_), Value::Date(_) | Value::Time(_) | Value::DateTime(_)) => {
            if strict {
                Some(false)
            } else {
                None
            }
        }
        (Value::DayTimeDuration(x), Value::DayTimeDuration(y)) => Some(x == y),
        (Value::YearMonthDuration(x), Value::YearMonthDuration(y)) => Some(x == y),
        (Value::Range(x), Value::Range(y)) => Some(
            x.start_included == y.start_included
                && x.end_included == y.end_included
                && feel_equals(&x.start, &y.start, strict) == Some(true)
                && feel_equals(&x.end, &y.end, strict) == Some(true),
        ),
        (Value::Function(x), Value::Function(y)) => Some(Arc::ptr_eq(x, y)),
        (Value::Host(x), Value::Host(y)) => Some(Arc::ptr_eq(x, y)),
        _ => {
            if strict {
                Some(false)
            } else {
                None
            }
        }
    }
}

fn unwrap_single(v: &Value) -> &Value {
    match v {
        Value::List(items) if items.len() == 1 => &items[0],
        Value::List(items) if items.is_empty() => &Value::Null,
        other => other,
    }
}

impl Range {
    /// True, false, or None when the value cannot be compared with the ends.
    pub fn includes(&self, value: &Value) -> Option<bool> {
        if self.start.is_null() && self.end.is_null() {
            return None;
        }
        if value.is_null() {
            return None;
        }
        if let Value::Range(inner) = value {
            return Some(self.includes_range(inner));
        }
        let (mut start, mut end, mut si, mut ei) = (&self.start, &self.end, self.start_included, self.end_included);
        if !start.is_null() && !end.is_null() && start.feel_cmp(end) == Some(Ordering::Greater) {
            std::mem::swap(&mut start, &mut end);
            std::mem::swap(&mut si, &mut ei);
        }
        let after_start = if start.is_null() {
            true
        } else {
            match value.feel_cmp(start)? {
                Ordering::Greater => true,
                Ordering::Equal => si,
                Ordering::Less => false,
            }
        };
        let before_end = if end.is_null() {
            true
        } else {
            match value.feel_cmp(end)? {
                Ordering::Less => true,
                Ordering::Equal => ei,
                Ordering::Greater => false,
            }
        };
        Some(after_start && before_end)
    }

    fn includes_range(&self, inner: &Range) -> bool {
        let start_ok = self.start.is_null()
            || (!inner.start.is_null()
                && match self.start.feel_cmp(&inner.start) {
                    Some(Ordering::Less) => true,
                    Some(Ordering::Equal) => self.start_included || !inner.start_included,
                    _ => false,
                });
        let end_ok = self.end.is_null()
            || (!inner.end.is_null()
                && match self.end.feel_cmp(&inner.end) {
                    Some(Ordering::Greater) => true,
                    Some(Ordering::Equal) => self.end_included || !inner.end_included,
                    _ => false,
                });
        start_ok && end_ok
    }
}
