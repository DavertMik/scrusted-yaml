use dsntk_feel::context::FeelContext;
use dsntk_feel::values::Value;
use dsntk_feel::{FeelNumber, FeelScope, Name};
use std::str::FromStr;

fn scope_with(names: &[(&str, Value)]) -> FeelScope {
    let mut ctx = FeelContext::default();
    for (n, v) in names { ctx.set_entry(&Name::from(*n), v.clone()); }
    let s = FeelScope::new(); s.push(ctx); s
}
fn num(n: &str) -> Value { Value::Number(FeelNumber::from_str(n).unwrap()) }
fn ctx(entries: &[(&str, Value)]) -> Value {
    let mut c = FeelContext::default();
    for (n, v) in entries { c.set_entry(&Name::from(*n), v.clone()); }
    Value::Context(c)
}

fn main() {
    let empty = FeelScope::new();
    let item = ctx(&[("price", num("12"))]);
    let data = scope_with(&[
        ("cart", ctx(&[("items", Value::List(vec![item.clone(), item]))])),
        ("vars", ctx(&[("rate", num("2")), ("plan", Value::String("pro".into()))])),
        ("limit", num("60")),
    ]);
    println!("== does parsing need to know the names first?");
    for f in [
        "for x in cart.items return x.price * vars.rate",
        "for x in cart.items return x.price*2",
        "x.price * 2",
        "a * b",
        "a*b",
        "limit / 6",
        "per_minute-1",
        "vars.plna = \"pro\"",
        "origin + 1",
        "item-count + 1",
        "if vars.plan = \"pro\" then 600 else 60",
    ] {
        let e = dsntk_feel_parser::parse_expression(&empty, f, false);
        let d = dsntk_feel_parser::parse_expression(&data, f, false);
        println!("{f:<48} empty scope: {:<6} data scope: {}", if e.is_ok() { "ok" } else { "ERROR" },
            match d { Ok(ast) => format!("{:?}", ast).chars().take(110).collect::<String>(), Err(err) => format!("ERROR {err}") });
    }

    println!("\n== can a context entry replace a built-in (number with one argument)?");
    let s = scope_with(&[("number", Value::String("shadow".into()))]);
    let ast = dsntk_feel_parser::parse_expression(&s, "number(\"42\")", false).unwrap();
    println!("number(\"42\") with an entry named number => {}", dsntk_feel_evaluator::evaluate(&s, &ast));

    println!("\n== speed: parse once, evaluate many times");
    let f = "if vars.plan = \"pro\" then floor(limit / 6) else limit";
    let ast = dsntk_feel_parser::parse_expression(&data, f, false).unwrap();
    let t = std::time::Instant::now();
    for _ in 0..100_000 { std::hint::black_box(dsntk_feel_evaluator::evaluate(&data, &ast)); }
    println!("evaluate (tree walk each time): {:?} per call", t.elapsed() / 100_000);
    let ev = dsntk_feel_evaluator::prepare(&ast);
    let t = std::time::Instant::now();
    for _ in 0..100_000 { std::hint::black_box(ev(&data)); }
    println!("prepared evaluator:             {:?} per call, result {}", t.elapsed() / 100_000, ev(&data));
    let t = std::time::Instant::now();
    for _ in 0..10_000 { std::hint::black_box(dsntk_feel_parser::parse_expression(&data, f, false).unwrap()); }
    println!("parse:                          {:?} per call", t.elapsed() / 10_000);
}
