//! The display functions scripted-yaml adds (SPEC 3.6): the words a message shows around a number,
//! a list or a date. Each gives `None` for a value of the wrong type, which the caller turns into null.

use chrono::{FixedOffset, NaiveDate, NaiveDateTime};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};

use crate::temporal::{self, DateTime};
use crate::value::Value;

/// The display functions and the parameters a `$functions` entry of their name is told to call them with.
pub const DISPLAY_FUNCTIONS: &[(&str, &str)] = &[
    ("plural", "count, word"),
    ("sentence", "list"),
    ("truncate", "text, length"),
    ("fixed", "number, digits"),
    ("grouped", "number, digits"),
    ("ordinal", "number"),
    ("relative", "when"),
];

/// A number as JavaScript's `${n}` writes it: no trailing zeros.
fn plain(n: Decimal) -> String {
    n.normalize().to_string()
}

fn text_or_absent(value: Option<&Value>) -> Option<Option<&str>> {
    match value {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(s)),
        Some(_) => None,
    }
}

fn digits_of(value: Option<&Value>) -> Option<u32> {
    match value {
        Some(Value::Number(n)) if n.fract().is_zero() && *n >= Decimal::ZERO && *n <= Decimal::from(20) => n.to_u32(),
        _ => None,
    }
}

/// `plural(3, "commit")` is "3 commits", `plural(1, "commit")` "1 commit"; a third argument gives the plural form.
pub fn plural(count: Option<&Value>, word: Option<&Value>, form: Option<&Value>) -> Option<String> {
    let (Some(Value::Number(count)), Some(Value::String(word))) = (count, word) else { return None };
    let form = text_or_absent(form)?;
    let shown =
        if *count == Decimal::ONE { word.to_string() } else { form.map_or_else(|| pluralizer::pluralize(word, 2, false), str::to_string) };
    Some(format!("{} {shown}", plain(*count)))
}

/// `sentence(["a", "b", "c"])` is "a, b and c"; a second argument replaces "and".
pub fn sentence(list: Option<&Value>, word: Option<&Value>) -> Option<String> {
    let Some(Value::List(list)) = list else { return None };
    let word = text_or_absent(word)?.unwrap_or("and");
    let items: Vec<String> = list
        .iter()
        .map(|item| match item {
            Value::String(s) => Some(s.to_string()),
            Value::Number(n) => Some(plain(*n)),
            _ => None,
        })
        .collect::<Option<_>>()?;
    Some(match items.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} {word} {last}", rest.join(", ")),
    })
}

/// `truncate(text, 10)` keeps a text of at most 10 characters; a longer one is cut to 9 and ends in "…".
pub fn truncate(text: Option<&Value>, length: Option<&Value>) -> Option<String> {
    let (Some(Value::String(text)), Some(Value::Number(length))) = (text, length) else { return None };
    if !length.fract().is_zero() || *length < Decimal::ONE {
        return None;
    }
    let length = length.to_usize().unwrap_or(usize::MAX);
    if text.chars().count() <= length {
        return Some(text.to_string());
    }
    let kept: String = text.chars().take(length - 1).collect();
    Some(format!("{}…", kept.trim_end()))
}

/// `fixed(12.5, 2)` is "12.50": exactly that many digits after the point.
pub fn fixed(number: Option<&Value>, digits: Option<&Value>) -> Option<String> {
    let Some(Value::Number(number)) = number else { return None };
    let digits = digits_of(digits)?;
    Some(rounded(*number, digits))
}

fn rounded(number: Decimal, digits: u32) -> String {
    let mut n = number.round_dp_with_strategy(digits, RoundingStrategy::MidpointAwayFromZero);
    n.rescale(digits);
    n.to_string()
}

/// `grouped(1234567.5, 2)` is "1,234,567.50"; without digits, the decimals the number has.
pub fn grouped(number: Option<&Value>, digits: Option<&Value>) -> Option<String> {
    let Some(Value::Number(number)) = number else { return None };
    let text = match digits {
        None | Some(Value::Null) => plain(*number),
        other => rounded(*number, digits_of(other)?),
    };
    Some(group(&text))
}

/// Sets the thousands of a number written as text apart by commas.
fn group(text: &str) -> String {
    let (sign, rest) = text.strip_prefix('-').map_or(("", text), |r| ("-", r));
    let (whole, fraction) = rest.split_once('.').map_or((rest, None), |(w, f)| (w, Some(f)));
    let mut out = String::with_capacity(text.len() + whole.len() / 3);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    match fraction {
        Some(f) => format!("{sign}{out}.{f}"),
        None => format!("{sign}{out}"),
    }
}

/// `ordinal(3)` is "3rd", `ordinal(11)` "11th", `ordinal(22)` "22nd".
pub fn ordinal(number: Option<&Value>) -> Option<String> {
    let Some(Value::Number(n)) = number else { return None };
    if !n.fract().is_zero() {
        return None;
    }
    let last_two = (n.abs() % Decimal::from(100)).to_u32()?;
    let suffix = match (last_two % 10, last_two) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    Some(format!("{}{suffix}", plain(*n)))
}

/// A point in time as `relative` reads it.
enum Moment {
    /// A calendar day.
    Day(NaiveDate),
    /// A date and time; without an offset it is read in the offset of the other side.
    At(NaiveDateTime, Option<FixedOffset>),
}

impl Moment {
    fn of(value: &Value) -> Option<Moment> {
        match value {
            Value::Date(d) => Some(Moment::Day(*d)),
            Value::DateTime(dt) => Some(Moment::At(dt.date_time, dt.offset)),
            Value::String(s) => match temporal::parse_date(s) {
                Some(d) => Some(Moment::Day(d)),
                None if s.contains('T') => temporal::parse_date_time(s).map(|DateTime { date_time, offset }| Moment::At(date_time, offset)),
                None => None,
            },
            _ => None,
        }
    }

    fn offset(&self) -> Option<FixedOffset> {
        match self {
            Moment::At(_, offset) => *offset,
            Moment::Day(_) => None,
        }
    }

    fn day(&self) -> NaiveDate {
        match self {
            Moment::Day(d) => *d,
            Moment::At(at, _) => at.date(),
        }
    }

    /// UTC, reading a moment without an offset in the given one; local time when there is none.
    fn utc(&self, other: Option<FixedOffset>) -> NaiveDateTime {
        match self {
            Moment::Day(d) => d.and_hms_opt(0, 0, 0).unwrap_or_default(),
            Moment::At(at, offset) => match offset.or(other) {
                Some(o) => *at - chrono::Duration::seconds(o.local_minus_utc() as i64),
                None => *at,
            },
        }
    }
}

/// The units `relative` reads in: the length of each in seconds, and the span at which the next takes over.
const UNITS: &[(&str, f64, f64)] = &[
    ("second", 1.0, 45.0),
    ("minute", 60.0, 45.0 * 60.0),
    ("hour", 3600.0, 22.0 * 3600.0),
    ("day", 86400.0, 26.0 * 86400.0),
    ("month", 30.436875 * 86400.0, 320.0 * 86400.0),
    ("year", 365.2425 * 86400.0, f64::INFINITY),
];

/// `relative(when, from)`: "5 minutes ago", "yesterday", "in 3 days", as `Intl.RelativeTimeFormat`
/// with `numeric: "auto"` writes it. A date counts in whole days.
pub fn relative(when: Option<&Value>, from: &Value) -> Option<String> {
    let target = Moment::of(when?)?;
    let origin = Moment::of(from)?;
    let date_only = matches!(target, Moment::Day(_)) || matches!(origin, Moment::Day(_));
    let seconds = if date_only {
        (target.day() - origin.day()).num_days() as f64 * 86400.0
    } else {
        (target.utc(origin.offset()) - origin.utc(target.offset())).num_milliseconds() as f64 / 1000.0
    };
    let (unit, size, _) = UNITS
        .iter()
        .copied()
        .find(|(name, _, limit)| (!date_only || matches!(*name, "day" | "month" | "year")) && seconds.abs() < *limit)?;
    let n = if unit == "second" { 0 } else { (seconds / size + 0.5).floor() as i64 };
    Some(phrase(n, unit))
}

/// English relative time, as `Intl.RelativeTimeFormat("en-US", { numeric: "auto" })`.
fn phrase(n: i64, unit: &str) -> String {
    let word = match (unit, n) {
        ("second", 0) => return "now".into(),
        ("day", 0) => return "today".into(),
        ("day", 1) => return "tomorrow".into(),
        ("day", -1) => return "yesterday".into(),
        ("minute" | "hour" | "month" | "year", 0) => return format!("this {unit}"),
        ("month" | "year", 1) => return format!("next {unit}"),
        ("month" | "year", -1) => return format!("last {unit}"),
        (_, 1 | -1) => unit.to_string(),
        _ => format!("{unit}s"),
    };
    let count = group(&n.unsigned_abs().to_string());
    if n < 0 { format!("{count} {word} ago") } else { format!("in {count} {word}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(v: i64) -> Value {
        Value::Number(Decimal::from(v))
    }

    fn s(v: &str) -> Value {
        Value::from(v)
    }

    #[test]
    fn grouping() {
        assert_eq!(group("1234567.50"), "1,234,567.50");
        assert_eq!(group("-9877"), "-9,877");
        assert_eq!(group("12"), "12");
    }

    #[test]
    fn ordinals() {
        let cases = [
            (1, "1st"),
            (2, "2nd"),
            (3, "3rd"),
            (4, "4th"),
            (11, "11th"),
            (12, "12th"),
            (13, "13th"),
            (21, "21st"),
            (101, "101st"),
            (111, "111th"),
        ];
        for (number, expected) in cases {
            assert_eq!(ordinal(Some(&n(number))).as_deref(), Some(expected));
        }
    }

    #[test]
    fn relative_phrases() {
        let at = |a: &str, b: &str| relative(Some(&s(a)), &s(b));
        assert_eq!(at("2026-11-25T14:29:50Z", "2026-11-25T14:30:00Z").as_deref(), Some("now"));
        assert_eq!(at("2026-11-25T14:25:00Z", "2026-11-25T14:30:00Z").as_deref(), Some("5 minutes ago"));
        assert_eq!(at("2026-11-25T14:29:00Z", "2026-11-25T14:30:00Z").as_deref(), Some("1 minute ago"));
        assert_eq!(at("2026-11-25T17:30:00Z", "2026-11-25T14:30:00Z").as_deref(), Some("in 3 hours"));
        assert_eq!(at("2026-11-25T14:30:00+02:00", "2026-11-25T14:30:00Z").as_deref(), Some("2 hours ago"));
        assert_eq!(at("2026-11-25T14:30:00", "2026-11-25T14:30:00+02:00").as_deref(), Some("now"));
        assert_eq!(at("2026-11-20", "2026-11-25T10:00:00Z").as_deref(), Some("5 days ago"));
        assert_eq!(at("2026-11-26", "2026-11-25").as_deref(), Some("tomorrow"));
        assert_eq!(at("2024-11-25", "2026-11-25").as_deref(), Some("2 years ago"));
        assert_eq!(at("2026-11-25", "2025-11-30").as_deref(), Some("next year"));
        assert_eq!(at("2026-02-30", "2026-11-25"), None);
        assert_eq!(at("soon", "2026-11-25"), None);
    }
}
