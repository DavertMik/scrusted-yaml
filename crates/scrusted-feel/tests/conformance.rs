//! The `feel/` cases of the conformance suite (SPEC 11).

mod common;

use common::{conformance, from_tagged, glob, same};
use scrusted_feel::{Budget, EvalOptions, Formula, Function, MapEnv, Value};
use std::sync::Arc;

fn host(name: &str, f: fn(&[Value]) -> Value) -> (Arc<str>, Value) {
    let call: scrusted_feel::HostFn = Arc::new(move |args: &[Value]| Ok(f(args)));
    (name.into(), Value::Function(Arc::new(Function::Host { name: name.into(), call })))
}

fn text(args: &[Value], i: usize) -> String {
    args.get(i).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn host_functions() -> Vec<(Arc<str>, Value)> {
    vec![
        host("fileExists", |a| Value::Bool(text(a, 0) == "coverage.tests.yml")),
        host("ownerOf", |a| Value::from(if text(a, 0) == "checkout" { "payments" } else { "platform" })),
        host("truncate", |a| {
            let t = text(a, 0);
            let n = a.get(1).and_then(|v| v.to_f64()).unwrap_or(0.0) as usize;
            let chars: Vec<char> = t.chars().collect();
            Value::from(if chars.len() > n { chars[..n].iter().collect::<String>() + "…" } else { t })
        }),
        host("glob", |a| Value::Bool(glob(&text(a, 0), &text(a, 1)))),
    ]
}

/// Runs one file of cases; returns the failures.
fn run(path: &str, with_host: bool) -> (usize, Vec<String>) {
    let suite = conformance(path);
    let context = from_tagged(&suite["context"]);
    let mut failures = Vec::new();
    let mut count = 0;
    for case in suite["cases"].as_array().unwrap() {
        if case["float"].as_bool() == Some(true) {
            continue;
        }
        count += 1;
        let id = case["id"].as_str().unwrap();
        let feel = case["feel"].as_str().unwrap();
        let mut names: scrusted_feel::Map = context.as_map().cloned().unwrap_or_default();
        if let Some(data) = from_tagged(&case["data"]).as_map() {
            for (k, v) in data.iter() {
                names.insert(k.clone(), v.clone());
            }
        }
        if with_host {
            names.extend(host_functions());
        }
        let expected_error = case["error"].as_bool() == Some(true) || case["reported"].as_bool() == Some(true);
        let got = Formula::parse(feel).map_err(|e| e.message).and_then(|f| {
            let budget = Budget::new(EvalOptions::default());
            f.evaluate(&MapEnv(names), &budget).map_err(|e| e.message)
        });
        match (got, expected_error) {
            (Err(_), true) => {}
            (Ok(v), false) if same(&v, &case["result"]) => {}
            (got, _) => failures.push(format!(
                "{id}: {feel}\n    want {}{}\n    got  {}",
                case["result"],
                if expected_error { " (an error)" } else { "" },
                match got {
                    Ok(v) => format!("{v:?}"),
                    Err(e) => format!("error: {e}"),
                }
            )),
        }
    }
    (count, failures)
}

#[test]
fn docs_examples() {
    let (count, failures) = run("feel/examples.json", true);
    assert!(failures.is_empty(), "{} of {count} fail:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn docs_functions() {
    let (count, failures) = run("feel/functions.json", false);
    assert!(failures.is_empty(), "{} of {count} fail:\n{}", failures.len(), failures.join("\n"));
}

/// dsntk's evaluator tests (SPEC 10.1): each answer must match `feelin` or dsntk. Expressions
/// outside the subset of SPEC 3 are listed in `tests/dsntk-outside.txt` with the reason.
#[test]
fn dsntk() {
    let suite = conformance("feel/dsntk.json");
    let outside = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/dsntk-outside.txt")).unwrap_or_default();
    let skipped: std::collections::HashSet<&str> =
        outside.lines().filter_map(|l| l.split_whitespace().next()).filter(|l| !l.starts_with('#')).collect();
    let mut failures = Vec::new();
    let mut count = 0;
    for case in suite["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        if case["float"].as_bool() == Some(true) || skipped.contains(id) {
            continue;
        }
        count += 1;
        let feel = case["feel"].as_str().unwrap();
        let names = from_tagged(&case["data"]).as_map().cloned().unwrap_or_default();
        let got = Formula::parse(feel).map_err(|e| e.message).and_then(|f| {
            let budget = Budget::new(EvalOptions::default());
            f.evaluate(&MapEnv(names), &budget).map_err(|e| e.message)
        });
        let feelin_error = case["error"].as_bool() == Some(true) || case["reported"].as_bool() == Some(true);
        let ok = match &got {
            Err(_) => feelin_error || case["dsntkValue"].is_null() && case["dsntkHelper"].as_str() == Some("te_null"),
            Ok(v) => {
                (!feelin_error && same(v, &case["result"]))
                    || (!case["dsntkValue"].is_null() && dsntk_same(v, &case["dsntkValue"]))
                    || dsntk_raw(v, case["dsntkHelper"].as_str().unwrap_or(""), case["dsntk"].as_str().unwrap_or(""))
                    || (case["dsntkHelper"].as_str() == Some("te_null") && v.is_null())
            }
        };
        if !ok {
            failures.push(format!(
                "{id}\t{feel}\n    feelin {}{}  dsntk {}\n    got    {}",
                case["result"],
                if feelin_error { " (error)" } else { "" },
                case["dsntk"],
                match got {
                    Ok(v) => format!("{v:?}"),
                    Err(e) => format!("error: {e}"),
                }
            ));
        }
    }
    if let Ok(path) = std::env::var("DSNTK_FAILURES") {
        std::fs::write(path, failures.join("\n")).unwrap();
    }
    assert!(failures.is_empty(), "{} of {count} fail:\n{}", failures.len(), failures.join("\n"));
}

/// dsntk's expected values as its tests write them, in Rust: `(2016, 1, 31), (0, 0, 0, 0)`,
/// `FeelTime::local(12, 11, 12, 0)`, `4, 3`, `r#"[1, 2]"#`.
fn dsntk_raw(v: &Value, helper: &str, raw: &str) -> bool {
    let numbers: Vec<i64> = raw
        .replace('_', "")
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter(|s| !s.is_empty() && *s != "-")
        .filter_map(|s| s.parse().ok())
        .collect();
    use chrono::{Datelike, Timelike};
    match (helper, v) {
        ("te_date_time_local" | "te_date_time_offset" | "te_date_time_utc", Value::DateTime(dt)) => {
            let d = dt.date_time;
            let mut want = vec![
                d.year() as i64,
                d.month() as i64,
                d.day() as i64,
                d.hour() as i64,
                d.minute() as i64,
                d.second() as i64,
                d.nanosecond() as i64,
            ];
            if let Some(o) = dt.offset
                && helper == "te_date_time_offset"
            {
                want.push(o.local_minus_utc() as i64);
            }
            numbers == want
        }
        ("te_time", Value::Time(t)) => {
            let mut want = vec![t.time.hour() as i64, t.time.minute() as i64, t.time.second() as i64, t.time.nanosecond() as i64];
            if let Some(o) = t.offset {
                want.push(o.local_minus_utc() as i64);
            }
            numbers == want
        }
        ("te_years_and_months_duration", Value::YearMonthDuration(m)) => numbers == vec![m / 12, m % 12] || numbers == vec![*m, 0],
        ("te_date", Value::Date(d)) => numbers == vec![d.year() as i64, d.month() as i64, d.day() as i64],
        _ => {
            let text = raw.trim_start_matches("r#").trim_end_matches('#').trim_matches('"').replace("\\\"", "\"");
            let squeezed = |t: &str| t.replace([' ', '"', '\\'], "");
            !text.is_empty() && squeezed(&v.to_feel_string()) == squeezed(&text)
        }
    }
}

fn dsntk_same(v: &Value, expected: &serde_json::Value) -> bool {
    if let serde_json::Value::String(s) = expected {
        let shown = v.to_feel_string();
        let squeezed = |t: &str| t.replace([' ', '"'], "");
        if squeezed(&shown) == squeezed(s) {
            return true;
        }
    }
    if let (Value::Number(n), serde_json::Value::String(s)) = (v, expected) {
        return s.parse::<rust_decimal::Decimal>().map(|d| d.normalize() == n.normalize()).unwrap_or(false);
    }
    same(v, expected)
}
