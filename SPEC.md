# Scrusted-yaml

Status: specification for a Rust rewrite of scripted-yaml, built in this
repository (`crates/`). Where the implementation settles something this text
left open, it is listed under "Implementation notes" at the end.

Scrusted-yaml is a Rust library that validates, loads and resolves
**scripted-yaml files**: YAML that carries small pieces of logic in marked keys
(`key!:`), with formulas written in FEEL. The file format keeps its name,
scripted-yaml, because the same files run in both libraries:

| | scripted-yaml | Scrusted-yaml |
|---|---|---|
| Language | TypeScript | Rust |
| Package | `scripted-yaml` on npm | `scrusted-yaml` on crates.io |
| Formulas | FEEL, run by `feelin` | FEEL, run by its own `scrusted-feel` crate |
| Built for | pipelines, agents, editors, Workers | web servers: rules reloaded while the server runs |

The reference is scripted-yaml 0.3.0: its `SPEC.md`, `docs/functions.md`,
`docs/examples/` and `templates/`. Section 4 restates every rule of the file
language that this library implements, so this document can be read alone.
Where the two disagree, this document says so and says why (section 2.3).

## 1. Goals

1. **Same files.** A file that validates in both libraries gives the same result
   in both. One shared conformance suite (section 11) proves it.
2. **Live reload.** Rule files change while the server runs. A change goes live
   only after it passes every check, in one atomic swap; a broken change is
   refused and the previous version keeps serving (section 6).
3. **Native Rust.** Values go in as anything `serde::Serialize` and come out as
   any `serde::Deserialize` type. Resolving is synchronous, in memory, and
   `Send + Sync`, so it runs inside an async request handler without blocking.
4. **Safe to edit live.** People who are not Rust developers change the files
   on a running server, so evaluation has limits (section 7), and the parser
   refuses the FEEL forms that silently give a wrong answer (section 3.8).

Not goals:

- `$import` of `.ts`, `.js` or `.md` files. A function comes from `$functions`,
  passed by the application (section 4.7).
- The `mdq` integration and Markdown front matter. An application that needs
  them reads the Markdown itself and passes the YAML block as text.
- Asynchronous formulas or functions. Anything that waits happens before
  `resolve`, and its result is passed as a variable.

## 2. Same files, two libraries

### 2.1 The rule

A file that both libraries accept gives the same result in both, apart from
the cases in 2.3. Scrusted-yaml may **refuse** a file that scripted-yaml
accepts, but only where scripted-yaml would compute a wrong answer without
complaint, and only with a message that says how to write it. It never gives
a different value for the same accepted file.

### 2.2 The portable profile

The features a file may use when it must load in both libraries:

| Feature | scripted-yaml | Scrusted-yaml |
|---|---|---|
| `key:`, `key!:`, `key!name:`, `$keywords` | yes | yes |
| `{{ }}` in text | yes | yes |
| `$vars`, `$value`, `$functions` (defined and declared) | yes | yes |
| `$import` of `.yml` / `.yaml` | yes | yes |
| `$import` of `.ts` / `.js` | yes | **no**: a validation error with a hint |
| `$import` of `.md` | yes | **no**: a validation error with a hint |
| `$if!`, `$unless!`, `$each!` + `$as`, `$when` + `$else` | yes | yes |
| `$schema`, `$dsl`, `markers` shapes, `key`, `rules` | yes | yes |
| `$extends` with `$replace`, `$before`, `$after`, `$add`, `$remove`, `base` | yes | yes |
| merged form with `$base` | yes | yes |
| templates `scripted-yaml/state-machine`, `navigation-ui`, `forms` | yes | yes, the same files, bundled |
| `$tests` | yes | yes |

The hint for a `.ts` import: "Scrusted-yaml does not import code. Declare
`fileExists(path)` under `$functions` without `!`, and pass it to `resolve`."

### 2.3 Where Scrusted-yaml differs on purpose

| Case | scripted-yaml | Scrusted-yaml | Why |
|---|---|---|---|
| Numbers | JavaScript doubles: `0.1 + 0.2 = 0.3` is `false` | decimals: `true` | FEEL's own standard says decimal; rules hold money |
| `a == b` | null, no warning | validation error: "use one `=`" | a silent wrong answer (3.8) |
| `x in [..] and y` without brackets | read as `x in ([..] and y)`, silently | validation error: "put the `in` test in brackets" | a silent wrong answer (3.8) |
| `not x` without brackets | one name `not x`, a warning | validation error | a wrong answer |
| A value that starts with `!x` (a YAML tag) | the tag is dropped, silently | validation error | a lost value |
| A reference in an `if` branch not taken | computed anyway (`feelin` reads every name first) | not computed | lazy evaluation is the language's own rule (4.4) |
| A formula that runs too long | runs | an error past the limits (7) | edited live by people |

The second column of the first row is the only case where a file accepted by
both gives a different value. Conformance cases that depend on binary
rounding are marked and skipped (section 11).

## 3. The formula language

### 3.1 Why FEEL, and not an expression language Rust already has

Rust has several embeddable expression languages. They were compared on what
this library needs: list the names a formula reads **without** evaluating it
(validation and lazy order depend on it), register host functions, null-safe
paths, list filters and loops, synchronous, and an implementation in
TypeScript too.

| Candidate | Lists names without evaluating | Host functions | TS implementation | Fits YAML values | Verdict |
|---|---|---|---|---|---|
| **CEL**, crate `cel` 0.16 | yes: `Program::references()` | yes: `Context::add_function` | `@marcbachmann/cel-js` | no: `a ? b : c`, `!x`, `&&` | the best engine; the wrong syntax for YAML |
| **ZEN**, crate `zen-expression` 2.1 (GoRules) | a public `parser` with a `Node` enum; no listing seen | not confirmed | `@gorules/zen-engine` | no: `? :`, `==` | not confirmed on the two needs that matter |
| **Rhai**, **evalexpr** | no | yes | no | statements and assignment | scripting languages: too much |
| **FEEL**, crate `dsntk-feel` 0.3 | only with every name known before parsing | yes, through an internal tuple variant | `feelin` | yes | spiked: refused, see below |
| **FEEL, own crate** | yes, by design | yes, by design | `feelin` | yes | **chosen** |

Three reasons decide it:

1. **YAML.** A plain YAML value cannot hold `: ` and cannot start with `!`,
   `&` or `*` (section 4.12). CEL's and ZEN's ternary `a ? b : c` and CEL's
   `!x` and `&&` hit both: every such formula would need quotes. FEEL was kept
   for scripted-yaml for this reason: `if a then b else c`, `not(x)`, `and`.
2. **Same files.** Every file, template, example and skill of scripted-yaml is
   FEEL. Another language means rewriting both libraries and every file.
3. **What is used is small.** scripted-yaml uses a known part of FEEL: the
   forms in `docs/examples/` and the functions in `docs/functions.md`. That
   part is specified below and fits in one crate.

Rust's parsing crates are used to build it: `logos` for the lexer, a
hand-written Pratt parser on top (FEEL's multi-word names and its `in` rule
need context a parser generator handles badly, and error messages need
positions).

**dsntk was spiked and is not used** (a spike, kept in the history of this repository). It gives
`feelin`'s answer on 213 of 230 cases, and on four traps it gives the right
answer where `feelin` is wrong. Rust functions can be passed to it. Two
findings rule it out:

- **Parsing depends on the names in scope.** FEEL allows `+ - * / .` inside
  names, and dsntk follows the standard: with `a` and `b` unknown, `a * b` is
  one name `a*b`, and `origin + 1` is a name `origin+1`. A typo then gives a
  silent null instead of "unknown name `origin`", and adding a key to a file
  can change how another formula parses. Section 4.3 rules this out: a name in
  a file is an identifier, so `scrusted-feel` reads `a * b` as a product
  whatever names exist.
- **Errors cannot be sorted.** Every failure is a null with or without a
  message, and the message does not follow the kind: `null + 1` has none,
  `cart.missing` has one. Section 3.4 needs `null + 1` as an error and a field
  of null as fine.

Its weight counts too: 172 crates, `reqwest` and `tokio` always pulled in for
Java functions, and a C library compiled for its decimal numbers. dsntk is used
as a **test oracle** for dates, times, durations and ranges (section 11).

### 3.2 Grammar

One formula is one expression. There is no assignment and no statement.

```
expression   = if | for | quantified | function | disjunction
if           = "if" expression "then" expression "else" expression
for          = "for" iteration { "," iteration } "return" expression
iteration    = name "in" (expression | expression ".." expression)
quantified   = ("some" | "every") name "in" expression { "," name "in" expression }
               "satisfies" expression
function     = "function" "(" [ name { "," name } ] ")" expression
disjunction  = conjunction { "or" conjunction }
conjunction  = comparison { "and" comparison }
comparison   = sum [ ("=" | "!=" | "<" | "<=" | ">" | ">=") sum
                   | "between" sum "and" sum
                   | "in" in-target
                   | "instance" "of" type ]
in-target    = sum | "(" tests ")" | tests        // see 3.8 for what may follow
tests        = sum { "," sum }                    // x in 1, 2, 3
sum          = product { ("+" | "-") product }
product      = power { ("*" | "/") power }
power        = unary [ "**" unary ]
unary        = [ "-" ] postfix
postfix      = primary { "." name | "[" expression "]" | "(" arguments ")" }
arguments    = [ argument { "," argument } ]
argument     = expression | name ":" expression   // named arguments
primary      = number | string | "true" | "false" | "null"
             | temporal ("@" string)
             | list "[" [ expression { "," expression } ] "]"
             | range  ("[" | "(" | "]") sum ".." sum ("]" | ")" | "[")
             | context "{" [ entry { "," entry } ] "}"
             | name | "(" expression ")"
entry        = (name | string) ":" expression     // later entries read earlier ones
```

Lexical rules:

- A name is `[A-Za-z_][A-Za-z0-9_]*`. Names in the file are identifiers
  (section 4.3), so a name never holds a space, with one exception: the
  multi-word **built-in function names** (`get value`, `string join`,
  `date and time`, `years and months duration`). The lexer matches them from a
  fixed table, longest first, and only when `(` follows. That is why
  `date and time(…)` is a call and `a and b` is a conjunction.
- `item` inside `[ ]` names the item being filtered.
- Strings are in double quotes, with `\"`, `\\`, `\n`, `\t`, `\uXXXX`. Single
  quotes are an error ("text is in double quotes").
- Numbers: `12`, `12.5`, `.5`. No exponent, no hex.
- Comments: `// …` to the end of the line, and `/* … */`.
- A formula may span lines; line breaks are spaces.

Precedence, lowest first: `if`/`for`/`some`/`every`/`function`, `or`, `and`,
comparison (`=`, `!=`, `<`, `<=`, `>`, `>=`, `between`, `in`, `instance of`),
`+ -`, `* /`, `**`, unary `-`, postfix (`.`, `[ ]`, call).

### 3.3 Values

```rust
pub enum Value {
    Null,
    Bool(bool),
    Number(Decimal),              // rust_decimal: 28 significant digits
    String(Arc<str>),
    List(Arc<[Value]>),
    Map(Arc<IndexMap<Arc<str>, Value>>),   // key order kept, as written
    Date(NaiveDate),
    Time(NaiveTime),              // with an optional offset
    DateTime(DateTime<FixedOffset>),
    DayTimeDuration(Duration),    // P1DT12H
    YearMonthDuration(i64),       // months: P1Y2M
    Range(Arc<Range>),            // [1..5], (1..5)
    Function(Arc<Function>),      // a FEEL function value or a host function
    Host(Arc<dyn HostValue>),     // what a marker function returned (5.7)
}
```

- Values are immutable and cheap to clone (`Arc`). A resolved document shares
  them with the next resolve where nothing changed.
- `Map` keeps key order: results are compared as FEEL's `=` compares (order
  does not matter), but they are printed in the order written.
- Equality (`=`) is FEEL's: numbers by value, lists by item, maps by entry in
  any order, dates by instant. Two values of different types are not equal and
  not unequal: `"5" = 5` is null.

### 3.4 Null, errors and warnings

FEEL gives null where other languages fail. This library keeps FEEL's results
and adds a severity to each case, so an application sees the mistakes:

| Case | Result | Reported |
|---|---|---|
| A field of null: `vars.user.name` with no user | null | no |
| A missing map key: `{a: 1}.b` | null | no |
| A list position out of range: `list[0]`, `list[9]` | null | no |
| A comparison of different types: `"5" = 5`, `null > 1` | null | no |
| `and` / `or` with null: `true and null` | null; `false and null` is false; `true or null` is true | no |
| `not(x)` of a non-boolean | null | no |
| `if null then a else b` | `b` | no |
| Arithmetic on null or wrong types: `null + 1`, `"a" + 1` | null | **error** at resolve, with file, key and position |
| `1 / 0` | null | **error** |
| A built-in given a wrong type: `count(null)` | null | no (as `feelin`) |
| A host function that returns `Err` | | **error** naming the function |
| A name read at resolve that is not defined | | impossible: validation refuses it (4.3) |

The rows marked error match scripted-yaml, which turns `feelin`'s warnings into
errors, except reading a field of null.

`Resolve::strict_nulls(true)` turns every "null, not reported" row into an
error too. It is meant for authorization files, where a null must never be
read as "no".

### 3.5 Names a formula reads

Parsing a formula gives its syntax tree and its **references**, without
evaluating anything. Validation and lazy resolution both use them.

```rust
pub struct Reference {
    pub head: Arc<str>,          // "prerequisites"
    pub path: Vec<Arc<str>>,     // ["local"]
    pub call: bool,              // fileExists(...)
    pub in_filter: bool,         // inside [ ], where a bare name may be a field of the item
    pub span: Span,              // position in the formula, for messages
}
```

- Names the formula makes itself are not references: loop variables of `for`,
  `some`, `every`; parameters of `function`; entries of a `{ }` context;
  `item` inside `[ ]`.
- A path stops at the first `[ ]` or call: in `cart.items[price > 10].name`
  the reference is `cart.items`; `price` is `in_filter`; `name` is a field of
  the result.

### 3.6 Built-in functions

Exactly the functions of scripted-yaml's `docs/functions.md`, with the
results written there; every row is a conformance case (section 11). In short:

| Group | Functions |
|---|---|
| Text, one word (added by scripted-yaml) | `trim`, `lowercase`, `uppercase`, `capitalize`, `slug`, `snakecase`, `kebabcase`, `camelcase`, `pascalcase`, `titlecase` |
| Display, one word (added by scripted-yaml) | `plural`, `sentence`, `truncate`, `fixed`, `grouped`, `ordinal`, `relative` |
| Missing values (added by scripted-yaml) | `presence(a, b, …)`, `positive(value, default)` |
| Text, FEEL | `string`, `string length`, `substring`, `substring before`, `substring after`, `contains`, `starts with`, `ends with`, `split`, `string join`, `replace`, `matches`, `upper case`, `lower case` |
| Numbers | `number`, `decimal`, `floor`, `ceiling`, `abs`, `round up`, `round down`, `round half up`, `round half down`, `modulo`, `sqrt`, `exp`, `log`, `odd`, `even` |
| Lists | `count`, `sum`, `min`, `max`, `mean`, `median`, `mode`, `stddev`, `product`, `all`, `any`, `list contains`, `index of`, `sublist`, `append`, `concatenate`, `insert before`, `remove`, `list replace`, `reverse`, `union`, `distinct values`, `flatten`, `sort` |
| Maps | `dig` (added by scripted-yaml: `get value` in one word), `get value`, `get entries`, `context`, `context put`, `context merge` |
| Logic | `not`, `is` |
| Dates and times | `date`, `time`, `date and time`, `duration`, `years and months duration`, `now`, `today`, `day of week`, `day of year`, `month of year`, `week of year`, `@"…"` literals, and the properties `year`, `month`, `day`, `weekday`, `hour`, `minute`, `second` |
| Ranges | `before`, `after`, `meets`, `met by`, `overlaps`, `includes` |

Rules every built-in follows:

- Positions start at 1; a negative position counts from the end.
- A wrong type gives null.
- `sum`, `min`, `max`, `mean` of an empty list are null.
- The one-word text functions must give exactly scripted-yaml's results.
  scripted-yaml takes them from `change-case` and `@sindresorhus/slugify`; the
  Rust versions are written to match, and the conformance suite carries a
  long list of tricky inputs (acronyms, digits, accents, emoji) for them.
- The display functions give the words a message shows around a number, a
  list or a date: `plural(3, "commit")` is "3 commits", `sentence(list)`
  "a, b and c", `truncate(text, 20)` at most 20 characters ending in "…",
  `fixed(12.5, 2)` "12.50", `grouped(1234567.5, 2)` "1,234,567.50",
  `ordinal(22)` "22nd", `relative(when)` "3 days ago" or "tomorrow", seen
  from now (the clock `now()` reads) or from a second argument. `relative` takes a
  date, a date and time or ISO text; a date counts in whole days.
- `presence(a, b, …)` gives the first value that is present, as Rails'
  `presence`: not null, not blank text, not an empty list or map; `false` and
  `0` are present; null when none is.
- `positive(value, default)` reads a count a person typed: the whole number in
  it (as the lenient `number` finds it, rounded down), at least 1, or the
  default when there is none: `positive("50 issues", 200)` is 50,
  `positive("0", 200)` is 1, `positive(null, 200)` is 200.
- `number` is FEEL's, made lenient as scripted-yaml makes it: it also takes a
  number, and text that is not a number as a whole gives the first number in
  it (`"12 tests"` is 12, `"-3 items"` is -3, `"issue-5"` is 5). Text without
  one, empty text and the same grouping and decimal separator give null.
- `replace` and `matches` use the `regex` crate. Patterns that the `regex`
  crate does not support (look-around, back-references) are a validation error
  when written as a literal, and an error at resolve otherwise.
- `now()` and `today()` read a clock the application can set:
  `Resolve::clock(…)`, so tests are repeatable.

FEEL names eight more range functions (`overlaps before`, `finishes`, …) that
scripted-yaml does not have. Calling one is a validation error here too.

### 3.7 Text with `{{ }}`

A plain value that holds `{{ … }}` is a template: text with formulas in it.
scripted-yaml reads it with `feelers`; this library splits it itself:

- `{{` opens a formula; the formula ends at the first `}}` that is outside a
  string literal and outside `{ }` brackets of the formula.
- A formula that does not close is a validation error.
- Each formula is parsed as in 3.2. A null result renders as nothing. A number
  renders as FEEL's `string(n)`: `1.50` is `"1.5"`.
- `${NAME}` is not template syntax and stays as written.
- How to write a literal `{{` is not defined, as in scripted-yaml.

### 3.8 What the parser refuses

Each of these parses in `feelin` and gives a wrong answer without complaint.
Each is a validation error here, with the fix in the message. They come from
scripted-yaml's `docs/examples/5-traps.yml`.

| Written | Message |
|---|---|
| `a == b` | "equals is one `=`" |
| `not x` | "`not` is a function: write `not(x)`" |
| `x in [..] and y`, `x in [..] or y` | "put the `in` test in brackets: `(x in [..]) and y`" |
| `a && b`, `a \|\| b`, `!a` | "write `and`, `or`, `not(a)`" |
| `c ? a : b` | "write `if c then a else b`" |
| `'text'` | "text is in double quotes" |
| `if a then b` | "`if` needs an `else`" |
| `list[0]` with a literal 0 | "positions start at 1" |
| `list[not(x)]`, `list[f(item)]`: a filter that is only a call | "compare it: `[not(x) = true]`" |

## 4. The file language

This section restates scripted-yaml's file language. Section references in
brackets point to scripted-yaml's `SPEC.md`.

### 4.1 Markers [3]

| Written | Means |
|---|---|
| `key:` | text or data; only `{{ }}` inside text is computed |
| `key!:` | the value is one formula |
| `key!name:` | the value, as written, goes to the application's marker function `name` |
| `$keyword:` | a word of the language |

A key is split at its **last** `!`. `key` and `key!` in the same map are an
error. A `!` value cannot start with a quote, `[` or `{` (YAML would read it
as something else): the whole value is put in single quotes.

### 4.2 A file is self-contained [2]

Everything a file uses is named in it. The only ways out are `$extends`,
`$import` and `$dsl`, written at the top with a path relative to the file.
`$dsl` only checks: removing it never changes a value.

### 4.3 Names [3.4]

- `vars.NAME` is a variable from `$vars`.
- `a.b.c` is the value at that path in the file. An item of a list is
  addressed by its `id` field (`stages.explore`), or by the field the schema
  names with `key:`.
- A bare name is looked up in order: names the construct gives (`$as`,
  function parameters, `with`), sibling keys, each enclosing map, the root,
  then functions.
- A name found nowhere is a validation error: "unknown name `origin`; for
  text, remove the `!`", with a "did you mean" when one is close
  (Damerau-Levenshtein ≤ 2).
- A key that a formula reads must be an identifier.
- A key may not have the name of a function the file defines or imports.
- A key may have the name of a built-in, but one formula may not both read the
  key and call the built-in.

### 4.4 `$value` and laziness [3.5]

A map with `$value` gives that value when a formula reads the map. Its other
keys stay reachable by path.

```yaml
discount:
  loyalty!: if is_vip then vars.cart.subtotal * 0.05 else 0
  volume!: if vars.cart.subtotal >= 200 then 15 else 0
  $value!: max(loyalty, volume)
  note: The bigger of the two discounts applies.
```

- Nothing is computed until something reads it; each key is computed once
  per resolve. The order of keys means nothing.
- A key that reads itself, directly or through others, is a validation error
  that prints the cycle: `a → b → a`.
- Unlike `feelin`, the evaluator reads a reference only when the branch that
  holds it runs (2.3).
- One formula may not read a node's `$value` and a key beside it
  (`check` and `check.message`).

### 4.5 `$vars` [3.6]

```yaml
$vars:
  BASE_BRANCH: { default: origin/main }
  TOKEN: { optional: true, secret: true, about: API key. }
  amount: { type: number }
  '/[A-Z][A-Z0-9_]*/': { optional: true }
```

- Required unless `optional: true` or a `default`.
- `type` is checked when written: `text`, `number`, `integer` (a whole
  number), `boolean`, `list`. A named type is not checked.
- `values: [free, pro]` lists the only values the variable takes; `min` and
  `max` bound a number. `resolve` refuses any other value
  (`variable "plan" is one of "free", "pro"; it is "gold"`), and a property
  (4.8) tries exactly these.
- A key between slashes is a regular expression over the whole name.
- `secret: true` keeps the value out of `Debug` output, problems and traces.
- Unset and empty variables are null. A variable read but not declared is a
  warning and null.

### 4.6 Markers and computed markers [3.3, 7.3, 7.4]

- No marker is built in. The application registers each name. An unregistered
  marker is a validation error.
- The library never looks inside a marked value, and never changes what the
  marker function returned.
- A **computed** marker receives the value as text or data, with `{{ }}` and
  formulas inside it computed at resolve.
- A formula that reads a marked key reads it through `HostValue::read()`
  (5.7): a bool stays a bool, plain data stays data, anything else becomes
  text, and the texts `"1"` and `"0"` are `true` and `false`. Read at most
  once per resolve.
- The application may set a marked key's value after load
  (`document.marked()`), and the next resolve reads that value.

### 4.7 `$functions` and `$import` [3.7]

```yaml
$functions:
  inCart(wanted)!: cart.items[category = wanted]
  fileCount(mask):
    about: How many files match the mask.
```

- With `!`: a function defined in the file. The key is split at `(`, `,` and
  `)`.
- Without `!`: a function the application passes to `resolve`. Its value is a
  map with `about`, or nothing. A declared function that is not passed fails
  `resolve` before anything is computed.
- `$import` takes `.yml` and `.yaml` files: `./settings.yml: settings` gives
  the file's data under one name. An imported scripted-yaml file is loaded as
  one and resolved with the importing file's variables and functions.
- Any other extension is a validation error (2.2).

### 4.8 `$tests` [3.8]

```yaml
$tests:
  - about: A regular customer gets the VIP code
    vars:
      customer:
        orders: [1, 2]
        tags: [vip]
      cart:
        subtotal: 120
    expect:
      is_vip: true
      discount_codes.VIP20.valid: true
```

- Each test resolves the file with its `vars` and compares each key under
  `expect` with FEEL's `=`. A key is a path, as problems name it, or else a
  formula (`count(stages)`).
- `$tests` is not part of the data.
- Tests run at load when the builder asks for it, and always before a reload
  goes live (6).

**Properties.** `holds!` is a formula that must be true; a test may have it
beside `expect` or alone. `for` makes a test a property: it tries every
combination of values of some variables, and the test's own `vars` stay fixed.

```yaml
$tests:
  - about: Connect is always the last button
    for: all
    holds!: actions[-1].id = "connect"
  - about: Any name
    for:
      name: [GitHub, Jira]
    expect:
      actions.connect.disabled: false
```

- `for: all` tries the variables the checked keys read, and only those; the
  set grows as more are read. `for: [a, b]` names them; `for: { a: [1, 2] }`
  gives the values too.
- The values of a variable (its domain) are its `values`; else `false` and
  `true` for a boolean; empty and the variable's name for text; for a number
  with `min` or `max`, every integer between them (up to 100 of them) or else
  the two ends, and 0 and 1 without; the default first. A variable with none
  of these needs values under `for`.
- Cases with fewer changes from the defaults come first, and the test stops at
  the first that fails. It prints that case as a one-line flow-YAML test, with
  what the checked keys are in it, to paste as an example (as block YAML).
- With `for`, only what the test checks is computed. More than 10 000
  combinations is a failure: name fewer variables.
- `TestResult::cases` is the number of cases tried; the CLI prints
  ` (N cases)` when it is more than one.

### 4.9 Structure keywords [4]

- `$if!` and `$unless!` decide whether a node exists. They must give true or
  false; null is an error.
- `$when` holds a list of cases; each case is a map with `$if!` and keys to
  apply; every matching case applies, in order; `$else` applies when none did.
- `$each!` with `$as` repeats a list item per value of a list; `$if!` on the
  same item is checked per value. `$each!` must give a list.
- They are applied by `resolve`, never by `load`.

### 4.10 `$schema` and `$dsl` [5]

```yaml
$schema:
  required: [categories*:Category]
  optional: [agents]
  markers: { decide: Decide }
  Category:
    key: name
    required: [name, on:Trigger, agents*]
    optional: [files+, rules*:Rule]
    rules:
      - valid!: count(agents) > 0
        message: A category needs an agent.
  Trigger: [requirement, deploy, pull_request, schedule]
```

| Written | Means |
|---|---|
| `title` | a field, text unless said |
| `agents*` | many: a list, or a map whose keys are the items' names |
| `files+` | one value or a list of them |
| `launch:Look` | a field of a named shape |
| `Target: [issue, pr]` | a set of allowed words |
| `key: name` | the field that identifies an item |
| `rules:` | checks across the fields of one item |
| `markers: { decide: Decide }` | the shape of what is written under `key!decide:` |

- A missing required field, a word outside its set, or one value where many
  are marked: error. A key not listed: warning.
- A `rules` entry is computed at validation on items whose fields hold no
  formula and no `$when`; on the others, at resolve.
- `$dsl: ./x.dsl.yml` names a file holding the `$schema`, and variables every
  file of the kind may read. It only checks.

### 4.11 `$extends` [6]

A file that starts with `$extends: ./base.yml` is a patch.

| Keyword | Where | Effect |
|---|---|---|
| `$replace` | in an item | overwrites the listed fields; each must exist |
| `$before` / `$after` | in a collection | new items at the start / end |
| `$before` / `$after` | in one item | new items in front of / behind it |
| `$before` / `$after` | in a text or list field | text or values added; text joined with a new line |
| `$add` | in a map without order | new entries; none may exist |
| `$remove` | in a collection | drops named entries; each must exist |
| `base` | in a formula | the inherited value |

- A key that matches nothing in the base is an error, never a new item. A
  plain field directly under an item is an error with a hint.
- A plain key the base leaves empty (`states:`, `[]`, `{}`) is written in the
  patch as it is, with no `$replace`, plain, as a formula or marked.
- `$vars`, `$functions`, `$import`, `$tests`, `$schema`, `$state`, `$actions` and
  `$invariants` merge entry by entry;
  `required` and `optional` lists are added; `$dsl` replaces.
- **Merged form**: `document.merged()` gives one file with the base applied;
  where a formula reads `base`, the replaced entry is kept under `$base`.
  Reading a merged file puts each `$base` back.
- **Templates**: `$extends: scripted-yaml/state-machine` (also `navigation-ui`,
  `forms`) names a bundled template. The crate embeds the template files of
  scripted-yaml (commit `2443af4`) byte for byte (`include_str!`). The prefix stays
  `scripted-yaml/`, so files keep working in both libraries. The comment at the
  top of each template lists the rules the file and the application follow.

### 4.12 YAML

- YAML 1.2, core schema: `yes`, `no`, `on`, `off` are text.
- Duplicate keys are an error. A key that is not a scalar is an error.
- Anchors and aliases work; an alias to no anchor is an error. Merge keys
  (`<<`) are not supported: an error.
- A tag (`!x`) anywhere is an error (2.3).
- Every node keeps its file, line and column for problems.
- One document per file; `---` front matter followed by Markdown is not YAML
  (1, not goals).

### 4.13 `$state`, `$actions`, `$invariants`: a formal spec [3.9]

A file may describe how something changes: the fields of a state, the actions
that change it, and the rules that must hold in every state an action reaches.

```yaml
$state:
  status: { default: pending, values: [pending, paid, refunded] }
  settlements: { type: integer, default: 0, min: 0, max: 3 }

$actions:
  settle:
    when!: state.status = "pending"
    set:
      status: paid
      settlements!: state.settlements + 1

$invariants:
  settled_once:
    rule: A payment is settled at most once
    holds!: state.settlements <= 1
```

- `$state` declares fields as `$vars` declares variables: `type` (`text`,
  `number`, `integer`, `boolean`, `list`), `values`, `min`, `max`, `about`.
  Each needs a `default`; together they are the start.
- In a file with `$state`, any formula reads a field as `state.NAME`, and no
  top key may be named `state`. In a file without it, `state` is a name like
  any other.
- An action has `when!` (always, when omitted) and `set`. Every formula of
  `set` reads the state before the action; a field not in `set` keeps its
  value. An invariant has `holds!` and `rule`, its text in a report. Both may
  have `about` and `source`.
- `when!` and `holds!` must give true or false; null is an error. Formulas
  here read top keys, `vars` and functions, not the keys beside them.
- An unknown key under an action, an invariant or a field is an error, with a
  hint: a misspelt guard would never be checked. `set` naming a field
  `$state` lacks, or a plain value `$state` refuses, is an error.
- `Document::test` explores the model after `$tests`: breadth first from the
  start, each state once, every invariant in each. It gives one result per
  invariant, with the shortest path to a state that breaks it, then one,
  "Every action can happen and keeps to $state", for the actions; the count is
  in states.
- More than 10 000 states stops the walk, and every result fails with "not
  checked in every state".
- `Model::tla` and `scrusted-yaml export tla` write the model as a TLA+ module
  and a TLC configuration. Whole numbers, text, booleans, `and`, `or`, `not`,
  `if`, comparisons, `between`, `in`, `+`, `-`, `*`, `vars`, keys and
  `$functions` are translated; anything else is an `ExportFailed` naming every
  refused part, never left out.

## 5. The Rust API

### 5.1 The library object

```rust
use scrusted_yaml::{ScrustedYaml, DiskFiles};

let scrusted = ScrustedYaml::builder()
    .files(DiskFiles::new("rules/"))                         // where paths are read from
    .marker("job", |source: &Value| Ok(Job::named(source.as_str()?)))
    .computed_marker("task", |value: &Value| Ok(Task::new(value.to_text())))
    .strict(true)                                            // warnings are errors
    .build()?;
```

- Markers are the only thing an application registers on the object.
  Functions come from each file (`$functions`), passed at resolve.
- `ScrustedYaml` is `Send + Sync + Clone` (an `Arc` inside).
- A checker that only validates registers markers by name:
  `.marker_names(["sh", "job"])`.

### 5.2 Files

```rust
pub trait Files: Send + Sync {
    /// The text of `path` as written in `from` (None for the first file),
    /// and the name it goes by. Ok(None): there is no such file.
    fn read(&self, path: &str, from: Option<&str>) -> io::Result<Option<Source>>;

    /// A token that changes when the file changes (mtime, hash, row version).
    fn version(&self, name: &str) -> io::Result<Option<String>>;
}

pub struct Source { pub name: String, pub text: String }
```

Provided: `DiskFiles` (a root folder; paths may not leave it), `MemoryFiles`
(a map), and `Templates` (the bundled templates, always consulted first for a
`scripted-yaml/` path). A database-backed source is the application's own
`impl Files`.

### 5.3 Validating

```rust
let problems: Vec<Problem> = scrusted.validate("rate-limits.yml");
let problems = scrusted.validate_text(text, "rate-limits.yml");

pub struct Problem {
    pub file: String,
    pub line: u32,      // 1-based; 0 when the source was data, not text
    pub column: u32,
    pub key: String,    // path of the key, as written: stages.explore.when!
    pub message: String,
    pub severity: Severity,   // Error | Warning
}
```

`Display` prints `file:line  key  message`, as scripted-yaml does.
Validation needs no values, runs no marker and evaluates no formula except
schema `rules` on items written out. The order of checks is scripted-yaml's
[7.2]: YAML; keywords; markers; formula syntax (and 3.8); names; schema;
patch targets; schema rules.

### 5.4 Loading

```rust
let document: Document = scrusted.load("rate-limits.yml")?;   // Err(LoadError::Invalid(problems))
```

Load validates, applies `$extends`, loads `.yml` imports, calls each marker
function once, and parses every formula into its tree. `Document` is
immutable, `Send + Sync`, and cheap to share (`Arc`). No formula is computed.

```rust
document.data();        // &Node: the file as a tree; formulas as Formula nodes
document.vars();        // the declared variables
document.functions();   // declared functions: name, parameters, about
document.marked();      // every marked key: path, marker, source, value cell
document.merged();      // String: the merged form (4.11)
document.test(&opts);   // Vec<TestResult>
```

### 5.5 Resolving

```rust
let value: Value = document.resolve(&vars, &opts)?;
let limits: Limits = document.resolve_as(&vars, &opts)?;      // any serde::Deserialize

pub struct ResolveOptions {
    pub functions: Functions,          // declared $functions, by name
    pub clock: Option<Clock>,          // now() and today()
    pub strict_nulls: bool,            // 3.4
    pub limits: Limits,                // 7
    pub state: Option<Map>,            // 4.13: the state formulas read; the start when None
}
```

- Variables are checked against `$vars` first: all missing required ones in
  one error, before anything is computed. Declared functions likewise.
- The result holds no formulas: every `key!` is computed, every `{{ }}`
  filled, every structure keyword applied. `$value` stays as a key beside the
  other keys of its node; `resolve_as` maps it with
  `#[serde(rename = "$value")]`.
- Keywords other than `$value` are not in the result.
- `resolve` takes `&self` and allocates per call; many threads resolve one
  document at once.

```rust
let failure: ResolveError = …;
failure.file; failure.key; failure.span; failure.message;   // where and why
```

### 5.6 Values in and out

- In: `Vars` is built from anything `Serialize`: `vars! { plan: team.plan,
  route: request.route_group() }`, or `Vars::from_serialize(&input)?`. A
  `serde` struct becomes a map; `Option::None` becomes null; enums become text
  by their serde name. Decimals, `chrono` dates and times map to FEEL values.
- Out: `Value` implements `serde::Deserializer`, so `resolve_as::<T>()` needs
  no intermediate JSON. `Value` also implements `Serialize` (for JSON
  responses and Inertia props). A `Host` value serializes through
  `HostValue::serialize`.
- `vars!` is a `macro_rules!` macro: no proc-macro crate is needed.

### 5.7 What a marker returns

```rust
pub trait HostValue: Send + Sync + Any + Debug {
    /// Called when a formula reads the marked key. At most once per resolve.
    fn read(&self) -> Result<Value, HostError>;
    fn serialize(&self) -> Option<serde_json::Value> { None }
}
```

A marker function returns `MarkerOutput::Value(Value)` (eager: the value is
known at load) or `MarkerOutput::Host(Arc<dyn HostValue>)` (lazy: kept, run
later). In a typed result, `Marked<T>` deserializes a `Host` value by
downcasting to `T`:

```rust
#[derive(Deserialize)]
struct Effect { name: String, run: Marked<Job> }
```

### 5.8 Host functions

```rust
let functions = Functions::new()
    .add("fileCount", |mask: String| -> Result<u32, HostError> { Ok(glob(&mask)?.count() as u32) })
    .add_raw("pick", |args: &[Value]| -> Result<Value, HostError> { … });
```

- Arguments convert with `FromValue` (numbers, text, bools, `Option<T>`,
  `Vec<T>`, `Value`, any `Deserialize` through `Typed<T>`); results with
  `IntoValue`. A conversion that fails is an error naming the function and the
  parameter.
- Functions are synchronous by their type. Nothing async can be passed.
- A function must be declared under `$functions` in the file. Passing one the
  file does not declare is an error (the file names every function it calls).

### 5.9 Tests and the model

```rust
let results: Vec<TestResult> = document.test(&opts);  // about, failures, cases, unit
let model: Model = document.model(&vars, &opts)?;    // a file with $state (4.13)

model.start() -> Map
model.actions() -> Vec<String>
model.invariants() -> Vec<String>
model.can(&state, "settle") -> Result<bool, ResolveError>
model.next(&state, "settle") -> Result<Map, ResolveError>
model.broken(&state) -> Result<Vec<String>, ResolveError>   // the invariants it breaks
model.explore(None) -> Exploration       // states, counterexamples, errors, never, paths, complete
model.tla(None) -> Result<TlaSpec, ExportFailed>             // name, module, config
```

- `TestResult::unit` is `CaseUnit::Cases` for `$tests` and `CaseUnit::States` for
  the results of the model.
- `Model` is `Clone + Send + Sync`; it holds the document, the variables and the
  options, and every call takes `&self`.
- `next` of an action `can` refuses is an error (`Cannot refund in {…}`); a state
  that does not fit `$state` (a missing or extra field, a value it refuses) is
  an error of `can`, `next` and `broken`.
- `explore(limit)` walks breadth first, up to `limit` states (`model::LIMIT`,
  10 000, when `None`). `paths` holds every action tried in every state reached,
  as a `Path` from the start: following each on the application covers the
  model. `Counterexample::path` is the shortest way to a state that breaks an
  invariant.

## 6. Live reload

### 6.1 What the application writes

```rust
pub static SCRUSTED: LazyLock<Live> = LazyLock::new(|| {
    ScrustedYaml::builder()
        .files(DiskFiles::new("rules/"))
        .marker("job", |source| Ok(Job::named(source.as_str()?)))
        .strict(true)
        .run_tests(true)
        .shape::<Limits>("rate-limits.yml")
        .build()
        .and_then(|library| library.live())     // loads every file under the root, then watches
        .expect("rules/ does not load")         // at boot, a bad file stops the app
});

// on each request
let limits: Limits = SCRUSTED.resolve_as("rate-limits.yml", &vars! { plan, route }, &opts)?;
```

### 6.2 The gates

A change goes live only after all of these pass, in order:

1. **Read**: the `Files` source gives the new text.
2. **Parse**: YAML and every formula.
3. **Validate**: section 5.3; with `strict`, a warning fails too.
4. **Dependents**: every file that `$extends`, `$import`s or `$dsl`s the
   changed file is loaded again against it and must pass gates 2–6 too.
5. **Tests**: each `$tests` entry of every file in the set, and every
   invariant of its formal spec (4.13), when `run_tests`: what `Document::test`
   gives.
6. **Shape**: for each file registered with `.shape::<T>()`:
   - every field of `T` that is not `Option` and not `#[serde(default)]` is a
     key of the file (static: no values needed; known from `T`'s serde field
     list via the `serde-reflection` crate);
   - each `$tests` result of the file deserializes into `T`;
   - each sample registered with `.sample("rate-limits.yml", vars)` resolves
     and deserializes into `T`.
7. **Swap**: the new set of documents is published with one atomic pointer
   write (`arc-swap`).

If any gate fails, nothing is published, the previous version keeps serving,
and the problems are reported (6.4).

### 6.3 Snapshots

All live documents form one **snapshot** with a generation number. A request
that resolves several files sees one generation:

```rust
let rules = SCRUSTED.snapshot();                   // Arc<Snapshot>: one atomic load
let limits: Limits = rules.resolve_as("rate-limits.yml", &vars, &opts)?;
let attempts: Attempts = rules.resolve_as("attempts.yml", &vars2, &opts)?;
```

A request that started on generation 6 finishes on 6, also when 7 is
published meanwhile. Old snapshots are freed when the last request holding
one ends.

### 6.4 Watching and reporting

- `DiskFiles` watches its root with `notify`, debounced (150 ms by default),
  so an editor's save-in-two-writes is one change.
- Other sources poll: `.poll(Duration::from_secs(5))` calls `Files::version`
  for every known file. A database source returns a row version; with several
  servers, each server polls and runs the gates itself.
- `Live::on_reload(|event| …)` receives `Reloaded { generation, files }` or
  `Refused { files, problems }`. Default: `tracing` events at info and error.
- `Live::status()` gives, per file: the live version, when it went live, and
  the last refused change with its problems. An admin page shows it.
- `Live::rollback(path)` publishes the previous good version of a file again,
  through the gates.
- `Live::reload_now()` re-reads everything (for a deploy hook).

### 6.5 What reload cannot change

| Change | Live | Why |
|---|---|---|
| a number, threshold, text, condition, guard | yes | values and formulas are data |
| an item added to a table, list or menu | yes | when Rust reads it through a field it already has |
| a transition between states the Rust enum knows | yes | the shape gate refuses an unknown state |
| a new field Rust must read | no: deploy | the struct changes |
| a new marker or host function | no: deploy | the file can only call what the app passes |
| decisions of a workflow run in flight | keeps the old | the application records each decision (12.3) |

## 7. Limits

Files are edited live, so evaluation is bounded. Exceeding a limit is an
error at resolve that names the file and key.

| Limit | Default |
|---|---|
| evaluation steps per resolve | 1 000 000 |
| depth of nested calls and expressions | 128 |
| items in one list built by a formula | 100 000 |
| length of one text built by a formula | 1 MiB |
| time per resolve (checked every 1 024 steps) | 50 ms |

`ResolveOptions::limits` changes them. `Limits::none()` is for tests.

## 8. Performance targets

Measured with `criterion` on the conformance files, release build, one core:

| Operation | Target |
|---|---|
| `snapshot()` | < 50 ns |
| resolve of `rate-limits.yml` (case 1 of the proposal page) | < 5 µs |
| resolve of the `forms` template with 6 fields | < 100 µs |
| load and validate of a 300-line file | < 2 ms |

A formula is parsed once per document version. Resolve allocates only for
values it computes; values written as data are shared.

## 9. Command line

A binary `scrusted-yaml`, in its own crate:

```
scrusted-yaml validate <file>...     problems, exit 1 on an error
scrusted-yaml test <file>...         pass / FAIL per $tests entry
scrusted-yaml resolve <file> --vars vars.yml [--json]
scrusted-yaml merged <file>          the merged form (4.11)
scrusted-yaml types <file>           Rust structs from $schema (phase 3)
scrusted-yaml export tla <file> [--out name.tla] [--var NAME=value]... [--vars file]
```

- `test` prints one line per test, with ` (N cases)` for a property that tried
  more than one, then one line per invariant and one for the actions, with
  ` (N states)`. The failures follow, indented.
- `export tla` prints the module, then the configuration after the line
  `Save the module as N.tla, and this as N.cfg beside it, for TLC:`. With
  `--out dir/name.tla` it writes `name.tla` and `name.cfg`, creating missing
  folders, and prints `wrote    …` for each. `--out` must name a `.tla` file whose
  name is a TLA+ name: TLA+ names the module by its file. A wrong format,
  a missing or second file, or a wrong `--out` is a usage error (exit 2); a file
  without `$state` or a model that cannot be written is exit 1, and nothing is
  written.

Output and exit codes follow scripted-yaml's CLI, so editors and CI read both.

## 10. Crates

| Crate | Holds | Depends on |
|---|---|---|
| `scrusted-feel` | lexer, parser, references, evaluator, built-ins, `Value` | `logos`, `rust_decimal`, `chrono`, `indexmap`, `regex`, `heck` (case), `deunicode` (slug) |
| `scrusted-yaml` | reader, document model, validation, schema, patches, templates, resolve, serde | `scrusted-feel`, `saphyr-parser`, `serde`, `serde-reflection` |
| `scrusted-yaml` feature `live` | watching, snapshots, gates | `notify`, `notify-debouncer-full`, `arc-swap`, `tracing` |
| `scrusted-yaml-cli` | the binary | `clap` |

- `scrusted-feel` is usable on its own: a FEEL evaluator for Rust.
- The YAML reader builds its own tree from `saphyr-parser` events, which carry
  a position per event. That gives duplicate-key detection, tag refusal and
  positions without depending on a loader's choices.
- `heck` and `deunicode` are starting points for the one-word text functions;
  wherever they differ from `change-case` and `slugify`, the conformance cases
  decide and the function is adjusted.
- MSRV: the Rust version of the last two stable releases at the time of the
  first release. `#![forbid(unsafe_code)]` in both library crates.

### 10.1 What is taken from dsntk

dsntk is MIT OR Apache-2.0. Code adapted from it keeps its copyright line in a
header comment of the file, and `NOTICE` names it.

| dsntk part | Taken | How |
|---|---|---|
| parser | no | it decides by the names in scope (3.1); `scrusted-feel` writes its own |
| evaluator core | no | its value type, scope and null-with-message model differ |
| built-in functions (`dsntk-feel-evaluator/src/bifs`) | as a reference | each function is written for `scrusted-feel`'s `Value`, with dsntk open beside it; the conformance suite decides where `feelin` and dsntk disagree |
| dates, times, durations (`dsntk-feel-temporal`) | adapted | parsing, offsets, zones and arithmetic, with `FeelNumber` replaced by `rust_decimal` |
| evaluator tests | as cases | their FEEL expressions are run through `feelin` to make conformance cases (`conformance/feel/dsntk/`) |
| parser tests | expressions only | the inputs, as parse cases |

## 11. Conformance

One suite, shared by both libraries, generated from scripted-yaml and kept
under `conformance/`. scripted-yaml 0.3.0 (commit `2443af4`) is fetched into
`.scripted-yaml/` by `tools/fetch-reference.sh`: the generator scripts run it with
`bun` to record its answers. Paths in the tables below are relative to it.

| Folder | Source | What a case holds |
|---|---|---|
| `feel/` | `docs/examples/*.yml`, `docs/functions.md` | a formula, data, and `result`, `error` or `warns` |
| `files/` | `examples/`, `templates/`, test fixtures | a file and its siblings, vars, and the full expected result as JSON |
| `problems/` | invalid fixtures | a file, and expected problems: file, line, key, severity |
| `differs/` | section 2.3 | cases where Scrusted-yaml deliberately differs, with both answers |

```yaml
# conformance/files/discounts-vip.yml
file: examples/discounts.yml
vars:
  customer:
    orders: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    tags: []
  cart:
    subtotal: 120
expect:
  is_vip: true
  to_pay: 114
```

- Problems are compared by file, line, key and severity, not by message text.
- A case marked `float: true` depends on binary rounding and is skipped here.
  One is known: `round half down(2.345, 2)` is `2.35` in `docs/functions.md`
  (a `feelin` float artefact) and `2.34` with decimals.
- Dates, times, durations and ranges are also checked against `dsntk` in
  property tests: the same formula through both, and a difference is a bug in
  one of them.
- A script in scripted-yaml regenerates `files/` expectations from the TS
  library; a change to them is reviewed like a change to the language.

## 12. Integration with a web framework

The library knows no framework. These are the shapes the Laravel-for-Rust
integration takes (from the proposal page); the same shapes fit axum or
actix.

### 12.1 Rate limits

```rust
#[middleware]
async fn api_limits(request: Request, next: Next) -> Response {
    let team = request.team();
    let limits: Limits = SCRUSTED.resolve_as("rate-limits.yml", &vars! {
        plan: team.plan,
        route: request.route_group(),
    }, &ResolveOptions::default())?;

    let mut throttle = Throttle::per_minute(limits.per_minute)
        .bucket(&limits.bucket)
        .by(format!("team:{}", team.id));
    if let Some(day) = limits.per_day {
        throttle = throttle.and(Limit::per_day(day));
    }
    throttle.handle(request, next).await
}
```

### 12.2 Authorization

Policy files use `strict_nulls` and deny anything that is not `true`:

```rust
fn decide(ability: &str, user: &User, post: &Post) -> Access {
    let opts = ResolveOptions { strict_nulls: true, ..Default::default() };
    match SCRUSTED.resolve_as::<Policy>("policies/posts.yml", &vars! { user, post }, &opts) {
        Ok(policy) => match policy.abilities.get(ability) {
            Some(Ability { allowed: true, .. }) => Access::allow(),
            Some(denied) => Access::deny(&denied.message),
            None => Access::deny("No rule for this action."),
        },
        Err(_) => Access::deny("Permission rules are unavailable."),
    }
}
```

### 12.3 Workflows

A durable workflow replays its handler and must make the same decisions. The
application resolves the rule file inside a recorded step, so a replay reads
the recorded decision, not the live file:

```rust
let plan: Onboarding = run.step("decide", self.decide(None)).await?;
```

## 13. Milestones

| # | Milestone | Done when | Estimate |
|---|---|---|---|
| 0 | Conformance export | `conformance/` generated in scripted-yaml, with dsntk's test expressions (10.1) | 4 days |
| 1 | `scrusted-feel` core | grammar, references, evaluator, text/number/list/map/logic built-ins; `feel/` cases pass except dates | 3–4 weeks |
| 2 | Dates, times, durations, ranges | all `feel/` cases pass; temporal adapted from dsntk (10.1) | about 1 week |
| 3 | Reader and document | YAML with positions, markers, names, `$value`, `$vars`, `$functions`, `.yml` imports, `$tests`; validation steps 1–5 | 2–3 weeks |
| 4 | Structure, schema, patches | `$if`/`$each`/`$when`, `$schema`/`$dsl`, `$extends`, merged form, templates; all `files/` and `problems/` cases pass | 2–3 weeks |
| 5 | Rust API | serde in and out, `Marked<T>`, host functions, limits | 1–2 weeks |
| 6 | Live reload | gates, snapshots, watching, polling, status, rollback; a soak test with saves under load | 1–2 weeks |
| 7 | CLI, benchmarks, docs | section 8 targets met; crates published | 1 week |
| 8 | Types from `$schema` (later) | `scrusted-yaml types` emits structs | 1 week |

One experienced Rust developer: about 11–15 weeks to milestone 7.

## 14. Open questions

1. **Numbers.** Decimal here, doubles in scripted-yaml (2.3). Should
   scripted-yaml move to decimals too (`feelin` would need a change), or
   should Scrusted-yaml offer an `f64` mode for exact parity?
2. **Refusals.** Section 3.8 refuses forms scripted-yaml accepts. Should
   scripted-yaml report them as well, so a file that passes one validator
   passes the other? The dsntk spike confirms the intended answer in four of
   them (`x in [..] and y`, `x in [..] or y`, `[not(on_sale)]`, a host function
   alone as a filter): `feelin` is wrong there, not the formula.
3. **Laziness.** Should scripted-yaml document that a reference in a branch
   not taken may not be computed, so the two libraries agree on when an error
   in such a branch surfaces?
4. **Function values in results.** A key whose formula gives a function: is it
   left out of the result, or kept as `Value::Function`? scripted-yaml's
   behaviour is to be checked and written into the conformance suite.
5. **The `with:` names** of a schema [5] are not built in scripted-yaml; not
   built here until they are.
6. **Template prefix.** Keep `scripted-yaml/` only, or also accept
   `scrusted-yaml/`? Keeping one prefix keeps files portable.

## Implementation notes

Where this document is silent, the implementation does what scripted-yaml does (its `src/`);
where it looked wrong, the closest reading was taken. Each choice is listed here.

**Conformance (11).**

- The suite is JSON, not YAML: `conformance/README.md` gives the format ("tagged JSON": dates,
  times, durations and ranges as `{"$type": …}`). JSON is YAML too, and both libraries read it
  without a YAML library of their own.
- Problems are compared by file, line, key and severity, as 11 says. Messages follow
  scripted-yaml's wording where one exists, but name the formula where 3.8 writes `x`.
- dsntk's evaluator tests are cases too (`feel/dsntk.json`, 3 300 expressions run through
  `feelin`). A case passes when Scrusted-yaml agrees with `feelin` or with dsntk. 460 are outside
  the subset of section 3 (names with spaces, IANA zone names, the eight range functions of 3.6,
  `range("…")`, unary tests alone, numbers beyond 28 digits, XML Schema regular expressions); they
  are listed with the reason in `crates/scrusted-feel/tests/dsntk-outside.txt`. dsntk itself is
  not run as a property-test oracle: it is not a dependency (3.1), and its answers are in the suite.
- Besides 2.3 and 3.8, `differs/` holds the cases of 3.4 where scripted-yaml reports a warning of
  `feelin` that 3.4 calls "null, not reported": a missing map key (`{a: 1}.b`, `cart.items.length`,
  `vars.cart.subtotl`).

**Formulas (3).**

- A name may hold Unicode letters (`ціна`), as in scripted-yaml; 3.2 says ASCII. A name never holds
  a space, as 3.2 says.
- `and` and `or` read both sides, as FEEL defines them and `feelin` does. Only `if` is lazy (2.3),
  and `for`, `some`, `every` stop where their result is known.
- `if` takes any value but `false` and `null` as true, as `feelin` does (3.4 only fixes null).
- A field of text, a number or a boolean (`"abc".length`) is an error at resolve, as scripted-yaml
  reports it; a field of null or of a map without the key is null (3.4).
- Iterating over a value that is not a list or a range gives null, as `feelin` does.
- Text with `{{ }}` renders a list or a map as JSON and a date, time or duration as its text in
  double quotes, as `feelers` does (`JSON.stringify`).
- Built-ins follow `feelin` where 3.6 is silent: a call with more arguments than the function takes
  is null; `append(list)` alone adds a null; `list contains` and `index of` compare lists and maps by
  value (`feelin` by identity); `median` sorts as numbers (`feelin` sorts as text); `sort` is a
  stable merge sort with the comparison `feelin` uses.
- Durations multiply and divide by numbers (`P10D / 2`), as the FEEL standard and dsntk do.
- The parameter names of the FEEL standard are accepted besides `feelin`'s for `before`, `after`,
  `includes`, `sublist` and `list contains` (`before(point1: 1, point2: 2)`).
- `a ? b : c` is refused at the `?` (lexer); its message is 3.8's.
- `plural` takes English plurals from the `pluralizer` crate, a port of the `pluralize` package that
  scripted-yaml uses. It follows a newer revision of its rules, so a few rare words differ
  (`canvas`, `species`, mixed-case words); a third argument gives the plural form of any word.
- `fixed` and `grouped` round half away from zero on decimals; scripted-yaml rounds binary floats
  (JavaScript's `toFixed` and `Intl.NumberFormat`), so a number that has no exact binary form can
  round otherwise there (2.3).
- `relative` reads a date and time without an offset in the offset of the other side, else as
  local time. It gives "now" under 45 seconds, then minutes, hours under 22, days under 26, months
  under 320 days, then years, with the words of `Intl.RelativeTimeFormat` (`numeric: "auto"`).

**Files (4).**

- The schema's problems are placed on the map's own line (its first key), as scripted-yaml places
  them; problems of a formula are placed on the key that holds it.
- A marked value read by a formula: a number 1 or 0 reads as true or false, as its text "1" and
  "0" do in scripted-yaml (`toString()`); any other number reads as its text.
- A computed marker's function gets, at load, the value as written; scripted-yaml passes its
  `Text` and `Formula` objects, which have no counterpart in Rust. At resolve it gets the computed
  value, as in scripted-yaml.
- "Did you mean" (4.3) suggests a name at Damerau-Levenshtein distance up to a third of its length,
  at least 1 and at most 2, as scripted-yaml's limit, capped by 4.3.
- A rule of a schema that calls a one-word text function hands the function in place of a field of
  the same name, as scripted-yaml hands it to `feelin` (the clash is a validation error anyway).

**API (5, 6).**

- `Document::resolve` takes `&Vars` or `&Map`; `vars!` builds `Vars`. Values go in through a serde
  `Serializer` of this crate: `rust_decimal` and `chrono` values arrive as the text their own
  `Serialize` gives (a `Decimal` as text, a date as `"2026-11-25"`). Use `Value::from` or
  `#[serde(with = "rust_decimal::serde::float")]` for numbers.
- A host function passed to `resolve` that the file does not declare is an error (5.8).
- The shape gate (6.2) reads the fields of `T` with `serde-reflection`; a field is required when `T`
  does not deserialize without it, which also covers `#[serde(default)]`. A type that cannot be
  traced (one whose `Deserialize` uses `deserialize_any`, such as `Decimal`) skips the static check;
  the `$tests` and samples of the gate still apply.
- A live set is every `.yml` and `.yaml` file `Files::list` gives. Every change loads the whole set
  again (gate 4 for every dependent, without a dependency graph). A rollback pins the file's
  previous good text until the file changes in the source.
- `scrusted-yaml types` writes untyped fields as `scrusted_yaml::Value` (a `key!` field computes any
  value), `x*` fields as `Many<T>` (a list or a map by name) and `x+` fields as `OneOrMany<T>`.
- The crates are not published to crates.io from this repository yet (milestone 7).

**Properties and formal specs (4.5, 4.8, 4.13, 5.9).** Ported from scripted-yaml commits
`2f2bbb2` and `efb5e1f`.

- The counterexample line of a failed property is written as the `yaml` package writes flow YAML
  with no line width: text is quoted only where it would not read back as the same text, in single
  quotes when it holds `"` and no `'`, else in double quotes. Text with a new line is written in
  double quotes with `\n`; scripted-yaml folds it over several lines.
- A state, in a message (`state: {…}`, `Cannot refund in {…}`), is JSON with the fields in the
  order of `$state`, as `JSON.stringify` writes it.
- A JavaScript `===` is the equality where scripted-yaml uses one: a value of `values`, and the
  default of each variable when cases are ordered, compare by kind and value, and null equals null.
- A call of a function the application passes per resolve cannot be written as TLA+: the message
  says `the function "x" is Rust`, where scripted-yaml says `is JavaScript`.
- The TLA+ module keeps scripted-yaml's header line (`\* Written by scripted-yaml from …`), so both
  libraries write the same bytes for the same file.
- `Exploration::paths` holds `Path`s, which share their beginnings, so a walk of 10 000 states
  keeps each path once; scripted-yaml keeps arrays. `Path` compares with a slice of names and
  prints as `settle -> settle`.
- The model computes each state once for its guard, its `set` and every invariant: one resolution
  per state, where scripted-yaml computes per formula. The results are the same.
- `export`'s usage errors are printed as the other commands of this CLI print theirs (`error: …`,
  the usage line of `export`, exit 2), not with the whole usage of every command.
