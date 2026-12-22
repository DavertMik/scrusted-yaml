---
name: scrusted-yaml
description: Write and check scripted-yaml rule files for a Rust application that uses the scrusted-yaml crate - YAML with marked formulas (`key!:` in FEEL), `{{ }}` in text, application markers (`run!job:`) and `$` keywords ($vars, $value, $functions, $import, $if, $each, $when, $schema, $dsl, $extends, $tests with examples and properties, formal specs with $state, $actions, $invariants and export to TLA+). Use when creating, editing, reviewing or debugging such a file (rate limits, validation rules, policies, prices, state machines, menus), when reading one from Rust with `resolve_as`, when `scrusted-yaml validate`, `test` or a refused live reload reports a problem, or when adding these checks to `cargo test` or CI.
---

# scrusted-yaml

A rule file is a YAML file. Four markers say what is not plain data:

| You write | It means |
|---|---|
| `key: text` | data; in text, each `{{ formula }}` is computed |
| `key!: formula` | the value is one FEEL formula |
| `key!name: value` | the value goes, as written, to the application's marker `name` (registered in Rust with `.marker("name", …)`) |
| `$keyword:` | a word of the language, not data |

Every example below is a file in `examples/` beside this skill, checked by the crate's tests.
After writing or changing a file, **always run `scrusted-yaml validate`** (last section). On a
running server, a file that does not validate is refused and the previous version keeps serving.

```yaml
$vars:
  plan: { about: The team's plan. }
  route: { optional: true, about: The route group. }

plans:
  free:
    per_minute: 60
    per_day: 1000
  pro:
    per_minute: 600
    per_day: 50000

limit!: dig(plans, vars.plan)
per_minute!: if vars.route = "uploads" then floor(limit.per_minute / 6) else limit.per_minute
per_day!: limit.per_day
bucket: api-{{ vars.plan }}
```

- **Names are paths, spelled as in the file**: `plans.free.per_minute`, `vars.plan`. A list item is
  named by its `id` (or the `key:` its schema names): `stages.plan.when`. A bare name is looked up
  among sibling keys, then each enclosing map, then the top of the file. Keys a formula reads must
  be identifiers: `per_minute`, not `per-minute`.
- **`$vars`** declares the inputs; read them as `vars.NAME`. Required unless `optional: true` or a
  `default`. An unset optional variable is null. Values are not converted: text stays text.
  `values: [a, b]` lists the only values it takes; `type: integer` with `min` and `max` bounds a
  number. `resolve` refuses anything else, and a property (`for: all`) tries each value.
- **`$value`** makes a map a value: `discount` is the number, `discount.note` the text. In Rust the
  map comes back with the key `$value`: `#[serde(rename = "$value")]`.
- **Keys are definitions, not steps.** Order means nothing; a key is computed when first read, once
  per resolve.
- **A marked value** (`!job`) is handed to the Rust marker function at load. Do not put `{{ }}` in
  it unless the marker is registered with `.computed_marker`.
- **Numbers are decimals.** `0.1 + 0.2 = 0.3` is true; money adds up exactly.

## FEEL in ten lines

```
vars.method = "GET"                         equals is ONE =; text is in double quotes
a and b     a or b     not(a)               not is a function
vars.NAME != null                           "is set"; an unset optional variable is null
if a then b else c                          else is required; no ?: ternary
x in ["a", "b"]      day between 1 and 5    one of; within
cart.items[price > 10]                      pick items; a bare name is the item's field
cart.items.price                            one field of every item
count(list)  sum(list)  min(list)           lists count from 1: list[1], list[-1]
for item in list return item.price * 2      a loop gives one result per item
some item in list satisfies item.price > 5  yes or no over a list (also: every)
```

Text functions: `starts with(a, b)`, `string join(list, ", ")`, `string(number)`, `trim(a)`, `lowercase(a)`,
`uppercase(a)`, `capitalize(a)`, `slug(a)`, `snakecase(a)`, `kebabcase(a)`, `camelcase(a)`, `pascalcase(a)`, `titlecase(a)`. Display: `plural(n, "commit")` ("1 commit", "3 commits"; never `if n = 1 then …`), `sentence(list)` ("a, b and c"), `truncate(text, 20)`, `fixed(n, 2)` ("12.50"), `grouped(n, 2)` ("1,234.50"), `ordinal(n)` ("3rd"), `relative(date)` ("3 days ago"). Missing values: `presence(vars.URL, vars.DEPLOY_URL, "none")`, never `if x != null then x else y`; `number("12 tests")` is 12; a typed count: `positive(vars.LIMIT, 200)`. A key known at run time: `dig(events, event)`.

## Mistakes

```yaml
role: admin
ok: true
items:
  - a
  - b
price: 5
test-command: cargo test

same!: role == "admin"
allowed!: role in ["admin", "owner"] and ok
blocked!: not ok
first!: items[0]
label!: prise * 2
ready!: test-command != null
plan!: vars.PLAN != null
```

`scrusted-yaml validate mistakes.yml` prints:

```
error    mistakes.yml:9  same!  not a valid formula: equals is one `=`
error    mistakes.yml:10  allowed!  not a valid formula: put the `in` test in brackets: `(x in [..]) and y`
error    mistakes.yml:11  blocked!  not a valid formula: `not` is a function: write `not(ok)`
error    mistakes.yml:12  first!  not a valid formula: positions start at 1
error    mistakes.yml:13  label!  unknown name "prise"; did you mean "price"?
error    mistakes.yml:14  ready!  unknown name "test"; a key with a dash cannot be read by a formula: name it with an underscore
error    mistakes.yml:14  ready!  unknown name "command"; a key with a dash cannot be read by a formula: name it with an underscore
warning  mistakes.yml:15  plan!  the variable "PLAN" is not declared in $vars; it is null unless the application passes it
```

The fixed file is `examples/fixed.yml`. The validator also refuses `a && b`, `!a`, `c ? a : b`,
`'single quotes'`, `if` without `else`, and a filter that is not a comparison (`[not(on_sale)]`:
write `[on_sale = false]`). These are still wrong only when computed:

- **No truthiness.** `vars.NAME and ok` is null. Write `vars.NAME != null and ok`. `$if!` refuses null.
- **Text plus number is an error.** Write `"Total: " + string(n)`, or use `{{ }}` in text.
- **`sum` of an empty list is null.** Write `sum(append(list, 0))`.
- **A name a formula makes** (a loop variable, a parameter, an entry of `{ }`) is its own in the
  whole formula: do not also read a key of that name there.
- In YAML, a formula that starts with `"`, `[` or `{`, or holds `: ` or ` #`, goes in single quotes
  or in a block: `label!: |` and the formula on the next lines.

## Functions, conditions, tests

`examples/shop.yml`:

```yaml
$vars:
  cart: { about: "subtotal and items: category, price" }
  customer: { about: "orders and tags" }
  cities: { default: [] }

$functions:
  in_cart(wanted)!: vars.cart.items[category = wanted]
  total(items)!: sum(append(items.price, 0))

is_vip!: count(vars.customer.orders) >= 10 or "vip" in vars.customer.tags

discount:
  loyalty!: if is_vip then vars.cart.subtotal * 0.05 else 0
  books!: if count(in_cart("books")) >= 3 then total(in_cart("books")) * 0.1 else 0
  $value!: max(loyalty, books)
  note: The bigger of the two discounts applies.

to_pay!: vars.cart.subtotal - discount

shipping:
  - name: Standard
    price!: if to_pay >= 50 then 0 else 4.90
  - name: Express
    price: 12.90
    $if!: is_vip
  - name: Economy
    price: 2.50
    $unless!: is_vip
  - $each!: vars.cities
    $as: city
    name: Pickup in {{ city }}
    price: 0
    $if!: city != "Paris"

$tests:
  - about: A new customer with an empty cart
    vars:
      customer:
        orders: []
        tags: []
      cart:
        subtotal: 0
        items: []
    expect:
      discount: 0
      shipping.name:
        - Standard
        - Economy
```

- **`$functions`**: `name(parameters)!: formula`, in `snake_case`. Without the `!`, the key declares
  a function the Rust application passes per resolve, as `$vars` declares a variable:
  `file_count(mask):` with an `about:` under it. In Rust:
  `ResolveOptions::default().functions(Functions::new().add("file_count", |mask: String| …))`.
- **Text shaping is not a rule**: use a built-in (`slug(title)`), or declare the function without
  `!` and pass it from Rust. No `replace(…)` chains.
- **`$if!` / `$unless!`** keep or drop the list item or map they sit in. They must give true or false.
- **`$each!`** repeats a list item per value, named by `$as`; `$if!` beside it is checked per value.
- **`$when`** changes keys of its map: every matching case applies, in order; `$else` when none did.
- **`$tests`**: `vars` in, `expect` out, as paths. Write one per branch of the rule. Run them with
  `scrusted-yaml test`; a live server registered with `.run_tests(true)` runs them before every
  reload, so a change that breaks a test never goes live.
  What must hold for EVERY input is a property: `holds!:` a formula that must be true; `for: all` tries
  every value of the variables it reads. Write properties too, and read `properties.md` beside this
  skill first (`examples/card.yml`). For rules about the order of events (`$state`, `$actions`,
  `$invariants`), read `formal-specs.md` beside it. To run any of these in `cargo test` or CI, read
  `pipeline.md` beside it.
- **Style**: block YAML, one key per line, list items as block maps (`- name: …` with the other keys
  under it), never `- { a: 1, b: 2 }`. Short inline maps are fine inside `$vars`.

## `$import`: data from other files

```yaml
$import:
  ./settings.yml: settings     # the whole file under one name

free_from: Free shipping from {{ settings.free_shipping_from }} {{ settings.currency }}
```

Only `.yml` and `.yaml` files are imported; paths are relative to the file and cannot leave the
folder the application serves. A function comes from `$functions`; a Markdown text is read by the
application and passed as a variable.

## `$schema` and `$dsl`: which keys a file has

`examples/plans.yml`:

```yaml
$schema:
  required: [plans*:Plan]
  optional: [default_plan]
  Plan:
    key: name
    required: [name, per_minute, tier:Tier]
    optional: [per_day, routes*]
  Tier: [free, paid, enterprise]

plans:
  - name: free
    tier: free
    per_minute: 60
    per_day: 1000
  - name: enterprise
    tier: enterprise
    per_minute: 3000
```

`field` is a value, `field*` is many (a list, or a map keyed by name), `field+` one or a list,
`field:Type` has a named shape or is one of a set of words. `key:` names the field that identifies
an item (`id` when omitted). A missing or wrong field is an error; a key that is not listed is a
warning, and an error with `--strict` (`examples/plans-wrong.yml`):

```
error    plans-wrong.yml:10  plans.free  missing required field "per_minute"
warning  plans-wrong.yml:12  plans.free.per_minut  "per_minut" is not a field of the schema
error    plans-wrong.yml:14  plans.pro.tier  "premium" is not one of: free, paid, enterprise
```

`scrusted-yaml types plans.yml` prints Rust structs for the schema (`Plans`, `Plan`, `enum Tier`,
`Many<T>`); paste them into the app and tighten the `Value` fields to `u32`, `String`, `Decimal`.
When several files share a format, the schema lives in its own file and each starts with
`$dsl: ./plan.dsl.yml`. A DSL only checks: defaults belong in the file's own `$vars`.

## `$extends`: a patch of another file

The base, `examples/base.yml`, has `name`, `per_minute!` and the checks `auth`, `quota` (with
`when!`) and `abuse`. The patch, `examples/patch.yml`:

```yaml
$extends: ./base.yml

$vars:
  REGION: { optional: true }

$replace:
  name: limits-eu
  per_minute!: base * 2

checks:
  $before:
    gdpr:
      title: Consent on file
  quota:
    $replace:
      when!: base and vars.REGION = "eu"
    $after:
      vat:
        title: VAT number
  $remove: [abuse]
```

The result has the checks `gdpr, auth, quota, vat`. Every change says what it does: `$replace`
overwrites fields that exist; `$before` / `$after` add items to a list, beside one item, or text to
a text field; `$add` adds entries to a map; `$remove` drops entries; `base` is the inherited value.
A plain field in a patch is an error, and so is a key the base does not have, except a field the
base leaves empty (`states:`, `[]`, `{}`): the patch writes that one as it is.
`$extends: scripted-yaml/state-machine` (also `navigation-ui`, `forms`) builds on a bundled
template: run `scrusted-yaml templates`, and read the comment at the top of the template first. Its
rules bind both the file and the Rust code that resolves it.
`scrusted-yaml merged patch.yml` prints the patch with its base applied.

## Reading a file from Rust

```rust
#[derive(serde::Deserialize)]
struct Limits {
    per_minute: u32,
    per_day: Option<u32>,   // null in the file is None
    bucket: String,
}

let limits: Limits = SCRUSTED.resolve_as("rate-limits.yml", &vars! { plan: team.plan, route: route }, &ResolveOptions::default())?;
```

- `vars!` takes `name: value` pairs, each any `serde::Serialize`. Pass the struct the code already
  has (`order: &order`), not one variable per field.
- Read only the keys Rust needs: the struct may have fewer fields than the file.
- A set of words (`tier: Tier`) maps to a Rust enum with `#[serde(rename_all = "snake_case")]`.
- Money: `rust_decimal::Decimal` keeps the decimals exact; `f64` works where it does not matter.
- Register each file's struct on the live library with `.shape::<Limits>("rate-limits.yml")`: an edit
  that no longer deserializes into `Limits` is refused at reload, not discovered on a request.
- For a policy, set `strict_nulls: true` in `ResolveOptions`: a null where a yes or no is expected
  becomes an error, so it can never read as "allowed".

## Checking a file

```
scrusted-yaml validate <file>... [--markers job,sh] [--strict]
scrusted-yaml test <file>... [--markers job]
scrusted-yaml resolve <file> [--var NAME=value]... [--vars vars.yml] [--json] [--markers job]
scrusted-yaml merged <file>
scrusted-yaml types <file>
scrusted-yaml export tla <file> [--out name.tla] [--var NAME=value]... [--vars vars.yml]
```

1. `validate` prints `ok` and the file, or one line per problem: severity, `file:line`, key,
   message. The exit code is 1 when there is an error. Name the markers the files use:
   `--markers job`. Use `--strict` when the server is built with `.strict(true)`.
2. Fix every error. Fix warnings too, unless the variable really comes from outside undeclared.
3. `test` prints `pass` or `FAIL` per `$tests` entry, with `(N cases)` for a property, and one line
   per invariant with `(N states)` for a formal spec.
4. `resolve` prints the file with every formula computed for the variables you pass. `--var` gives
   text; a number or a list goes in a `--vars` file. Use it to see that conditions give true or
   false, not null.
