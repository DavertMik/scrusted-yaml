//! The built-in functions (SPEC 3.6): exactly those of scripted-yaml's `docs/functions.md`.
//!
//! Written for `scrusted-feel`'s `Value`, with `feelin`'s and dsntk's built-ins as references
//! (SPEC 10.1).

mod case;
mod display;
mod slug_table;

use chrono::{Datelike, NaiveDate, NaiveTime};
use rust_decimal::prelude::{MathematicalOps, ToPrimitive};
use rust_decimal::{Decimal, RoundingStrategy};
use std::str::FromStr;
use std::sync::Arc;

use crate::eval::{CallArgs, EvalError, EvalResult, Evaluator, Locals};
use crate::temporal::{self, DateTime, ParsedDuration, Time};
use crate::value::{Map, Value};

pub use case::{camel_case, capital_case, kebab_case, pascal_case, slug, snake_case};
pub use display::DISPLAY_FUNCTIONS;

/// The one-word text functions scripted-yaml adds.
pub const TEXT_FUNCTIONS: &[&str] =
    &["trim", "lowercase", "uppercase", "capitalize", "slug", "snakecase", "kebabcase", "camelcase", "pascalcase", "titlecase"];

/// The one-word map functions scripted-yaml adds: `dig(map, key)` is `get value(map, key)`.
pub const MAP_FUNCTIONS: &[&str] = &["dig"];

/// True for a function scripted-yaml adds to FEEL's: a one-word text, display or map function.
pub fn is_own(name: &str) -> bool {
    TEXT_FUNCTIONS.contains(&name) || MAP_FUNCTIONS.contains(&name) || display_params(name).is_some() || VALUE_FUNCTIONS.contains(&name)
}

/// The value functions scripted-yaml adds, or puts in place of FEEL's: `presence(a, b, …)` and a lenient `number`.
pub const VALUE_FUNCTIONS: &[&str] = &["presence", "positive", "number"];

/// The parameters of a display function, as an error message names them: `count, word` for `plural`.
pub fn display_params(name: &str) -> Option<&'static str> {
    DISPLAY_FUNCTIONS.iter().find(|(n, _)| *n == name).map(|(_, params)| *params)
}

/// Every built-in function with its parameter names (for named arguments).
pub const BUILTINS: &[(&str, &[&str])] = &[
    ("trim", &["text"]),
    ("lowercase", &["text"]),
    ("uppercase", &["text"]),
    ("capitalize", &["text"]),
    ("slug", &["text"]),
    ("snakecase", &["text"]),
    ("kebabcase", &["text"]),
    ("camelcase", &["text"]),
    ("pascalcase", &["text"]),
    ("titlecase", &["text"]),
    ("dig", &["map", "key"]),
    ("plural", &["count", "word", "plural"]),
    ("sentence", &["list", "word"]),
    ("truncate", &["text", "length"]),
    ("fixed", &["number", "digits"]),
    ("grouped", &["number", "digits"]),
    ("ordinal", &["number"]),
    ("relative", &["when", "from"]),
    ("presence", &["values"]),
    ("positive", &["value", "default"]),
    ("number", &["from", "grouping separator", "decimal separator"]),
    ("string", &["from"]),
    ("date", &["year", "month", "day", "from"]),
    ("date and time", &["date", "time", "from"]),
    ("time", &["hour", "minute", "second", "offset", "from"]),
    ("duration", &["from"]),
    ("years and months duration", &["from", "to"]),
    ("now", &[]),
    ("today", &[]),
    ("not", &["negand"]),
    ("substring", &["string", "start position", "length"]),
    ("string length", &["string"]),
    ("upper case", &["string"]),
    ("lower case", &["string"]),
    ("substring before", &["string", "match"]),
    ("substring after", &["string", "match"]),
    ("replace", &["input", "pattern", "replacement", "flags"]),
    ("contains", &["string", "match"]),
    ("matches", &["input", "pattern", "flags"]),
    ("starts with", &["string", "match"]),
    ("ends with", &["string", "match"]),
    ("split", &["string", "delimiter"]),
    ("string join", &["list", "delimiter"]),
    ("list contains", &["list", "element"]),
    ("list replace", &["list", "position", "newItem", "match"]),
    ("count", &["list"]),
    ("min", &["list"]),
    ("max", &["list"]),
    ("sum", &["list"]),
    ("mean", &["list"]),
    ("all", &["list"]),
    ("any", &["list"]),
    ("sublist", &["list", "start", "length"]),
    ("append", &["list", "item"]),
    ("concatenate", &["list"]),
    ("insert before", &["list", "position", "newItem"]),
    ("remove", &["list", "position"]),
    ("reverse", &["list"]),
    ("index of", &["list", "match"]),
    ("union", &["list"]),
    ("distinct values", &["list"]),
    ("flatten", &["list"]),
    ("product", &["list"]),
    ("median", &["list"]),
    ("stddev", &["list"]),
    ("mode", &["list"]),
    ("decimal", &["n", "scale"]),
    ("floor", &["n", "scale"]),
    ("ceiling", &["n", "scale"]),
    ("abs", &["n"]),
    ("round up", &["n", "scale"]),
    ("round down", &["n", "scale"]),
    ("round half up", &["n", "scale"]),
    ("round half down", &["n", "scale"]),
    ("modulo", &["dividend", "divisor"]),
    ("sqrt", &["number"]),
    ("log", &["number"]),
    ("exp", &["number"]),
    ("odd", &["number"]),
    ("even", &["number"]),
    ("is", &["value1", "value2"]),
    ("before", &["a", "b"]),
    ("after", &["a", "b"]),
    ("meets", &["range1", "range2"]),
    ("met by", &["range1", "range2"]),
    ("overlaps", &["range1", "range2"]),
    ("includes", &["range", "value"]),
    ("day of year", &["date"]),
    ("day of week", &["date"]),
    ("month of year", &["date"]),
    ("week of year", &["date"]),
    ("sort", &["list", "precedes"]),
    ("get value", &["m", "key"]),
    ("get entries", &["m"]),
    ("context", &["entries"]),
    ("context merge", &["contexts"]),
    ("context put", &["context", "keys", "value", "key"]),
];

/// The range functions FEEL names and scripted-yaml does not have (SPEC 3.6).
pub const UNIMPLEMENTED: &[&str] =
    &["overlaps before", "overlaps after", "finishes", "finished by", "during", "starts", "started by", "coincides"];

fn table() -> &'static rustc_hash::FxHashMap<&'static str, &'static [&'static str]> {
    static TABLE: std::sync::OnceLock<rustc_hash::FxHashMap<&'static str, &'static [&'static str]>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| BUILTINS.iter().copied().collect())
}

/// True when a name is a built-in function.
pub fn is_builtin(name: &str) -> bool {
    table().contains_key(name)
}

/// True for the range functions that are named by FEEL but not built in.
pub fn is_unimplemented(name: &str) -> bool {
    UNIMPLEMENTED.contains(&name)
}

/// The static name of a built-in.
pub fn canonical(name: &str) -> &'static str {
    table().get_key_value(name).map(|(n, _)| *n).unwrap_or("")
}

struct Args<'e, 'a> {
    ev: &'e Evaluator<'a>,
    name: &'static str,
    values: Vec<Option<Value>>,
}

impl Args<'_, '_> {
    fn get(&self, i: usize) -> Option<&Value> {
        self.values.get(i).and_then(|v| v.as_ref())
    }

    fn given(&self, i: usize) -> bool {
        self.get(i).is_some()
    }

    fn value(&self, i: usize) -> Value {
        self.get(i).cloned().unwrap_or(Value::Null)
    }

    fn wrong(&self) -> EvalResult {
        let name = self.name;
        self.ev.budget.soft_null(|| format!("{name}() is given a value of the wrong type"))
    }

    fn fail(&self, message: impl Into<String>) -> EvalResult {
        Err(EvalError::new(format!("{}: {}", self.name, message.into())))
    }

    /// A single value, a one-item list unwrapped (as `feelin`).
    fn one(&self, i: usize) -> Option<Value> {
        match self.get(i) {
            Some(Value::List(l)) if l.len() == 1 => Some(l[0].clone()),
            Some(v) => Some(v.clone()),
            None => None,
        }
    }

    fn text(&self, i: usize) -> Option<Arc<str>> {
        match self.one(i) {
            Some(Value::String(s)) => Some(s),
            _ => None,
        }
    }

    fn number(&self, i: usize) -> Option<Decimal> {
        match self.one(i) {
            Some(Value::Number(n)) => Some(n),
            _ => None,
        }
    }

    fn list(&self, i: usize) -> Option<Arc<[Value]>> {
        match self.get(i) {
            Some(Value::List(l)) => Some(l.clone()),
            Some(Value::Null) | None => None,
            Some(other) => Some(vec![other.clone()].into()),
        }
    }

    /// The items of a function that takes a list or the values themselves: `max(1, 2)`, `max([1, 2])`.
    fn items(&self) -> Option<Vec<Value>> {
        let given: Vec<Value> = self.values.iter().map_while(|v| v.clone()).collect();
        match given.as_slice() {
            [] => None,
            [Value::List(l)] => Some(l.to_vec()),
            _ => Some(given),
        }
    }

    fn numbers(&self) -> Option<Vec<Decimal>> {
        self.items()?.iter().map(|v| v.as_number()).collect()
    }
}

fn dec(n: Decimal) -> Value {
    Value::Number(n.normalize())
}

fn list(items: Vec<Value>) -> Value {
    Value::List(items.into())
}

fn js_index(len: usize, start: i64) -> usize {
    if start < 0 { (len as i64).saturating_add(start).max(0) as usize } else { (start as usize).min(len) }
}

/// `feelin`'s `substring` and `sublist`: `_start = start < 0 ? len + start : start - 1`, then
/// JavaScript's `slice(_start, _start + length)`.
fn feel_slice(len: usize, start: Decimal, length: Option<Decimal>) -> (usize, usize) {
    let start = start.to_i64().unwrap_or(if start.is_sign_negative() { i64::MIN / 2 } else { i64::MAX / 2 });
    let from = if start < 0 { (len as i64).saturating_add(start) } else { start - 1 };
    let begin = js_index(len, from);
    let end = match length {
        None => len,
        Some(l) => js_index(len, from.saturating_add(l.to_i64().unwrap_or(i64::MAX / 2))),
    };
    (begin, end.max(begin))
}

/// Calls a built-in.
pub(crate) fn call(ev: &Evaluator<'_>, name: &'static str, args: CallArgs, locals: &mut Locals) -> EvalResult {
    let params = table().get(name).copied().unwrap_or(&[]);
    let values: Vec<Option<Value>> = match args {
        CallArgs::Positional(list) => list.into_iter().map(Some).collect(),
        CallArgs::Named(named) => {
            let mut out = vec![None; params.len()];
            for (n, v) in named {
                let n = alias(name, &n).unwrap_or(&n);
                match params.iter().position(|p| **p == *n) {
                    Some(i) => out[i] = Some(v),
                    None => return Err(EvalError::new(format!("{name}() has no parameter \"{n}\""))),
                }
            }
            out
        }
    };
    let variadic = matches!(
        name,
        "min"
            | "max"
            | "sum"
            | "mean"
            | "all"
            | "any"
            | "append"
            | "concatenate"
            | "union"
            | "product"
            | "median"
            | "stddev"
            | "mode"
            | "context"
            | "context merge"
            | "presence"
    );
    if !variadic && values.len() > params.len() {
        return ev.budget.soft_null(|| format!("{name}() takes {} arguments, not {}", params.len(), values.len()));
    }
    let a = Args { ev, name, values };
    dispatch(&a, locals)
}

/// Parameter names of the FEEL standard that `feelin` names otherwise.
fn alias(function: &str, name: &str) -> Option<&'static str> {
    Some(match (function, name) {
        ("before" | "after", "point" | "point1" | "range" | "range1") => "a",
        ("before" | "after", "point2" | "range2") => "b",
        ("includes", "point" | "range2") => "value",
        ("includes", "range1") => "range",
        ("sublist", "start position") => "start",
        ("list contains", "match") => "element",
        _ => return None,
    })
}

fn dispatch(a: &Args<'_, '_>, locals: &mut Locals) -> EvalResult {
    let ev = a.ev;
    match a.name {
        // ── text, one word ──
        "trim" | "lowercase" | "uppercase" | "capitalize" | "slug" | "snakecase" | "kebabcase" | "camelcase" | "pascalcase"
        | "titlecase" => {
            let Some(Value::String(s)) = a.get(0) else { return a.wrong() };
            let out = match a.name {
                "trim" => js_trim(s).to_string(),
                "lowercase" => s.to_lowercase(),
                "uppercase" => s.to_uppercase(),
                "capitalize" => {
                    let mut chars = s.chars();
                    match chars.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                        None => String::new(),
                    }
                }
                "slug" => slug(s),
                "snakecase" => snake_case(s),
                "kebabcase" => kebab_case(s),
                "camelcase" => camel_case(s),
                "pascalcase" => pascal_case(s),
                _ => capital_case(s),
            };
            Ok(Value::from(out))
        }
        // ── display, one word ──
        "plural" | "sentence" | "truncate" | "fixed" | "grouped" | "ordinal" | "relative" => {
            let out = match a.name {
                "plural" => display::plural(a.get(0), a.get(1), a.get(2)),
                "sentence" => display::sentence(a.get(0), a.get(1)),
                "truncate" => display::truncate(a.get(0), a.get(1)),
                "fixed" => display::fixed(a.get(0), a.get(1)),
                "grouped" => display::grouped(a.get(0), a.get(1)),
                "ordinal" => display::ordinal(a.get(0)),
                _ => {
                    let from = match a.get(1) {
                        None | Some(Value::Null) => {
                            let now = ev.budget.now();
                            Value::DateTime(DateTime { date_time: now.naive_local(), offset: Some(*now.offset()) })
                        }
                        Some(v) => v.clone(),
                    };
                    display::relative(a.get(0), &from)
                }
            };
            out.map_or_else(|| a.wrong(), |text| Ok(Value::from(text)))
        }
        // ── conversion ──
        // FEEL's number, made lenient by scripted-yaml
        "number" => lenient_number(a, true).map_or_else(|| a.wrong(), |n| Ok(dec(n))),
        // a count a person typed: the whole number in it, at least 1, or the default
        "positive" => match lenient_number(a, false) {
            Some(n) => Ok(dec(n.floor().max(Decimal::ONE))),
            None => Ok(a.value(1)),
        },
        "presence" => Ok(a.values.iter().flatten().find(|v| !blank(v)).cloned().unwrap_or(Value::Null)),
        "string" => match a.get(0) {
            None | Some(Value::Null) => Ok(Value::Null),
            Some(v) => Ok(Value::from(v.to_feel_string())),
        },
        // ── logic ──
        "not" => match a.one(0) {
            Some(Value::Bool(b)) => Ok(Value::Bool(!b)),
            _ => a.wrong(),
        },
        "is" => match (a.get(0), a.get(1)) {
            (Some(x), Some(y)) => Ok(Value::Bool(x.same(y))),
            _ => Ok(Value::Bool(false)),
        },
        // ── text, FEEL ──
        "substring" => {
            let (Some(s), Some(start)) = (a.text(0), a.number(1)) else { return a.wrong() };
            let chars: Vec<char> = s.chars().collect();
            let length = match a.get(2) {
                None => None,
                Some(_) => match a.number(2) {
                    Some(l) => Some(l),
                    None => return a.wrong(),
                },
            };
            let (begin, end) = feel_slice(chars.len(), start, length);
            Ok(Value::from(chars[begin..end].iter().collect::<String>()))
        }
        "string length" => match a.text(0) {
            Some(s) => Ok(Value::from(s.chars().count())),
            None => a.wrong(),
        },
        "upper case" => a.text(0).map(|s| Value::from(s.to_uppercase())).map_or_else(|| a.wrong(), Ok),
        "lower case" => a.text(0).map(|s| Value::from(s.to_lowercase())).map_or_else(|| a.wrong(), Ok),
        "substring before" | "substring after" => {
            let (Some(s), Some(m)) = (a.text(0), a.text(1)) else { return a.wrong() };
            Ok(Value::from(match s.find(&*m) {
                None => String::new(),
                Some(i) if a.name == "substring before" => s[..i].to_string(),
                Some(i) => s[i + m.len()..].to_string(),
            }))
        }
        "contains" | "starts with" | "ends with" => {
            let (Some(s), Some(m)) = (a.text(0), a.text(1)) else { return a.wrong() };
            Ok(Value::Bool(match a.name {
                "contains" => s.contains(&*m),
                "starts with" => s.starts_with(&*m),
                _ => s.ends_with(&*m),
            }))
        }
        "replace" => {
            let (Some(input), Some(pattern), Some(replacement)) = (a.text(0), a.text(1), a.text(2)) else { return a.wrong() };
            let flags = a.text(3).map(|f| f.to_string()).unwrap_or_default();
            let re = regex_of(&pattern, &flags).map_err(|e| EvalError::new(format!("replace: {e}")))?;
            let out = re.replace_all(&input, js_replacement(&replacement).as_str()).to_string();
            ev.budget.check_text(out.len())?;
            Ok(Value::from(out))
        }
        "matches" => {
            let (Some(input), Some(pattern)) = (a.text(0), a.text(1)) else { return a.wrong() };
            let flags = a.text(2).map(|f| f.to_string()).unwrap_or_default();
            let re = regex_of(&pattern, &flags).map_err(|e| EvalError::new(format!("matches: {e}")))?;
            Ok(Value::Bool(re.is_match(&input)))
        }
        "split" => {
            let (Some(s), Some(d)) = (a.text(0), a.text(1)) else { return a.wrong() };
            let re = regex_of(&d, "").map_err(|e| EvalError::new(format!("split: {e}")))?;
            Ok(list(re.split(&s).map(Value::from).collect()))
        }
        "string join" => {
            let Some(items) = a.list(0) else { return a.wrong() };
            if a.get(1).is_some_and(|d| !d.is_null()) && a.text(1).is_none() {
                return a.wrong();
            }
            let delimiter = a.text(1).map(|d| d.to_string()).unwrap_or_default();
            let mut parts = Vec::new();
            for item in items.iter() {
                match item {
                    Value::String(s) => parts.push(s.to_string()),
                    Value::Null => {}
                    other => return a.fail(format!("expects a list of strings, got {}", other.to_feel_string())),
                }
            }
            let out = parts.join(&delimiter);
            ev.budget.check_text(out.len())?;
            Ok(Value::from(out))
        }
        // ── lists ──
        "count" => a.list(0).map(|l| Value::from(l.len())).map_or_else(|| a.wrong(), Ok),
        "list contains" => {
            let Some(items) = a.list(0) else { return a.wrong() };
            let wanted = a.value(1);
            Ok(Value::Bool(items.iter().any(|v| strict_eq(v, &wanted))))
        }
        "index of" => {
            let Some(items) = a.list(0) else { return a.wrong() };
            if !a.given(1) {
                return a.wrong();
            }
            let wanted = a.value(1);
            Ok(list(items.iter().enumerate().filter(|(_, v)| strict_eq(v, &wanted)).map(|(i, _)| Value::from(i + 1)).collect()))
        }
        "min" | "max" | "sum" | "mean" | "product" | "median" | "stddev" => {
            let Some(numbers) = a.numbers() else { return if a.items().is_none() { Ok(Value::Null) } else { a.wrong() } };
            if numbers.is_empty() {
                return Ok(Value::Null);
            }
            let overflow = || EvalError::new(format!("{}: the result is too large", a.name));
            Ok(match a.name {
                "min" => dec(*numbers.iter().min().unwrap()),
                "max" => dec(*numbers.iter().max().unwrap()),
                "sum" => dec(numbers.iter().try_fold(Decimal::ZERO, |s, n| s.checked_add(*n)).ok_or_else(overflow)?),
                "product" => dec(numbers.iter().try_fold(Decimal::ONE, |s, n| s.checked_mul(*n)).ok_or_else(overflow)?),
                "mean" => {
                    let s = numbers.iter().try_fold(Decimal::ZERO, |s, n| s.checked_add(*n)).ok_or_else(overflow)?;
                    dec(s / Decimal::from(numbers.len()))
                }
                "median" => {
                    let mut sorted = numbers.clone();
                    sorted.sort();
                    let n = sorted.len();
                    if n % 2 == 1 { dec(sorted[n / 2]) } else { dec((sorted[n / 2 - 1] + sorted[n / 2]) / Decimal::TWO) }
                }
                _ => {
                    if numbers.len() < 2 {
                        return Ok(Value::Null);
                    }
                    let n = Decimal::from(numbers.len());
                    let mean = numbers.iter().sum::<Decimal>() / n;
                    let var = numbers.iter().map(|x| (*x - mean) * (*x - mean)).sum::<Decimal>() / (n - Decimal::ONE);
                    var.sqrt().map(dec).unwrap_or(Value::Null)
                }
            })
        }
        "mode" => {
            let Some(items) = a.items() else { return Ok(Value::Null) };
            let Some(numbers) = items.iter().map(|v| v.as_number()).collect::<Option<Vec<_>>>() else { return a.wrong() };
            if numbers.len() < 2 {
                return Ok(list(numbers.into_iter().map(dec).collect()));
            }
            let mut counts: Vec<(Decimal, usize)> = Vec::new();
            for n in numbers {
                match counts.iter_mut().find(|(k, _)| *k == n) {
                    Some((_, c)) => *c += 1,
                    None => counts.push((n, 1)),
                }
            }
            let top = counts.iter().map(|(_, c)| *c).max().unwrap_or(0);
            let mut best: Vec<Decimal> = counts.into_iter().filter(|(_, c)| *c == top).map(|(k, _)| k).collect();
            best.sort();
            Ok(list(best.into_iter().map(dec).collect()))
        }
        "all" | "any" => {
            let Some(items) = a.items() else { return Ok(Value::Null) };
            let decisive = a.name == "any";
            let mut other = false;
            for v in &items {
                match v {
                    Value::Bool(b) if *b == decisive => return Ok(Value::Bool(decisive)),
                    Value::Bool(_) => {}
                    _ => other = true,
                }
            }
            if other { a.wrong() } else { Ok(Value::Bool(!decisive)) }
        }
        "sublist" => {
            let (Some(items), Some(start)) = (a.list(0), a.number(1)) else { return a.wrong() };
            let length = match a.get(2) {
                None => None,
                Some(_) => match a.number(2) {
                    Some(l) => Some(l),
                    None => return a.wrong(),
                },
            };
            let (begin, end) = feel_slice(items.len(), start, length);
            Ok(list(items[begin..end].to_vec()))
        }
        "append" => {
            let Some(items) = a.list(0) else { return a.wrong() };
            let mut out = items.to_vec();
            if a.values.len() < 2 {
                // feelin pads the missing item: append([1]) is [1, null]
                out.push(Value::Null);
            }
            out.extend(a.values.iter().skip(1).map(|v| v.clone().unwrap_or(Value::Null)));
            ev.budget.check_list(out.len())?;
            Ok(list(out))
        }
        "concatenate" => {
            let mut out = Vec::new();
            for v in a.values.iter().flatten() {
                match v {
                    Value::List(l) => out.extend(l.iter().cloned()),
                    other => out.push(other.clone()),
                }
            }
            ev.budget.check_list(out.len())?;
            Ok(list(out))
        }
        "insert before" => {
            let (Some(items), Some(position)) = (a.list(0), a.number(1)) else { return a.wrong() };
            let len = items.len() as i64;
            let mut p = position.to_i64().unwrap_or(0) - 1;
            if p < 0 {
                p = (len + p).max(0);
            } else if p > len {
                p = len;
            }
            let mut out = items.to_vec();
            out.insert(p as usize, a.value(2));
            Ok(list(out))
        }
        "remove" => {
            let (Some(items), Some(position)) = (a.list(0), a.number(1)) else { return a.wrong() };
            let len = items.len() as i64;
            let position = position.to_i64().unwrap_or(0);
            let head = (position - 1).max(-len).min(len);
            let tail = position.max(-len).min(len);
            let x = if head < 0 { len + head } else { head } as usize;
            let y = if tail < 0 { len + tail } else { tail } as usize;
            let mut out = items[..x].to_vec();
            if y < items.len() {
                out.extend(items[y..].iter().cloned());
            }
            Ok(list(out))
        }
        "list replace" => {
            let Some(items) = a.list(0) else { return a.wrong() };
            let new_item = a.value(2);
            let matcher = match a.get(1) {
                Some(Value::Null) | None => a.value(3),
                Some(v) => v.clone(),
            };
            match matcher {
                Value::Number(n) => {
                    let i = n.to_i64().unwrap_or(0);
                    let mut out = items.to_vec();
                    let at = if i < 0 { items.len() as i64 + i } else { i - 1 };
                    if at >= 0 && (at as usize) < out.len() {
                        out[at as usize] = new_item;
                    }
                    Ok(list(out))
                }
                f @ Value::Function(_) => {
                    let mut out = Vec::with_capacity(items.len());
                    for item in items.iter() {
                        let hit = ev.call(&f, CallArgs::Positional(vec![item.clone(), new_item.clone()]), locals, None)?;
                        out.push(if crate::eval::truthy(&hit) { new_item.clone() } else { item.clone() });
                    }
                    Ok(list(out))
                }
                other => a.fail(format!("expects a numeric position or a match function, got {}", other.to_feel_string())),
            }
        }
        "reverse" => a.list(0).map(|l| list(l.iter().rev().cloned().collect())).map_or_else(|| a.wrong(), Ok),
        "union" => {
            let Some(lists) = a.items() else { return Ok(Value::Null) };
            let mut out: Vec<Value> = Vec::new();
            for l in lists {
                let Value::List(l) = l else { return a.wrong() };
                for v in l.iter() {
                    if !out.iter().any(|o| o.feel_eq(v) == Some(true)) {
                        out.push(v.clone());
                    }
                }
            }
            Ok(list(out))
        }
        "distinct values" => {
            let Some(items) = a.list(0) else { return a.wrong() };
            let mut out: Vec<Value> = Vec::new();
            for v in items.iter() {
                if !out.iter().any(|o| o.feel_eq(v) == Some(true)) {
                    out.push(v.clone());
                }
            }
            Ok(list(out))
        }
        "flatten" => {
            let Some(items) = a.list(0) else { return a.wrong() };
            let mut out = Vec::new();
            flatten_into(&items, &mut out);
            Ok(list(out))
        }
        "sort" => {
            let Some(items) = a.list(0) else { return a.wrong() };
            let Some(f @ Value::Function(_)) = a.get(1).cloned() else { return a.wrong() };
            let mut precedes = |x: &Value, y: &Value| -> EvalResult<bool> {
                let r = ev.call(&f, CallArgs::Positional(vec![x.clone(), y.clone()]), locals, None)?;
                Ok(crate::eval::truthy(&r))
            };
            Ok(list(merge_sort(items.to_vec(), &mut precedes)?))
        }
        // ── numbers ──
        "decimal" | "round up" | "round down" | "round half up" | "round half down" | "floor" | "ceiling" => {
            let Some(n) = a.number(0) else { return a.wrong() };
            let scale = match a.get(1) {
                None if a.name == "floor" || a.name == "ceiling" => Decimal::ZERO,
                _ => match a.number(1) {
                    Some(s) => s,
                    None => return a.wrong(),
                },
            };
            let strategy = match a.name {
                "decimal" => RoundingStrategy::MidpointNearestEven,
                "round up" => RoundingStrategy::AwayFromZero,
                "round down" => RoundingStrategy::ToZero,
                "round half up" => RoundingStrategy::MidpointAwayFromZero,
                "round half down" => RoundingStrategy::MidpointTowardZero,
                "floor" => RoundingStrategy::ToNegativeInfinity,
                _ => RoundingStrategy::ToPositiveInfinity,
            };
            match round(n, scale, strategy) {
                Some(r) => Ok(dec(r)),
                None => a.wrong(),
            }
        }
        "abs" => match a.one(0) {
            Some(Value::Number(n)) => Ok(dec(n.abs())),
            Some(Value::DayTimeDuration(d)) => Ok(Value::DayTimeDuration(d.abs())),
            Some(Value::YearMonthDuration(m)) => Ok(Value::YearMonthDuration(m.abs())),
            Some(Value::Null) | None => Ok(Value::Null),
            Some(other) => a.fail(format!("expects a number or duration, got {}", other.to_feel_string())),
        },
        "modulo" => {
            let (Some(x), Some(y)) = (a.number(0), a.number(1)) else { return a.wrong() };
            if y.is_zero() {
                return a.fail("does not accept 0 as a divisor");
            }
            Ok(dec(((x % y) + y) % y))
        }
        "sqrt" => {
            let Some(n) = a.number(0) else { return a.wrong() };
            let n = if n.is_zero() { Decimal::ZERO } else { n };
            if n.is_sign_negative() {
                return a.fail(format!("expects a non-negative number, got {n}"));
            }
            Ok(n.sqrt().map(dec).unwrap_or(Value::Null))
        }
        "log" => {
            let Some(n) = a.number(0) else { return a.wrong() };
            if n <= Decimal::ZERO {
                return a.fail(format!("expects a positive number, got {n}"));
            }
            Ok(n.checked_ln().map(dec).unwrap_or(Value::Null))
        }
        "exp" => {
            let Some(n) = a.number(0) else { return a.wrong() };
            match n.checked_exp() {
                Some(r) => Ok(dec(r)),
                None => a.fail("the result is too large"),
            }
        }
        "odd" | "even" => {
            let Some(n) = a.number(0) else { return a.wrong() };
            let r = n.abs() % Decimal::TWO;
            Ok(Value::Bool(if a.name == "odd" { r == Decimal::ONE } else { r.is_zero() }))
        }
        // ── maps ──
        "get value" | "dig" => {
            let Some(Value::Map(m)) = a.one(0) else { return a.wrong() };
            match a.one(1) {
                Some(Value::String(k)) => Ok(m.get(&*k).cloned().unwrap_or(Value::Null)),
                _ => a.wrong(),
            }
        }
        "get entries" => {
            let Some(Value::Map(m)) = a.one(0) else { return a.wrong() };
            Ok(list(m.iter().map(|(k, v)| Value::map([("key", Value::String(k.clone())), ("value", v.clone())])).collect()))
        }
        "context" => {
            let Some(entries) = a.items() else { return Ok(Value::Null) };
            let mut out = Map::new();
            for entry in entries {
                let Value::Map(e) = &entry else { return a.wrong() };
                let (Some(key), Some(value)) = (e.get("key"), e.get("value")) else {
                    return a.fail(format!("expects each entry to have a key and value, got {}", entry.to_feel_string()));
                };
                let Value::String(key) = key else { return a.fail("does not accept a null key") };
                if out.contains_key(key) {
                    return a.fail(format!("expects unique keys, got {key}"));
                }
                out.insert(key.clone(), value.clone());
            }
            Ok(Value::from(out))
        }
        "context merge" => {
            let Some(maps) = a.items() else { return Ok(Value::Null) };
            let mut out = Map::new();
            for m in maps {
                let Value::Map(m) = m else { return a.wrong() };
                for (k, v) in m.iter() {
                    out.insert(k.clone(), v.clone());
                }
            }
            Ok(Value::from(out))
        }
        "context put" => {
            let Some(Value::Map(m)) = a.one(0) else { return a.wrong() };
            if !a.given(2) || a.get(3).is_some_and(|k| !k.is_null() && k.as_str().is_none()) {
                return a.wrong();
            }
            let keys: Vec<Value> = match (a.get(1), a.get(3)) {
                (Some(Value::List(l)), _) => l.to_vec(),
                (Some(Value::Null) | None, Some(k)) => vec![k.clone()],
                (Some(k), _) => vec![k.clone()],
                (None, None) => return a.fail("expects a key or keys"),
            };
            context_put(a, &m, &keys, a.value(2))
        }
        // ── dates and times ──
        "date" => date_fn(a),
        "time" => time_fn(a),
        "date and time" => date_time_fn(a),
        "duration" => {
            let Some(s) = a.text(0) else { return a.wrong() };
            match temporal::parse_duration(&s) {
                Some(ParsedDuration::DayTime(d)) => Ok(Value::DayTimeDuration(d)),
                Some(ParsedDuration::YearMonth(m)) => Ok(Value::YearMonthDuration(m)),
                None => a.fail(format!("\"{s}\" is not a valid duration")),
            }
        }
        "years and months duration" => {
            let as_date = |v: Option<Value>| match v {
                Some(Value::Date(d)) => Some(d),
                Some(Value::DateTime(dt)) => Some(dt.date_time.date()),
                _ => None,
            };
            let (Some(from), Some(to)) = (as_date(a.one(0)), as_date(a.one(1))) else { return a.wrong() };
            Ok(Value::YearMonthDuration(temporal::months_between(from, to)))
        }
        "now" => {
            let now = ev.budget.now();
            Ok(Value::DateTime(DateTime { date_time: now.naive_local(), offset: Some(*now.offset()) }))
        }
        "today" => Ok(Value::Date(ev.budget.now().date_naive())),
        "day of year" | "day of week" | "month of year" | "week of year" => {
            let date = match a.one(0) {
                Some(Value::Date(d)) => d,
                Some(Value::DateTime(dt)) => dt.date_time.date(),
                _ => return a.wrong(),
            };
            Ok(match a.name {
                "day of year" => Value::from(date.ordinal() as i64),
                "day of week" => Value::from(temporal::WEEKDAYS[date.weekday().num_days_from_monday() as usize]),
                "month of year" => Value::from(temporal::MONTHS[date.month0() as usize]),
                _ => Value::from(date.iso_week().week() as i64),
            })
        }
        // ── ranges ──
        "before" | "after" => {
            let (Some(x), Some(y)) = (a.get(0), a.get(1)) else { return a.wrong() };
            let (x, y) = if a.name == "before" { (x, y) } else { (y, x) };
            match before(x, y) {
                Some(b) => Ok(Value::Bool(b)),
                None => a.wrong(),
            }
        }
        "meets" | "met by" | "overlaps" => {
            let (Some(Value::Range(x)), Some(Value::Range(y))) = (a.get(0), a.get(1)) else { return a.wrong() };
            let (x, y) = if a.name == "met by" { (y, x) } else { (x, y) };
            if a.name == "overlaps" {
                let p = Value::Range(x.clone());
                let q = Value::Range(y.clone());
                return match (before(&p, &q), before(&q, &p)) {
                    (Some(b1), Some(b2)) => Ok(Value::Bool(!b1 && !b2)),
                    _ => a.wrong(),
                };
            }
            let ends = x.end.feel_cmp(&y.start);
            Ok(Value::Bool(ends == Some(std::cmp::Ordering::Equal) && x.end_included && y.start_included))
        }
        "includes" => {
            let (Some(range), Some(v)) = (a.get(0), a.get(1)) else { return a.wrong() };
            let Value::Range(r) = range else { return Ok(Value::Bool(false)) };
            match r.includes(v) {
                Some(b) => Ok(Value::Bool(b)),
                None => a.wrong(),
            }
        }
        other => Err(EvalError::new(format!("unknown function \"{other}\""))),
    }
}

/// JavaScript's `String.prototype.trim`: white space and line terminators at both ends.
/// The lenient `number` of scripted-yaml: a number is itself, and text that is not a number as a
/// whole gives the first number in it. `None` for anything else.
/// `separators`: the second and third arguments are FEEL's grouping and decimal separators.
fn lenient_number(a: &Args<'_, '_>, separators: bool) -> Option<Decimal> {
    let from = match a.one(0) {
        Some(Value::Number(n)) => return Some(n),
        Some(Value::String(s)) => s,
        _ => return None,
    };
    if separators && [1, 2].iter().any(|j| a.get(*j).is_some_and(|v| !v.is_null()) && a.text(*j).is_none()) {
        return None;
    }
    let separators = if separators { (a.text(1), a.text(2)) } else { (None, None) };
    if let (Some(g), Some(d)) = (&separators.0, &separators.1)
        && !g.is_empty()
        && g == d
    {
        return None;
    }
    let mut text = from.to_string();
    if let Some(g) = &separators.0
        && !g.is_empty()
    {
        text = text.replace(&**g, "");
    }
    if let Some(d) = &separators.1
        && !d.is_empty()
        && &**d != "."
    {
        text = text.replace('.', "#").replace(&**d, ".");
    }
    if js_trim(&text).is_empty() {
        return None;
    }
    js_number(&text).or_else(|| first_number(&text))
}

/// The first run of digits in a text, with its decimals and a minus sign that starts a word:
/// "12 tests" is 12, "issue-5" is 5, "-3 items" is -3.
fn first_number(text: &str) -> Option<Decimal> {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.iter().position(char::is_ascii_digit)?;
    let mut end = start;
    while end < chars.len() && chars[end].is_ascii_digit() {
        end += 1;
    }
    if end + 1 < chars.len() && chars[end] == '.' && chars[end + 1].is_ascii_digit() {
        end += 1;
        while end < chars.len() && chars[end].is_ascii_digit() {
            end += 1;
        }
    }
    let word = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-');
    let signed = start > 0 && chars[start - 1] == '-' && (start == 1 || !word(chars[start - 2]));
    let digits: String = chars[start..end].iter().collect();
    Decimal::from_str(&if signed { format!("-{digits}") } else { digits }).ok()
}

/// Blank for `presence`, as Rails' `blank?`: null, text of only spaces, an empty list or map.
fn blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => js_trim(s).is_empty(),
        Value::List(l) => l.is_empty(),
        Value::Map(m) => m.is_empty(),
        _ => false,
    }
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// JavaScript's `+text` for a number, as `feelin`'s `number()` reads it.
fn js_number(text: &str) -> Option<Decimal> {
    let t = js_trim(text);
    if t.is_empty() {
        return Some(Decimal::ZERO);
    }
    if let Ok(n) = Decimal::from_str(t) {
        return Some(n);
    }
    if t.contains(['e', 'E'])
        && let Ok(n) = Decimal::from_scientific(t)
    {
        return Some(n);
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok().map(Decimal::from);
    }
    None
}

/// `feelin` compares with JavaScript's `===`: a value of another type is not equal, and a list or
/// map is equal when it is the same one; here, when it holds the same items.
fn strict_eq(a: &Value, b: &Value) -> bool {
    a.same(b)
}

fn flatten_into(items: &[Value], out: &mut Vec<Value>) {
    for v in items {
        match v {
            Value::List(l) => flatten_into(l, out),
            other => out.push(other.clone()),
        }
    }
}

fn merge_sort(items: Vec<Value>, precedes: &mut dyn FnMut(&Value, &Value) -> EvalResult<bool>) -> EvalResult<Vec<Value>> {
    if items.len() <= 1 {
        return Ok(items);
    }
    let mut left = items;
    let right = left.split_off(left.len() / 2);
    let left = merge_sort(left, precedes)?;
    let right = merge_sort(right, precedes)?;
    let mut out = Vec::with_capacity(left.len() + right.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if precedes(&right[j], &left[i])? {
            out.push(right[j].clone());
            j += 1;
        } else {
            out.push(left[i].clone());
            i += 1;
        }
    }
    out.extend_from_slice(&left[i..]);
    out.extend_from_slice(&right[j..]);
    Ok(out)
}

fn round(n: Decimal, scale: Decimal, strategy: RoundingStrategy) -> Option<Decimal> {
    let s = scale.to_i64()?;
    if !(-28..=28).contains(&s) {
        return None;
    }
    if s >= 0 {
        Some(n.round_dp_with_strategy(s as u32, strategy))
    } else {
        let factor = Decimal::TEN.checked_powi(-s)?;
        (n / factor).round_dp_with_strategy(0, strategy).checked_mul(factor)
    }
}

fn context_put(a: &Args<'_, '_>, m: &Map, keys: &[Value], value: Value) -> EvalResult {
    let Some(Value::String(key)) = keys.first() else {
        return a.fail("expects a string key");
    };
    let value = if keys.len() > 1 {
        let inner = match m.get(&**key) {
            Some(Value::Map(inner)) => inner.clone(),
            _ => return a.fail("expects an existing context"),
        };
        context_put(a, &inner, &keys[1..], value)?
    } else {
        value
    };
    let mut out = m.clone();
    out.insert(key.clone(), value);
    Ok(Value::from(out))
}

fn before(x: &Value, y: &Value) -> Option<bool> {
    use std::cmp::Ordering::*;
    match (x, y) {
        (Value::Range(p), Value::Range(q)) => {
            let c = p.end.feel_cmp(&q.start)?;
            Some(c == Less || (c == Equal && (!p.end_included || !q.start_included)))
        }
        (Value::Range(p), point) => {
            let c = p.end.feel_cmp(point)?;
            Some(c == Less || (c == Equal && !p.end_included))
        }
        (point, Value::Range(q)) => {
            let c = q.start.feel_cmp(point)?;
            Some(c == Greater || (c == Equal && !q.start_included))
        }
        (p, q) => Some(p.feel_cmp(q)? == Less),
    }
}

fn date_fn(a: &Args<'_, '_>) -> EvalResult {
    if let Some(year) = a.number(0) {
        if a.given(3) {
            return a.wrong();
        }
        let (Some(month), Some(day)) = (a.number(1), a.number(2)) else {
            return a.fail("date(year, month, day) expects <month> and <day> to be numbers");
        };
        let date = NaiveDate::from_ymd_opt(year.to_i32().unwrap_or(-1), month.to_u32().unwrap_or(0), day.to_u32().unwrap_or(0));
        return match date {
            Some(d) => Ok(Value::Date(d)),
            None => a.fail(format!("{year}, {month}, {day} is not a valid date")),
        };
    }
    let from = if a.given(0) { a.one(0) } else { a.one(3) };
    match from {
        Some(Value::String(s)) => match temporal::parse_date(&s) {
            Some(d) => Ok(Value::Date(d)),
            None => a.fail(format!("date({s}) is not a valid date")),
        },
        Some(Value::Date(d)) => Ok(Value::Date(d)),
        Some(Value::DateTime(dt)) => Ok(Value::Date(dt.date_time.date())),
        Some(Value::Null) | None => a.wrong(),
        Some(other) => a.fail(format!("date({}) is not a valid date", other.to_feel_string())),
    }
}

fn time_fn(a: &Args<'_, '_>) -> EvalResult {
    if let Some(hour) = a.number(0) {
        let (Some(minute), Some(second)) = (a.number(1), a.number(2)) else {
            return a.fail("time(hour, minute, second) expects <minute> and <second> to be numbers");
        };
        let offset = match a.one(3) {
            None | Some(Value::Null) => None,
            Some(Value::DayTimeDuration(d)) => chrono::FixedOffset::east_opt(d.num_seconds() as i32),
            Some(_) => return a.fail("time(hour, minute, second, offset) expects <offset> to be a duration"),
        };
        let whole = second.trunc();
        let nanos = ((second - whole) * Decimal::from(1_000_000_000)).to_u32().unwrap_or(0);
        let time =
            NaiveTime::from_hms_nano_opt(hour.to_u32().unwrap_or(99), minute.to_u32().unwrap_or(99), whole.to_u32().unwrap_or(99), nanos);
        return match time {
            Some(t) => Ok(Value::Time(Time { time: t, offset })),
            None => a.fail(format!("{hour}, {minute}, {second} is not a valid time")),
        };
    }
    let from = if a.given(0) { a.one(0) } else { a.one(4) };
    match from {
        Some(Value::String(s)) => match temporal::parse_time(&s) {
            Some(t) => Ok(Value::Time(t)),
            None => a.fail(format!("time({s}) is not a valid time")),
        },
        Some(Value::Time(t)) => Ok(Value::Time(t)),
        Some(Value::DateTime(dt)) => Ok(Value::Time(Time { time: dt.date_time.time(), offset: dt.offset })),
        Some(Value::Date(_)) => Ok(Value::Time(Time { time: NaiveTime::MIN, offset: chrono::FixedOffset::east_opt(0) })),
        Some(Value::Null) | None => a.wrong(),
        Some(other) => a.fail(format!("time({}) is not a valid time", other.to_feel_string())),
    }
}

fn date_time_fn(a: &Args<'_, '_>) -> EvalResult {
    match (a.one(0), a.one(1)) {
        (Some(Value::Date(d)), Some(Value::Time(t))) => {
            return Ok(Value::DateTime(DateTime { date_time: d.and_time(t.time), offset: t.offset }));
        }
        (Some(Value::DateTime(dt)), Some(Value::Time(t))) => {
            return Ok(Value::DateTime(DateTime { date_time: dt.date_time.date().and_time(t.time), offset: t.offset }));
        }
        _ => {}
    }
    let from = match a.one(0) {
        Some(Value::String(s)) => Some(s),
        _ => a.text(2),
    };
    match from {
        Some(s) => match temporal::parse_date_time(&s) {
            Some(dt) => Ok(Value::DateTime(dt)),
            None => a.fail(format!("date and time({s}) is not a valid date time")),
        },
        None => a.wrong(),
    }
}

thread_local! {
    static PATTERNS: std::cell::RefCell<rustc_hash::FxHashMap<(String, String), Arc<regex::Regex>>> = std::cell::RefCell::new(Default::default());
}

/// Builds a regular expression with JavaScript's flags `s`, `m`, `i`; compiled once per thread.
pub fn regex_of(pattern: &str, flags: &str) -> Result<Arc<regex::Regex>, String> {
    let key = (pattern.to_string(), flags.to_string());
    if let Some(re) = PATTERNS.with(|p| p.borrow().get(&key).cloned()) {
        return Ok(re);
    }
    let re = Arc::new(compile_regex(pattern, flags)?);
    PATTERNS.with(|p| {
        let mut p = p.borrow_mut();
        if p.len() > 256 {
            p.clear();
        }
        p.insert(key, re.clone());
    });
    Ok(re)
}

fn compile_regex(pattern: &str, flags: &str) -> Result<regex::Regex, String> {
    let mut prefix = String::new();
    for f in flags.chars() {
        match f {
            's' | 'm' | 'i' => prefix.push(f),
            other => return Err(format!("illegal flags: {other}")),
        }
    }
    let full = if prefix.is_empty() { pattern.to_string() } else { format!("(?{prefix}){pattern}") };
    regex::Regex::new(&full).map_err(|e| match e {
        regex::Error::Syntax(text) => {
            let first = text.lines().last().unwrap_or("").trim().to_string();
            format!("the pattern \"{pattern}\" is not supported: {first} (look-around and back-references are not available)")
        }
        other => format!("the pattern \"{pattern}\" is too large: {other}"),
    })
}

/// A JavaScript replacement (`$1`, `$&`, `$0`, `$$`) in the syntax of the `regex` crate.
fn js_replacement(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('$') => {
                chars.next();
                out.push_str("$$");
            }
            Some('&') => {
                chars.next();
                out.push_str("${0}");
            }
            Some(d) if d.is_ascii_digit() => {
                let mut n = String::new();
                while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                    n.push(*d);
                    chars.next();
                }
                out.push_str(&format!("${{{n}}}"));
            }
            _ => out.push_str("$$"),
        }
    }
    out
}
