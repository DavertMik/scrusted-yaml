---
name: scrusted-yaml-convert
description: Use when asked to convert, extract, migrate or move business logic out of Rust code (Laravel Rust, axum, actix or any Rust service) into scripted-yaml rule files read with the scrusted-yaml crate - rate limits, validation rules, policies, pricing, discounts, notification rules, state transitions, menus, feature flags, hard-coded tables and thresholds, `match` and `if` chains - so it can change without a rebuild; to add a rule file to a project that has some; or to decide which part of a Rust codebase is worth putting into YAML.
---

# Moving Rust business logic into rule files

Move the smallest piece of **decision logic** out of the Rust code into one short YAML file, read
it back into a typed struct, and prove the behaviour did not change. Minimal on everything: area,
variables, functions, keys, lines.

The purpose: **one place for each business rule**, a file its owner reads and changes while the
server runs, instead of a `match` in a handler that takes a rebuild and a deploy to change.

For the syntax (`key!:`, `$vars`, `$value`, `$functions`, `$if!`, `$each!`, `$tests`, FEEL and its
mistakes) read the `scrusted-yaml` skill first. This skill is about what to move and how.

## 1. Narrow down

Do not read the whole application. Start from the place the user named, or search for where rules
are decided: `match` over a plan, a role or a state; `if` chains over plain values; `const` tables;
thresholds; texts that depend on a condition.

| Moves to YAML: what its owner will want to change | Stays in Rust: what the owner never looks at |
|---|---|
| limits, thresholds, rates, prices | database queries, HTTP calls, files, the cache |
| `match` arms that map a case to values | anything `async`, timers, retries, queues |
| lookup tables, lists of options, allowed values | loops that keep state, algorithms, parsing |
| who may do what, which items show | error types, logging, tracing |
| transitions and their guards, which jobs run after | the order of steps in a workflow |
| texts the user sees | ids, keys, routing and wiring |

A formula cannot wait, query or return the application's own errors. A piece that does, stays.
For each value ask: would the owner of the rule change it later? Yes: it goes to the file.

## 2. Look for the rule before you write it

Search `rules/` (`$vars`, `!:` keys) and the code for the same rule: the same threshold, the same
table, the same condition under another name.

- **It is already in a rule file**: read it from there; add to that file.
- **It is in the code more than once** (the VIP test in checkout and again in an email): one key,
  and every place reads it. Tell the user which copies you found and whether they agreed.
- **Two rules are nearly the same**: one table with a row per case, a function with a parameter,
  or `$each!`. Not two formulas that differ by a number.

## 3. Pick the minimal area

One function, one middleware, one policy, one `match`: the rules between loading and saving.
Rules there that share inputs are one area. Tell the user what you picked and what you left. Do not
convert a second area in the same change.

## 4. Write the file, smallest first

Each only as far as the code needs:

1. **`$vars`**: only the inputs the rules read. Pass the struct the code already has (`account`),
   not one variable per field. A constant is a key, not a variable.
2. **Tables**: a `match` that gives values per case becomes one map of rows and one lookup:
   `plan!: dig(plans, vars.account.plan)`.
3. **Keys**: one key per value the code computes, named as the code names it, in `snake_case`. A
   `let mut` overwritten step by step becomes one key per step, the last reading the others.
4. **Repeated parts**: the same expression three times becomes one `$functions` entry. Twice is
   not a reason.
5. **Structure**: a `$schema` only when the file is a list of records (plans, routes, fields).
6. **`$tests`**: one per arm of the old `match` or branch of the old `if`, with the values the old
   code gives. Block YAML, as in the rules. What the old code guaranteed for EVERY input (only a
   manager invites) is a property: `holds!` with `for: all`. A rule about the order of events (a
   payment, an order: never charged twice) is a formal spec: `$state`, `$actions`, `$invariants`.
   Read `properties.md` and `formal-specs.md` of the scrusted-yaml skill.

A state machine, a menu or a form starts from a bundled template (`scrusted-yaml templates`), not
from an empty file. One rule, one file, at most 150 lines; split by rule (`pricing.yml`,
`shipping.yml`), never into data and formulas.

**Text shaping stays in Rust.** A slug, a case change, a regex that cleans a value: use a built-in,
or declare the function without `!` and pass it from Rust.

## 5. Type the result

```rust
#[derive(Deserialize)]
pub struct Price {
    pub total: Decimal,      // only the keys Rust reads
}
```

- Each key Rust reads is a field; `Option<T>` where the file may give null.
- An enum Rust passes in must serialize as the words the file compares:
  `#[serde(rename_all = "snake_case")]` on `Plan`, so `Plan::Team` arrives as `"team"`.
- An enum Rust reads back (a next state, a tier) is the same Rust enum: a word the enum does not
  have is refused at reload by the shape check.
- Money is `rust_decimal::Decimal`: the file computes in decimals, so totals match to the cent.
- A map with `$value` comes back as a map: `#[serde(rename = "$value")] amount: Decimal`.
- `scrusted-yaml types <file>` prints structs for a file that has a `$schema`.

## 6. Wire it

Add the crate and serve the folder live, once, at boot:

```toml
scrusted-yaml = { version = "0.3", features = ["live"] }
```

```rust
pub static SCRUSTED: LazyLock<Live> = LazyLock::new(|| {
    ScrustedYaml::builder()
        .files(DiskFiles::new("rules/"))
        .strict(true)                          // a warning blocks a change too
        .run_tests(true)                       // $tests must pass before a change goes live
        .shape::<Price>("pricing.yml")         // and the file must still give a Price
        .build()
        .and_then(|library| library.live())
        .expect("rules/ does not load")        // at boot, a bad file stops the app
});
```

If the project already has a `SCRUSTED`, add the `.shape::<T>()` line for the new file there. Then
replace the rules in the function with one `resolve_as` call (`examples/after.rs`). Keep the old
code until step 7 is done.

## 7. Prove nothing changed, then delete the old rules

1. `scrusted-yaml validate --strict rules/pricing.yml` prints `ok`.
2. `scrusted-yaml test rules/pricing.yml` prints `pass` for every test, property and invariant.
   Add it to `cargo test` and CI (`pipeline.md` of the scrusted-yaml skill).
3. A Rust test runs the old function and the file over a grid of inputs and compares
   (`examples/after.rs`, `same_as_before`). Cover the edges: zero, an empty list, the smallest plan,
   every enum variant. `cargo test` passes, and the project's own tests still pass.
4. FEEL is stricter than Rust in one way: null is not false (`not(null)` is null). Where a field
   can be `None`, compare in the formula (`vars.order.express = true`) or fill it in before
   `resolve_as`.
5. Delete the old rules from the code, every copy found in step 2, and the `same_as_before` test
   with them. Keep the `$tests` in the file: they guard every later edit on the live server.

## Example

Before (`examples/before.rs`), the rules sit between loading and saving:

```rust
    let (per_seat, included) = match account.plan {
        Plan::Team => (dec!(12), 5),
        Plan::Business => (dec!(20), 10),
        Plan::Free => (dec!(0), 3),
    };
    let paid_seats = account.seats.saturating_sub(included);
    let mut discount = dec!(0);
    if account.yearly {
        discount = dec!(0.25);
    }
    if account.nonprofit {
        discount = discount.max(dec!(0.5));
    }
    let months = if account.yearly { 12 } else { 1 };
    let total = Decimal::from(paid_seats) * per_seat * Decimal::from(months) * (dec!(1) - discount);
```

After, `examples/pricing.yml`: one variable, one table, five keys, no function, no schema.

```yaml
$vars:
  account: { about: "plan, seats, yearly, nonprofit" }

plans:
  free:
    per_seat: 0
    included: 3
  team:
    per_seat: 12
    included: 5
  business:
    per_seat: 20
    included: 10

plan!: dig(plans, vars.account.plan)
paid_seats!: max(0, vars.account.seats - plan.included)
months!: if vars.account.yearly then 12 else 1

discount:
  yearly!: if vars.account.yearly then 0.25 else 0
  nonprofit!: if vars.account.nonprofit then 0.5 else 0
  $value!: max(yearly, nonprofit)

total!: paid_seats * plan.per_seat * months * (1 - discount)
```

Its `$tests` hold the three branches: a team of 8 paid monthly gives 36, a nonprofit business of 14
paid yearly gives 480, a free account under its included seats gives 0.

And the code that is left:

```rust
pub async fn invoice(store: &Store, id: AccountId) -> laravel::Result<Decimal> {
    let account = store.account(id).await?;
    let price: Price = SCRUSTED.resolve_as("pricing.yml", &vars! { account: &account }, &ResolveOptions::default())?;
    store.save_invoice(id, price.total).await?;
    Ok(price.total)
}
```

## Report

Tell the user: the area moved and why that one; the copies of the rule you found and unified; what
stayed in Rust; the variables the file needs and the struct it fills; the line count of the file;
the inputs for which old and new gave the same values; and what an owner can now change without a
deploy (the numbers, the table rows) versus what still needs one (a new field Rust reads).
