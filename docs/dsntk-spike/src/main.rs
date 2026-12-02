//! Spike: can dsntk 0.3.0 stand in for feelin? Runs every case feelin answered, compares.
use dsntk_feel::closure::Closure;
use dsntk_feel::context::FeelContext;
use dsntk_feel::values::Value;
use dsntk_feel::{FeelNumber, FeelScope, FeelType, FunctionBody, Name};
use serde_json::{json, Value as Json};
use std::str::FromStr;
use std::sync::Arc;

fn to_feel(j: &Json) -> Value {
    match j {
        Json::Null => Value::Null(None),
        Json::Bool(b) => Value::Boolean(*b),
        Json::Number(n) => Value::Number(FeelNumber::from_str(&n.to_string()).expect("number")),
        Json::String(s) => Value::String(s.clone()),
        Json::Array(a) => Value::List(a.iter().map(to_feel).collect()),
        Json::Object(o) => {
            let mut ctx = FeelContext::default();
            for (k, v) in o {
                ctx.set_entry(&Name::from(k.as_str()), to_feel(v));
            }
            Value::Context(ctx)
        }
    }
}

fn to_json(v: &Value) -> Json {
    match v {
        Value::Null(_) => Json::Null,
        Value::Boolean(b) => json!(b),
        Value::Number(n) => {
            let s = n.to_string();
            match serde_json::from_str::<Json>(&s) { Ok(j) => j, Err(_) => json!(s) }
        }
        Value::String(s) => json!(s),
        Value::List(items) => Json::Array(items.iter().map(to_json).collect()),
        Value::Context(ctx) => {
            let mut m = serde_json::Map::new();
            for (k, v) in ctx.get_entries() { m.insert(k.to_string(), to_json(v)); }
            Json::Object(m)
        }
        other => json!(format!("<{}>", other)),
    }
}

fn null_message(v: &Value) -> Option<String> {
    if let Value::Null(Some(m)) = v { Some(m.clone()) } else { None }
}

/// A Rust closure as a FEEL function: the test of "can an application pass functions".
fn host(params: &[&str], f: impl Fn(&[Value]) -> Value + Send + Sync + 'static) -> Value {
    let names: Vec<Name> = params.iter().map(|p| Name::from(*p)).collect();
    let read = names.clone();
    let body: dsntk_feel::Evaluator = Box::new(move |scope: &FeelScope| {
        let args: Vec<Value> = read.iter().map(|n| scope.get_value(n).unwrap_or(Value::Null(None))).collect();
        f(&args)
    });
    Value::FunctionDefinition(
        names.into_iter().map(|n| (n, FeelType::Any)).collect(),
        FunctionBody::LiteralExpression(Arc::new(body)),
        false,
        Closure::default(),
        FeelContext::default(),
        FeelType::Any,
    )
}

fn host_functions(ctx: &mut FeelContext) {
    let s = |v: &Value| if let Value::String(s) = v { Some(s.clone()) } else { None };
    ctx.set_entry(&Name::from("fileExists"), host(&["path"], move |a| Value::Boolean(s(&a[0]).as_deref() == Some("coverage.tests.yml"))));
    ctx.set_entry(&Name::from("ownerOf"), host(&["service"], move |a| {
        Value::String(if s(&a[0]).as_deref() == Some("checkout") { "payments" } else { "platform" }.into())
    }));
    ctx.set_entry(&Name::from("truncate"), host(&["text", "n"], move |a| {
        let (Some(t), Value::Number(n)) = (s(&a[0]), &a[1]) else { return Value::Null(Some("bad args".into())) };
        let n = i64::try_from(n).unwrap_or(0) as usize;
        Value::String(if t.chars().count() > n { format!("{}…", t.chars().take(n).collect::<String>()) } else { t })
    }));
    ctx.set_entry(&Name::from("glob"), host(&["path", "pattern"], move |a| {
        // enough for the examples: "*.ext" and "dir/**"
        let (Some(p), Some(g)) = (s(&a[0]), s(&a[1])) else { return Value::Null(None) };
        let ok = if let Some(ext) = g.strip_prefix("*") { p.ends_with(ext) && !p.contains('/') }
                 else if let Some(dir) = g.strip_suffix("**") { p.starts_with(dir) }
                 else { p == g };
        Value::Boolean(ok)
    }));
}

fn run(feel: &str, data: &Json) -> (Result<Value, String>, std::time::Duration) {
    let mut ctx = match to_feel(data) { Value::Context(c) => c, _ => FeelContext::default() };
    host_functions(&mut ctx);
    let scope = FeelScope::new();
    scope.push(ctx);
    let start = std::time::Instant::now();
    let parsed = dsntk_feel_parser::parse_expression(&scope, feel, false);
    let out = match parsed {
        Err(e) => Err(format!("{e}")),
        Ok(ast) => {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dsntk_feel_evaluator::evaluate(&scope, &ast)));
            r.map_err(|_| "PANIC".to_string())
        }
    };
    (out, start.elapsed())
}

fn same(a: &Json, b: &Json) -> (bool, bool) {
    // (equal, equal-only-within-float-tolerance)
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if x == y { (true, false) } else if (x - y).abs() < 1e-9 * x.abs().max(1.0) { (true, true) } else { (false, false) }
        }
        (Json::Array(x), Json::Array(y)) if x.len() == y.len() => {
            let mut float = false;
            for (p, q) in x.iter().zip(y) { let (e, f) = same(p, q); if !e { return (false, false) } float |= f; }
            (true, float)
        }
        (Json::Object(x), Json::Object(y)) if x.len() == y.len() => {
            let mut float = false;
            for (k, p) in x { let Some(q) = y.get(k) else { return (false, false) }; let (e, f) = same(p, q); if !e { return (false, false) } float |= f; }
            (true, float)
        }
        _ => (a == b, false),
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("cases.json");
    let cases: Vec<Json> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let (mut pass, mut float_only, mut fail) = (0, 0, vec![]);
    let mut total_time = std::time::Duration::ZERO;
    for c in &cases {
        let feel = c["feel"].as_str().unwrap();
        let (got, took) = run(feel, &c["data"]);
        total_time += took;
        let id = c["id"].as_str().unwrap();
        let expect_err = c.get("error").and_then(Json::as_bool) == Some(true);
        let verdict: Result<bool, String> = match (&got, expect_err) {
            (Err(_), true) => Ok(false),
            (Ok(v), true) => Err(format!("feelin refuses it; dsntk gives {}", to_json(v))),
            (Err(e), false) => Err(format!("dsntk refuses it: {}", e.lines().next().unwrap_or(""))),
            (Ok(v), false) => {
                let want: Json = if c.get("fn_row").is_some() { serde_json::from_str(c["result_json"].as_str().unwrap()).unwrap() } else { c["result"].clone() };
                let mut gotj = to_json(v);
                if c.get("fn_row").is_some() { gotj = serde_json::from_str(&serde_json::to_string(&gotj).unwrap()).unwrap(); }
                let (eq, fl) = same(&want, &gotj);
                if eq { Ok(fl) } else { Err(format!("feelin {} | dsntk {}{}", want, gotj, null_message(v).map(|m| format!("  [{m}]")).unwrap_or_default())) }
            }
        };
        match verdict {
            Ok(true) => { pass += 1; float_only += 1; }
            Ok(false) => pass += 1,
            Err(why) => fail.push(format!("{id}\n    {feel}\n    {why}")),
        }
    }
    println!("cases {}  same {}  (of which equal only within float tolerance {})  differ {}", cases.len(), pass, float_only, fail.len());
    println!("average parse+evaluate {:?}", total_time / cases.len() as u32);
    for f in &fail { println!("DIFF {f}"); }

    println!("\n== host function through the public API");
    for f in ["fileExists(\"coverage.tests.yml\")", "truncate(title, 10)", "for s in [\"checkout\", \"auth\"] return ownerOf(s)"] {
        let (r, _) = run(f, &json!({"title": "A very long title"}));
        println!("{f}  =>  {:?}", r.map(|v| to_json(&v)));
    }

    println!("\n== are error kinds distinguishable");
    for f in ["null + 1", "\"a\" + 1", "x.y", "cart.missing", "1 / 0", "[1,2,3][0]", "\"5\" = 5", "count(null)", "0.1 + 0.2 = 0.3"] {
        let (r, _) = run(f, &json!({"x": null, "cart": {"a": 1}}));
        match r { Ok(v) => println!("{f:<18} => {:<8} message: {:?}", to_json(&v).to_string(), null_message(&v)), Err(e) => println!("{f:<18} => parse error {e}") }
    }

    println!("\n== syntax tree: can names be listed without evaluating");
    let scope = FeelScope::new();
    for f in ["cart.items[price > 10].name", "{a: 1, b: a + 1}.b", "for x in cart.items return x.price * vars.rate", "vars.method == \"GET\""] {
        match dsntk_feel_parser::parse_expression(&scope, f, false) {
            Ok(ast) => println!("{f}\n{:?}", ast),
            Err(e) => println!("{f}\n  parse error: {e}"),
        }
    }

    println!("\n== thread safety");
    fn is_send_sync<T: Send + Sync>() {}
    is_send_sync::<dsntk_feel_parser::AstNode>();
    println!("AstNode: Send + Sync. FeelScope: RefCell inside, so one per thread.");
}
