# Spike: can dsntk run scripted-yaml's formulas?

Date: 2026-12-02. dsntk crates 0.3.0 (released 2026-04-29), Rust 1.93.1.

**Verdict: do not build on dsntk.** It gives the same answer as `feelin` on
nearly every case, and it accepts Rust functions. But its parser reads
`a * b` as one name when `a` and `b` are not known in advance, and its errors
cannot be sorted into "fine" and "a mistake". Both break rules of the spec.
dsntk stays useful as a test oracle (section 11 of `../SPEC.md`).

## What was run

| Program | Does |
|---|---|
| `export-cases.ts` | runs in the scripted-yaml repo with `bun`; writes `cases.json`: 138 formulas of `docs/examples/` with `feelin`'s answer, and the 92 rows of `docs/functions.md` |
| `src/main.rs` | evaluates every case with dsntk and compares; passes four Rust functions; prints error messages; prints syntax trees |
| `src/bin/probe.rs` | parsing with and without known names; replacing a built-in; speed |

```
bun export-cases.ts cases.json        # in the scripted-yaml repo
cargo run --release -- cases.json
cargo run --release --bin probe
```

`run-output.txt` is the output of the first program.

## Results

### Same answers: 213 of 230

The 17 that differ:

| Cases | What | Who is right |
|---|---|---|
| 10 | the one-word text functions (`trim`, `slug`, …) | not in FEEL; scripted-yaml adds them. Added as Rust functions they would work |
| 4 | traps 8, 9, 23, 25: `x in [..] and y`, `x in [..] or y`, `[not(on_sale)]`, a host function alone as a filter | **dsntk**. `feelin` silently gives a wrong answer or refuses |
| 2 | `number("42")` with one argument | `feelin`. dsntk wants FEEL's three arguments; a built-in cannot be replaced (probe) |
| 1 | `round half down(2.345, 2)`: `feelin` 2.35, dsntk 2.34 | **dsntk**. `feelin`'s answer is a binary-float artefact; `docs/functions.md` records it |

Leaving out the ten functions dsntk was never meant to have: 213 of 220
(96.8%), and each of the other seven differences has a reason.

### Rust functions: work

A Rust closure becomes a FEEL function through public types:
`Value::FunctionDefinition(params, FunctionBody::LiteralExpression(Arc::new(closure)), false, Closure::default(), FeelContext::default(), FeelType::Any)`.
`fileExists`, `truncate` and `ownerOf` (inside a `for`) all gave the right
results. The variant is a six-field tuple with no constructor, so any 0.x
release may break it.

### Error kinds: cannot be told apart

| Formula | dsntk | Spec (section 3.4) wants |
|---|---|---|
| `null + 1` | null, **no message** | an error |
| `"a" + 1` | null, message | an error |
| `1 / 0` | null, message | an error |
| `x.y` with `x` null | null, no message | fine |
| `cart.missing` | null, message | fine |
| `[1,2,3][0]` | null, message | fine |
| `"5" = 5` | null, message | fine |
| `count(null)` | **1** (`feelin`: null) | null |

A message does not mean a mistake, and its absence does not mean none. Sorting
them would mean matching message text, and `null + 1` could not be reported at
all, though scripted-yaml reports it.

### Parsing depends on the names known beforehand

FEEL allows `+ - * / .` inside names. dsntk follows the standard and decides
by the names in scope when it parses:

| Formula | Names unknown | Names known |
|---|---|---|
| `a * b` | one name `a*b` | `a * b` |
| `origin + 1` | one name `origin+1` | `origin + 1` |
| `item-count + 1` | `item - (count+1)` | |
| `for x in cart.items return x.price * vars.rate` | syntax error | parses |

So a typo does not give "unknown name `origin`"; it gives a formula that
reads a name `origin+1`, which is null. Adding a key to a file could change
how another formula parses. `feelin`, and the parser the spec plans, read
`a * b` as a product whatever names exist.

### `==`

`vars.method == "GET"` parses as `vars.method = (= "GET")`, as in `feelin`: the
trap can be found in the tree (`Eq(_, UnaryEq(_))`).

### Speed

| Operation | Time |
|---|---|
| parse `if vars.plan = "pro" then floor(limit / 6) else limit` | 18 µs |
| evaluate it, tree walk | 525 ns |
| evaluate it, prepared once (`prepare`) | 275 ns |

Fast enough by far.

### Weight

- 172 crates in the dependency tree. `dsntk-feel-evaluator` always pulls in
  `reqwest` with `tokio`, `hyper` and `rustls`, for calling Java functions over
  HTTP. No feature turns it off.
- Numbers come from `dfp-number-sys`, which compiles Intel's decimal library
  from C with `cc`: a C compiler is needed at build, and cross builds (musl,
  WASM) are harder.
- A full release build took about one minute on 16 cores.
- `FeelScope` holds a `RefCell`: one scope per thread. `AstNode` is
  `Send + Sync`.

## What dsntk is good for

1. **A test oracle.** For dates, times, durations and ranges, run the same
   formula through `scrusted-feel` and dsntk in a property test; a difference
   is a bug in one of them.
2. **The four traps.** dsntk confirms the intended answer where `feelin` is
   wrong; that supports refusing those forms (spec 3.8) rather than copying
   `feelin`.
3. **Reference code.** It is MIT or Apache-2.0: its built-in functions,
   temporal types and their tests can be read, and code adapted with
   attribution.
