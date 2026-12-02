use scrusted_feel::{Value, eval_with};

fn ev(s: &str) -> Result<Value, String> {
    let items = scrusted_feel::json::from_json(&serde_json::json!([
        {"name": "Dune", "category": "books", "price": 12, "qty": 2, "on_sale": false},
        {"name": "Lamp", "category": "home", "price": 40, "qty": 1, "on_sale": false},
        {"name": "Emma", "category": "books", "price": 8, "qty": 3, "on_sale": true},
        {"name": "Socks", "category": "socks", "price": 5, "qty": 3, "on_sale": false}
    ]));
    eval_with(s, [("items", items), ("n", Value::from(7))])
}

#[test]
fn smoke() {
    let cases = [
        ("1 + 2 * 3", "7"),
        ("0.1 + 0.2 = 0.3", "true"),
        ("items[category = \"books\"].name", "[\"Dune\", \"Emma\"]"),
        ("items[-1].name", "Socks"),
        ("sum(for i in items return i.price * i.qty)", "103"),
        ("sort(items, function(a, b) a.price < b.price).name", "[\"Socks\", \"Emma\", \"Dune\", \"Lamp\"]"),
        ("for n in 1..5 return if n = 1 then 1 else partial[-1] * n", "[1, 2, 6, 24, 120]"),
        ("{ a: 1, b: a + 1 }.b", "2"),
        ("string(date(\"2026-11-25\") + duration(\"P5D\"))", "2026-11-30"),
        ("day of week(date(\"2026-11-25\"))", "Wednesday"),
        ("week of year(date(\"2026-11-25\"))", "48"),
        ("string(years and months duration(date(\"2025-01-01\"), date(\"2026-03-01\")))", "P1Y2M"),
        ("27 in (24..27)", "false"),
        ("n between 1 and 7", "true"),
        ("slug(\"Summer Sale: 50% off!\")", "summer-sale-50-off"),
        ("camelcase(\"order line_items\")", "orderLineItems"),
        ("titlecase(\"order line_items\")", "Order Line Items"),
        ("snakecase(\"order lineItems\")", "order_line_items"),
        ("stddev([2, 4, 4, 6])", "1.6329931618554520654648560498"),
        ("round half down(2.345, 2)", "2.34"),
        ("matches(\"release/2.4\", \"^release/\\d+\\.\\d+$\")", "true"),
        ("replace(\"2024-01-05\", \"-\", \"/\")", "2024/01/05"),
        ("some i in items satisfies i.price > 30", "true"),
        ("get entries({ free: 0, team: 12 })", "[{key: \"free\", value: 0}, {key: \"team\", value: 12}]"),
        ("mode([1, 2, 2, 3])", "[2]"),
        ("index of([\"a\", \"b\", \"a\"], \"a\")", "[1, 3]"),
        ("decimal(103 / 3, 2)", "34.33"),
        ("n in 1, 2, 7", "true"),
        ("(function(wanted) items[category = wanted])(\"books\").name", "[\"Dune\", \"Emma\"]"),
        ("@\"2026-11-25\".year", "2026"),
        ("before(1, [2..5])", "true"),
        ("meets([1..3], [3..5])", "true"),
    ];
    let mut bad = Vec::new();
    for (src, want) in cases {
        let got = match ev(src) {
            Ok(v) => v.to_feel_string(),
            Err(e) => format!("ERR {e}"),
        };
        if got != want {
            bad.push(format!("{src}\n   got  {got}\n   want {want}"));
        }
    }
    for refused in ["a == b", "not x", "x in [1] and y", "a && b", "'x'", "if a then b", "l[0]", "l[not(x)]", "a ? b : c"] {
        match scrusted_feel::Formula::parse(refused) {
            Ok(_) => bad.push(format!("{refused} parsed")),
            Err(e) => println!("{refused:20} -> {}", e.message),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
