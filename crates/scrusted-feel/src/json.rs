//! Values to and from JSON (SPEC 5.6), and `serde::Serialize` for [`Value`].

use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use serde::ser::{SerializeMap, SerializeSeq};
use std::str::FromStr;
use std::sync::Arc;

use crate::value::{Map, Value};

/// A number as JSON: an integer when it is one, else a float.
pub fn number_to_json(n: &Decimal) -> serde_json::Value {
    let n = n.normalize();
    if n.scale() == 0
        && let Some(i) = n.to_i64()
    {
        return serde_json::Value::from(i);
    }
    n.to_f64().and_then(serde_json::Number::from_f64).map(serde_json::Value::Number).unwrap_or(serde_json::Value::Null)
}

/// A value as JSON: dates, times and durations as their FEEL text, functions and ranges as null.
pub fn to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Number(n) => number_to_json(n),
        Value::String(s) => serde_json::Value::String(s.to_string()),
        Value::List(items) => serde_json::Value::Array(items.iter().map(to_json).collect()),
        Value::Map(map) => serde_json::Value::Object(map.iter().map(|(k, v)| (k.to_string(), to_json(v))).collect()),
        Value::Host(h) => h.serialize().unwrap_or_else(|| serde_json::Value::String(format!("{h:?}"))),
        Value::Function(_) | Value::Range(_) => serde_json::Value::Null,
        other => serde_json::Value::String(other.to_feel_string()),
    }
}

/// A JSON value as a FEEL value; numbers keep the digits written where they can.
pub fn from_json(json: &serde_json::Value) -> Value {
    match json {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return Value::from(i);
            }
            let text = n.to_string();
            Decimal::from_str(&text)
                .or_else(|_| Decimal::from_scientific(&text))
                .ok()
                .or_else(|| n.as_f64().and_then(Decimal::from_f64))
                .map(|d| Value::Number(d.normalize()))
                .unwrap_or(Value::Null)
        }
        serde_json::Value::String(s) => Value::String(s.as_str().into()),
        serde_json::Value::Array(items) => Value::List(items.iter().map(from_json).collect::<Vec<_>>().into()),
        serde_json::Value::Object(map) => {
            let map: Map = map.iter().map(|(k, v)| (Arc::<str>::from(k.as_str()), from_json(v))).collect();
            Value::Map(Arc::new(map))
        }
    }
}

impl serde::Serialize for Value {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Null | Value::Function(_) | Value::Range(_) => serializer.serialize_none(),
            Value::Bool(b) => serializer.serialize_bool(*b),
            Value::Number(n) => {
                let n = n.normalize();
                if n.scale() == 0
                    && let Some(i) = n.to_i64()
                {
                    return serializer.serialize_i64(i);
                }
                serializer.serialize_f64(n.to_f64().unwrap_or(f64::NAN))
            }
            Value::String(s) => serializer.serialize_str(s),
            Value::List(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items.iter() {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Value::Map(map) => {
                let mut m = serializer.serialize_map(Some(map.len()))?;
                for (k, v) in map.iter() {
                    m.serialize_entry(&**k, v)?;
                }
                m.end()
            }
            Value::Host(h) => match h.serialize() {
                Some(json) => json.serialize(serializer),
                None => serializer.serialize_str(&format!("{h:?}")),
            },
            other => serializer.serialize_str(&other.to_feel_string()),
        }
    }
}
