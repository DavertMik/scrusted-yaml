# Formal specs: what can happen, and what must never break

Write one when a rule is about the ORDER of events: a payment, an order, a login, a subscription.
For a value that depends only on inputs, `$vars` with properties is enough (`properties.md`).

## The form

`examples/checkout.yml`:

```yaml
# A payment, as a formal spec: what it can be, what can happen to it, and what must never break.
$state:
  status:      { default: pending, values: [pending, paid, refunded] }
  settlements: { type: integer, default: 0, min: 0, max: 3, about: How many times money was taken. }

$actions:
  settle:
    when!: state.status = "pending"
    set:
      status: paid
      settlements!: state.settlements + 1
  refund:
    when!: state.status = "paid"
    set:
      status: refunded

$invariants:
  settled_once:
    rule: A payment is settled at most once
    holds!: state.settlements <= 1
  refund_needs_payment:
    rule: Only a settled payment is refunded
    holds!: state.status != "refunded" or state.settlements > 0
```

- **`$state`**: every field has a `default`; together they are the start. Give words `values`, numbers
  `type: integer` with `min` and `max`. Keep only the fields a rule needs: no names, no amounts.
- **`$actions`**: `when!` says in which states it may happen; `set` holds only the fields that change.
  Every formula reads the state BEFORE the action. An action has no parameters: one per case.
- **`$invariants`**: `holds!` must be true in every state. "If A then B" is `not(A) or B`.
- Read a field as `state.status`, never `status`. Equals is one `=`.
- Add `source:` to an action or an invariant with the file and line, or the ticket, it comes from.
- Do not guess what the sources do not say: leave it out and tell the user.

## Checking

Run `scrusted-yaml validate`, then `scrusted-yaml test <file>`. It walks every state the actions reach:

```
pass     checkout.yml  A payment is settled at most once (3 states)
pass     checkout.yml  Only a settled payment is refunded (3 states)
pass     checkout.yml  Every action can happen and keeps to $state (3 states)
```

- `shortest way there: settle -> settle`: these actions, in this order, break the rule. Decide whether
  the application does this too: then it is a bug to report, not a spec to change. If it does not,
  the guard is written wrongly.
- `no reachable state allows "refund"`: a guard or an earlier action is wrong.
- `not checked in every state`: bound the numbers with `min` and `max`. This is not a pass.

## Testing the application against it

```rust
let model = library.load("checkout.yml")?.model(&vars! {}, &ResolveOptions::default())?;
```

`Model` is `Send + Sync`. For each path of `model.explore(None).paths` (`path.actions()`), from a
new object and `let mut state = model.start()`, for each action:

- `model.can(&state, action)?` true: do it on the application, then `state = model.next(&state, action)?`;
- false: the application must refuse it;
- after both, the application's state, written as a `Map` with the fields of `$state`, equals `state`.
  `model.broken(&map)?` names the invariants a state of the application breaks.

To follow long random sequences too, pick from `model.actions()` with the project's own generator or
property-testing crate, the same way.

## Exporting to TLA+

`scrusted-yaml export tla <file>` prints a TLA+ module; `--out name.tla` writes it and `name.cfg` for TLC.
In code: `model.tla(None)?` gives a `TlaSpec` with `name`, `module` and `config`. If the user wants the
export, avoid what it refuses: decimals, `/`, `null`, lists, `{{ }}`, and functions other than `not` and
those of `$functions`.

## In the pipeline

`scrusted-yaml test` exits with 1 when an invariant breaks: add it to CI, and the test that follows the
application to the crate's own tests. `pipeline.md` beside this file shows both, and a TLC job.
