# scrusted-feel

The FEEL expression language (DMN's Friendly Enough Expression Language), as
[Scrusted-yaml](https://github.com/DavertMik/scrusted-yaml) uses it: a lexer, a
parser that refuses the forms that silently give a wrong answer (`a == b`,
`not x`, `x in [..] and y`, …), the names a formula reads without evaluating
it, a lazy evaluator with limits, and FEEL's built-in functions plus ten
one-word text functions (`slug`, `camelcase`, `trim`, …). Numbers are decimals.

```rust
use scrusted_feel::{Formula, Value, eval_with};

let formula = Formula::parse("if total > 100 then total * 0.9 else total").unwrap();
assert_eq!(formula.references()[0].head.as_ref(), "total");

let value = eval_with("sum(for n in [1, 2, 3] return n * 2)", [("unused", Value::Null)]).unwrap();
assert_eq!(value, Value::from(12));
```

Evaluate against your own names with an `Env` (a `MapEnv` holds values by
name); `Budget` carries the limits and the clock of one evaluation.

License: MIT.
