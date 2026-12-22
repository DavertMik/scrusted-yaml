# Properties: what must hold for every input

An example (`vars` in, `expect` out) shows one case someone thought of. A property states a rule
for all of them: a formula that must be true, tried over every combination of values of the
variables it reads. Both are items of `$tests`, both run with `scrusted-yaml test <file>`, with
`Document::test` in Rust, and before every live reload registered with `.run_tests(true)`.

## When to write which

- **A property** for what the rule promises: "Connect is always the last button", "the discount never
  exceeds the subtotal", "every status a list names is a known status", "a shown status is never empty".
  Ask: what would be a bug in ANY case? Each answer is a property.
- **An example** for a case worth reading: the typical one, and the ones a reader might doubt.
- **Neither** for a value the file states: `expect: { limits.redirects: 10 }` beside `redirects: 10`
  only repeats it. Check what the data must satisfy instead (the third test below).

## A file with both

`examples/card.yml`:

```yaml
# The card of a service: its buttons and its dot. The app shows each list in order.
$vars:
  added: { default: false, about: The service is connected to the workspace. }
  needs_auth: { default: false, about: Added but holding no credential yet. }
  busy: { default: false, about: It is being added. }
  status: { default: unknown, values: [connected, disconnected, unknown] }

tones: [success, failed, muted]

actions:
  - id: sign_in
    $if!: vars.added and vars.needs_auth
  - id: connected
    $if!: vars.added and not(vars.needs_auth)
  - id: connect
    disabled!: vars.busy

dot:
  - id: connected
    tone: success
    $if!: vars.added and vars.status = "connected"
  - id: failed
    tone: failed
    $if!: vars.added and vars.status = "disconnected"
  - id: off
    tone: muted

$tests:
  - about: A new service offers to connect
    expect:
      actions.id: [connect]
  - about: Added without a credential asks to sign in
    vars:
      added: true
      needs_auth: true
    expect:
      actions.id: [sign_in, connect]
  - about: Every dot has a known tone
    holds!: every d in dot satisfies list contains(tones, d.tone)
  - about: Connect is always the last button
    for: all
    holds!: actions[-1].id = "connect"
  - about: Connected shows only when nothing is missing
    for: all
    holds!: list contains(actions.id, "connected") = (vars.added and not(vars.needs_auth))
  - about: The dot is never empty
    for: all
    holds!: count(dot) > 0
```

- **`holds!`**: a formula that must be true or false; true passes. Beside `expect` or alone.
- **Without `for`** it is checked once, with the test's `vars`: facts about data (`Every dot has a known tone`).
- **`for: all`** tries every combination of the variables the formula reads, and only those:
  `actions` reads `added`, `needs_auth` and `busy`, so 8 cases; `dot` reads `added` and `status`, so 6.
- **`for: [added, needs_auth]`** names them; **`for: { name: [Jira, GitHub] }`** gives the values
  too. The test's own `vars` stay fixed in every case.
- **The values tried**: `values: [...]` of `$vars`; true and false for a boolean; empty and a word
  for text; 0 and 1 for a number; the default first. A variable with none of these (a map, a list,
  no default) needs its values under `for`, or `values` in `$vars`. Give an enum-like variable
  `values` anyway: `resolve` then refuses any other value, also the one the Rust application passes.
- `type: integer` with `min` and `max` in `$vars` tries every whole number between them (up to 100).
- More than 10 000 combinations is an error: name fewer variables, or fix some in `vars`.

## Writing the formula

- In YAML, quote a formula that starts with `"`, `[` or `{`, or holds `: ` or ` #`: `holds!: '...'`.
- "If A then B" is `not(A) or B`: `not(vars.added and vars.needs_auth) or actions[1].id = "sign_in"`.
- Put brackets around an `in` test inside `and` / `or`: `(x in ["a", "b"]) or y`. Without them it is null.
- Over a list: `every d in dot satisfies …`, `some …`; `count(list) > 0`; `list contains(list, x)`.
- A field an item may lack is `get value(item, "glyph")`: `item.glyph` on an item without it is an error.
- `list[1]` is the first item the rules kept, `list[-1]` the last: the "first match" of a list.
- Read the result of the file (`actions.id`), not what it is computed from: the property checks what the app gets.

## When one fails

`examples/card-wrong.yml` lists `connected` before `sign_in`:

```yaml
$vars:
  added: { default: false }
  needs_auth: { default: false }

actions:
  - id: connected
    $if!: vars.added
  - id: sign_in
    $if!: vars.added and vars.needs_auth
  - id: connect

$tests:
  - about: A service that needs a sign-in asks for it first
    for: all
    holds!: not(vars.added and vars.needs_auth) or actions[1].id = "sign_in"
```

`scrusted-yaml test card-wrong.yml` prints:

```
FAIL     card-wrong.yml  A service that needs a sign-in asks for it first (4 cases)
           does not hold: not(vars.added and vars.needs_auth) or actions[1].id = "sign_in"
           smallest failing case:
             - { about: A service that needs a sign-in asks for it first, vars: { added: true, needs_auth: true }, expect: { actions: [ { id: connected }, { id: sign_in }, { id: connect } ] } }
```

Cases with fewer changes from the defaults are tried first, so the case shown is as small as any
that fails, with what the checked keys hold in it. Decide which is wrong, the rule or the property.
Fix it, then keep the case as an example: add it to `$tests` as block YAML and write the right `expect`.
In Rust, `TestResult::failures` holds the same lines and `TestResult::cases` the number of cases tried.

To run the properties on every change, add `scrusted-yaml test` to CI: `pipeline.md`.
