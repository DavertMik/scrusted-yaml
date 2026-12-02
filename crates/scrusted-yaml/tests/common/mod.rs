//! Reading the conformance suite (SPEC 11): tagged JSON to values, and comparing answers.
#![allow(dead_code)]

use scrusted_feel::{Value, json};
use std::path::PathBuf;

pub fn conformance(path: &str) -> serde_json::Value {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance").join(path);
    let text = std::fs::read_to_string(&root).unwrap_or_else(|e| panic!("{}: {e}", root.display()));
    serde_json::from_str(&text).unwrap()
}

/// Tagged JSON (conformance/README.md) to a value.
pub fn from_tagged(j: &serde_json::Value) -> Value {
    match j {
        serde_json::Value::Object(m) if m.contains_key("$type") => {
            let t = m["$type"].as_str().unwrap_or("");
            let text = m.get("value").and_then(|v| v.as_str()).unwrap_or("");
            match t {
                "date" | "time" | "date and time" | "days and time duration" | "years and months duration" => {
                    scrusted_feel::eval::temporal_literal(text).unwrap_or(Value::String(format!("<{t} {text}>").into()))
                }
                "range" => scrusted_feel::eval::make_range(
                    from_tagged(&m["start"]),
                    from_tagged(&m["end"]),
                    m["startIncluded"].as_bool().unwrap_or(false),
                    m["endIncluded"].as_bool().unwrap_or(false),
                )
                .unwrap_or(Value::Null),
                "number" => Value::String(format!("<number {text}>").into()),
                _ => Value::String(format!("<{t}>").into()),
            }
        }
        serde_json::Value::Object(m) => {
            Value::from(m.iter().map(|(k, v)| (std::sync::Arc::<str>::from(k.as_str()), from_tagged(v))).collect::<scrusted_feel::Map>())
        }
        serde_json::Value::Array(items) => Value::from(items.iter().map(from_tagged).collect::<Vec<_>>()),
        other => json::from_json(other),
    }
}

/// Equal as the suite means it: numbers as doubles, the rest by FEEL's `is`, maps in any order.
pub fn same(actual: &Value, expected: &serde_json::Value) -> bool {
    if let serde_json::Value::Object(m) = expected
        && m.get("$type").and_then(|t| t.as_str()) == Some("function")
    {
        return matches!(actual, Value::Function(_));
    }
    match (actual, expected) {
        (Value::Host(h), e) => h.serialize().is_some_and(|j| same(&json::from_json(&j), e)),
        (Value::Number(n), serde_json::Value::Number(e)) => {
            use rust_decimal::prelude::ToPrimitive;
            n.to_f64() == e.as_f64()
        }
        (Value::List(items), serde_json::Value::Array(e)) => items.len() == e.len() && items.iter().zip(e).all(|(a, b)| same(a, b)),
        (Value::Map(m), serde_json::Value::Object(e)) if !e.contains_key("$type") => {
            m.len() == e.len() && m.iter().all(|(k, v)| e.get(&**k).is_some_and(|w| same(v, w)))
        }
        (a, e) => {
            let e = from_tagged(e);
            a.same(&e) || (a.to_feel_string() == e.to_feel_string() && std::mem::discriminant(a) == std::mem::discriminant(&e))
        }
    }
}

/// A glob as `Bun.Glob` reads it: `*` within a segment, `**` across, `?`, `[ab]`, `{a,b}`.
pub fn glob(path: &str, pattern: &str) -> bool {
    let mut re = String::from("^");
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '*' if chars.get(i + 1) == Some(&'*') => {
                if chars.get(i + 2) == Some(&'/') {
                    re.push_str("(?:.*/)?");
                    i += 3;
                } else {
                    re.push_str(".*");
                    i += 2;
                }
                continue;
            }
            '*' => re.push_str("[^/]*"),
            '?' => re.push_str("[^/]"),
            '[' => re.push('['),
            ']' => re.push(']'),
            '{' => re.push_str("(?:"),
            '}' => re.push(')'),
            ',' => re.push('|'),
            other => re.push_str(&regex::escape(&other.to_string())),
        }
        i += 1;
    }
    re.push('$');
    regex::Regex::new(&re).map(|r| r.is_match(path)).unwrap_or(false)
}
