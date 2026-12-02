# Scrusted-yaml

Business rules in YAML files, computed in Rust, changed while the server runs.

Scrusted-yaml validates, loads and resolves **scripted-yaml** files: YAML where a
key ending in `!` holds a formula, text holds `{{ }}`, and a few `$` keywords
declare inputs, conditions, tests and schemas. The same files run in the
TypeScript library [scripted-yaml](https://github.com/DavertMik/scripted-yaml).

```yaml
# rate-limits.yml
$vars:
  plan: { default: free, about: The plan of the team. }

per_minute!: if vars.plan = "pro" then 600 else 60
per_day!: if vars.plan = "free" then 1000 else null
bucket: api-{{ vars.plan }}

$tests:
  - about: A pro team gets ten times more
    vars:
      plan: pro
    expect:
      per_minute: 600
```

```rust
use scrusted_yaml::{MemoryFiles, ResolveOptions, ScrustedYaml, vars};

#[derive(serde::Deserialize)]
struct Limits {
    per_minute: u32,
    per_day: Option<u32>,
    bucket: String,
}

let rules = MemoryFiles::from_pairs([(
    "rate-limits.yml",
    "$vars:\n  plan: { default: free }\nper_minute!: if vars.plan = \"pro\" then 600 else 60\nper_day!: if vars.plan = \"free\" then 1000 else null\nbucket: api-{{ vars.plan }}\n",
)]);
let scrusted = ScrustedYaml::builder().files(rules).build()?;
let document = scrusted.load("rate-limits.yml")?;

let limits: Limits = document.resolve_as(&vars! { plan: "pro" }, &ResolveOptions::default())?;
assert_eq!((limits.per_minute, limits.per_day, limits.bucket.as_str()), (600, None, "api-pro"));
# Ok::<(), Box<dyn std::error::Error>>(())
```

In an application, read the files from a folder with `DiskFiles::new("rules/")`.

- **Same files as scripted-yaml.** One conformance suite, generated from
  scripted-yaml, checks that both give the same results (see [`conformance/`](conformance)).
- **Safe to edit live.** The parser refuses the formula mistakes that silently
  give a wrong answer, evaluation has limits, and a change goes live only after
  it validates and its tests pass.
- **Fast and shareable.** Formulas are parsed once. Resolving is synchronous,
  `Send + Sync`, and takes microseconds, so it runs inside a request handler.

## Install

```toml
[dependencies]
scrusted-yaml = "0.1"                                  # validate, load, resolve
# scrusted-yaml = { version = "0.1", features = ["live"] }   # and reload while running
```

The command line:

```bash
cargo install scrusted-yaml-cli
```

The FEEL evaluator alone is the crate `scrusted-feel`.

## The file language

| You write | It means |
|---|---|
| `key: value` | data; only `{{ formula }}` inside text is computed |
| `key!: formula` | the value is one formula |
| `key!name: value` | the value goes to the application's marker function `name` |
| `$keyword:` | a word of the language: `$vars`, `$value`, `$if!`, `$schema`, … |

### Formulas

Formulas are [FEEL](https://www.omg.org/dmn/), the expression language of DMN.

```text
vars.method = "GET"                          equals is ONE =; text in double quotes
a and b     a or b     not(a)                not is a function
vars.NAME != null                            "is set": an unset variable is null
if a then b else c                           else is required
x in ["a", "b"]      day between 1 and 5     one of; within
cart.items[price > 10].name                  pick items; a bare name is a field of the item
count(list)  sum(list)  list[1]  list[-1]    lists count from 1
for item in list return item.price * 2       one result per item
some item in list satisfies item.price > 5   also: every
{ base: 10, total: base * 2 }.total          named steps
```

A key is computed only when something reads it, once per resolve, and the order
of keys means nothing. A path names a key of the file: `discount.loyalty`, or an
item of a list by its `id`: `stages.explore.when`.

The built-in functions are FEEL's (`string join`, `starts with`, `substring`,
`round half up`, `date and time`, …) and ten one-word text functions:
`trim`, `lowercase`, `uppercase`, `capitalize`, `slug`, `snakecase`,
`kebabcase`, `camelcase`, `pascalcase`, `titlecase`.

The validator refuses forms that would silently give a wrong answer, and says
how to write them:

| Written | Message |
|---|---|
| `a == b` | equals is one `=` |
| `not x` | `not` is a function: write `not(x)` |
| `x in [1, 2] and y` | put the `in` test in brackets: `(x in [..]) and y` |
| `a && b`, `!a` | write `and`, `or`, `not(a)` |
| `c ? a : b` | write `if c then a else b` |
| `'text'` | text is in double quotes |
| `if a then b` | `if` needs an `else` |
| `list[0]` | positions start at 1 |
| `list[not(x)]` | compare it: `[not(x) = true]` |

### Keywords

```yaml
$vars:                                    # the inputs; required unless optional or a default
  cart: { about: The order. }
  coupon: { optional: true, type: text }
  TOKEN: { optional: true, secret: true } # kept out of error messages
  '/[A-Z_]+/': { optional: true }         # any upper-case name

$functions:
  inCart(wanted)!: vars.cart.items[category = wanted]   # defined in the file
  fileCount(mask):                                 # passed by the application
    about: How many files match the mask.

$import:
  ./settings.yml: settings                # another file's data, as settings.currency

discount:
  loyalty!: if count(vars.cart.orders) >= 10 then vars.cart.subtotal * 0.05 else 0
  volume!: if vars.cart.subtotal >= 200 then 15 else 0
  $value!: max(loyalty, volume)           # reading `discount` gives this
  note: The bigger of the two applies.

shipping:
  - name: Standard
    price: 4.90
  - name: Express
    price: 12.90
    $if!: vars.cart.subtotal > 50         # the item exists only when true ($unless! too)
  - $each!: settings.warehouses           # one item per value
    $as: warehouse
    name: Pickup in {{ warehouse.city }}

checkout:
  methods: [card]
  $when:                                  # every matching case applies; $else when none did
    - $if!: vars.cart.subtotal > 1000
      methods: [card, bank_transfer]

$tests:                                   # run by `scrusted-yaml test` and before a reload
  - about: A big cart gets the volume discount
    vars:
      cart: { subtotal: 250, orders: [] }
    expect:
      discount: 15
      count(checkout.methods): 1
```

`$schema` (or a shared `$dsl: ./kind.dsl.yml`) says which keys a file has:

```yaml
$schema:
  required: [stages*:Stage]               # many: a list, or a map by name
  optional: [summary]
  Stage:
    key: id                               # the field that names an item
    required: [id, title]
    optional: [run, task, continueOn:Continue, files+]   # files+: one or a list
    rules:
      - valid!: (task != null) != (run != null)
        message: a stage has either task or run
  Continue: [fail, gate]                  # a set of allowed words
```

`$extends` makes a file a patch of another one, or of a bundled template
(`scripted-yaml/state-machine`, `scripted-yaml/navigation-ui`, `scripted-yaml/forms`):

```yaml
$extends: ./web-testing.yml

stages:
  $before:                                # new items at the start ($after: at the end)
    lint:
      title: Lint
  explore:
    $replace:                             # overwrite fields of one item
      when!: base and vars.CI != null     # `base` is the value it replaces
  $remove: [results]
```

The full reference is [SPEC.md](SPEC.md), section 4.

## The Rust API

### Libraries, files and markers

```rust
use scrusted_yaml::{MarkerOutput, MemoryFiles, ScrustedYaml, Value};

let scrusted = ScrustedYaml::builder()
    .files(MemoryFiles::from_pairs([("jobs.yml", "deploy!sh: ./deploy.sh\nready!: deploy\n")]))
    // `key!sh:` hands its value to this function; what it returns becomes the value
    .marker("sh", |source: &Value| Ok(MarkerOutput::Value(Value::Bool(source.to_text().ends_with(".sh")))))
    .strict(true) // warnings are errors
    .build()?;

assert!(scrusted.validate("jobs.yml").is_empty());
# Ok::<(), Box<dyn std::error::Error>>(())
```

- `DiskFiles::new("rules/")` reads a folder (paths cannot leave it), `MemoryFiles`
  holds texts, and any `impl Files` (a database, an object store) works too.
- A marker function may return a `MarkerOutput::Host(Arc<dyn HostValue>)`
  instead: the value is kept as it is, and `HostValue::read` runs only when a
  formula reads the key. In a typed result, a `Marked<T>` field gets it back.
- `.computed_marker(name, f)` computes `{{ }}` and formulas inside the value
  first. `.marker_names([...])` registers names only, for a validator.

### Validating

```rust
# use scrusted_yaml::ScrustedYaml;
let scrusted = ScrustedYaml::builder().build()?;
let problems = scrusted.validate_text("total!: price * qty\nprice: 4\n", "cart.yml");
assert_eq!(problems[0].to_string(), "cart.yml:1  total!  unknown name \"qty\"; for text, remove the \"!\"");
# Ok::<(), Box<dyn std::error::Error>>(())
```

Each `Problem` has `file`, `line`, `column`, `key`, `message` and `severity`.
Validation runs no marker and computes no formula.

### Resolving

```rust
use scrusted_yaml::{Functions, HostError, ResolveOptions, ScrustedYaml, Vars, vars};

let scrusted = ScrustedYaml::builder().build()?;
let document = scrusted.load_text(
    "$vars:\n  user: {}\n$functions:\n  greeting(name):\nhello!: greeting(vars.user.name)\n",
    "hello.yml",
)?;

let options = ResolveOptions::default()
    .functions(Functions::new().add("greeting", |name: String| -> Result<String, HostError> { Ok(format!("Hi, {name}")) }));

// variables from vars! or from any Serialize
#[derive(serde::Serialize)]
struct User { name: String }
let vars = Vars::from_serialize(&serde_json::json!({ "user": User { name: "Ada".into() } }))?;

let value = document.resolve(&vars, &options)?;
assert_eq!(value.as_map().unwrap()["hello"].as_str(), Some("Hi, Ada"));

// all missing variables are reported at once, before anything is computed
let error = document.resolve(&vars! {}, &options).unwrap_err();
assert!(error.message().contains("missing required variable"));
# Ok::<(), Box<dyn std::error::Error>>(())
```

- `resolve` gives a `Value`; `resolve_as::<T>` gives any `serde::Deserialize`
  type. A node with `$value` keeps it under the key `$value`: map it with
  `#[serde(rename = "$value")]`.
- `ResolveOptions` also holds `strict_nulls` (every silent null is an error, for
  authorization files), `clock` (what `now()` and `today()` read) and `limits`
  (steps, depth, sizes and time per resolve; `Limits::none()` for tests).
- A failure (`ResolveError`) names the file, the key and why.
- `document.test(&options)` runs the file's `$tests`; `document.merged_text()`
  gives a patch with its base applied, as one file.
- Documents are immutable, cheap to clone, and many threads resolve one at once.

Numbers are decimals: `0.1 + 0.2 = 0.3` is true.

### Live reload

With the feature `live`, a set of files is reloaded while the application runs.
A change goes live only after it is read, parsed and validated, the files that
depend on it load again, the `$tests` pass and the results fit their Rust types;
then it is published in one atomic swap. A broken change is refused and the
previous version keeps serving.

```rust,ignore
use std::sync::LazyLock;
use scrusted_yaml::{DiskFiles, ResolveOptions, ScrustedYaml, live::Live, vars};

pub static RULES: LazyLock<Live> = LazyLock::new(|| {
    ScrustedYaml::builder()
        .files(DiskFiles::new("rules/"))
        .strict(true)
        .run_tests(true)
        .shape::<Limits>("rate-limits.yml")      // the file must give a Limits
        .build()
        .and_then(|library| library.live())     // loads every file, then watches the folder
        .expect("rules/ does not load")
});

// on each request
let limits: Limits = RULES.resolve_as("rate-limits.yml", &vars! { plan: team.plan }, &ResolveOptions::default())?;
```

- `RULES.snapshot()` gives one generation for a request that reads several files.
- `on_reload(|event| …)` receives `Reloaded` and `Refused`; without a listener
  they go to `tracing`.
- `status()` lists each file's live version and its last refused change;
  `rollback(file)` publishes the previous good version; `reload_now()` re-reads
  everything (for a deploy hook).
- A folder on disk is watched (debounced, 150 ms by default); another source is
  polled with `.poll(Duration::from_secs(5))`.

## The command line

```bash
scrusted-yaml validate rules/*.yml --markers sh      # problems; exit code 1 on an error
scrusted-yaml test rules/*.yml                       # pass / FAIL per $tests entry
scrusted-yaml resolve rules/rate-limits.yml --vars vars.yml --json
scrusted-yaml resolve rules/rate-limits.yml --var plan=pro
scrusted-yaml merged rules/smoke.yml                 # a patch with its base applied
scrusted-yaml types rules/pipeline.yml > src/pipeline.rs   # Rust structs from $schema
scrusted-yaml templates                              # the bundled templates
```

`--markers` names the markers the files use; `--computed` the computed ones;
`--strict` makes warnings errors. The output and exit codes are scripted-yaml's,
so editors and CI read both.

## Differences from scripted-yaml

A file both libraries accept gives the same result in both, except:

- Numbers are decimals, not binary doubles.
- The forms in the table under "Formulas" are refused at validation.
- A formula computes only the `if` branch it takes.
- A missing map key gives null without an error (`strict_nulls` makes it one).
- A YAML tag (`ok!: !x`) is an error, not dropped.
- `$import` takes `.yml` and `.yaml` files only. A function comes from
  `$functions`, passed by the application; a Markdown file is read by the
  application and passed as a variable.
- Evaluation has limits.

Each case is in [`conformance/differs/`](conformance/differs) with both answers;
[SPEC.md](SPEC.md) section 2.3 and its "Implementation notes" explain why.

## Contributing

```bash
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --check
```

[SPEC.md](SPEC.md) is the specification and [CLAUDE.md](CLAUDE.md) the working
rules. The conformance suite is regenerated from scripted-yaml with `bun`:
`sh tools/fetch-reference.sh`, then `bun tools/conformance/generate.ts`
(see [`conformance/README.md`](conformance/README.md)).

License: MIT.
