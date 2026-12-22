//! $state, $actions and $invariants (SPEC 4.13): a formal spec in a file, explored state by state,
//! and followed by an application. A port of scripted-yaml's `test/model.test.ts` and
//! `test/order-spec.test.ts`.

use scrusted_yaml::feel::{HostError, HostValue};
use scrusted_yaml::{Functions, Map, Marked, Model, ResolveOptions, ScrustedYaml, Value, vars};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const CHECKOUT: &str = include_str!("fixtures/checkout.yml");

fn library() -> ScrustedYaml {
    ScrustedYaml::builder().build().unwrap()
}

fn load(text: &str) -> scrusted_yaml::Document {
    library().load_text(text, "checkout.yml").unwrap()
}

fn model(text: &str) -> Model {
    load(text).model(&vars! {}, &ResolveOptions::default()).unwrap()
}

fn problems(text: &str) -> String {
    library().validate_text(text, "checkout.yml").iter().map(|p| format!("{}  {}", p.key, p.message)).collect::<Vec<_>>().join("\n")
}

fn careless() -> String {
    CHECKOUT.replace(r#"when!: state.status = "pending""#, r#"when!: state.status != "refunded""#)
}

/// A state written as pairs, as an application reads its own.
fn state(pairs: &[(&str, Value)]) -> Map {
    pairs.iter().map(|(k, v)| (Arc::<str>::from(*k), v.clone())).collect()
}

fn checkout_state(status: &str, settlements: i64) -> Map {
    state(&[("status", Value::from(status)), ("settlements", Value::from(settlements))])
}

#[test]
fn the_example_has_no_problems_and_its_keywords_are_not_data() {
    assert_eq!(problems(CHECKOUT), "");
    assert_eq!(load(CHECKOUT).resolve(&vars! {}, &ResolveOptions::default()).unwrap(), Value::from(Map::new()));
}

#[test]
fn can_and_next_follow_the_actions_and_set_reads_the_state_before_the_action() {
    let model = model(CHECKOUT);
    assert_eq!(model.start(), checkout_state("pending", 0));
    assert_eq!(model.actions(), ["settle", "refund"]);
    assert_eq!(model.invariants(), ["settled_once", "refund_needs_payment"]);
    assert!(!model.can(&model.start(), "refund").unwrap());
    assert_eq!(model.next(&model.start(), "settle").unwrap(), checkout_state("paid", 1));
    assert!(model.next(&model.start(), "refund").unwrap_err().to_string().contains("Cannot refund in"));
    assert!(model.can(&model.start(), "ship").unwrap_err().to_string().contains(r#"there is no "ship" under $actions"#));

    let swap = self::model(
        "$state:\n  a: { default: 1 }\n  b: { default: 2 }\n$actions:\n  swap:\n    set:\n      a!: state.b\n      b!: state.a\n",
    );
    assert_eq!(swap.next(&swap.start(), "swap").unwrap(), state(&[("a", Value::from(2)), ("b", Value::from(1))]));
    assert_eq!(swap.explore(None).states, 2);
}

#[test]
fn broken_takes_the_state_of_an_application_whole_and_with_no_other_field() {
    let model = model(CHECKOUT);
    assert!(model.broken(&checkout_state("paid", 1)).unwrap().is_empty());
    assert_eq!(model.broken(&checkout_state("paid", 2)).unwrap(), ["settled_once"]);
    let error = |s: Map| model.broken(&s).unwrap_err().to_string();
    assert!(error(state(&[("status", Value::from("paid"))])).contains(r#"the state has no "settlements""#));
    let mut more = checkout_state("paid", 1);
    more.insert("total".into(), Value::from(5));
    assert!(error(more).contains(r#""total" is not a field of $state"#));
    assert!(error(checkout_state("lost", 1)).contains(r#"field "status" is one of"#));
}

#[test]
fn exploring_reaches_every_state_and_gives_a_path_to_every_action_in_each() {
    let found = model(CHECKOUT).explore(None);
    assert_eq!(found.states, 3);
    assert!(found.counterexamples.is_empty() && found.errors.is_empty() && found.never.is_empty());
    assert!(found.complete);
    assert_eq!(found.paths.len(), 6);
    assert_eq!(found.paths[0], ["settle"]);
    assert_eq!(found.paths[3].to_string(), "settle -> refund");
}

#[test]
fn a_broken_invariant_is_shown_by_its_shortest_path_and_the_others_are_still_checked() {
    let results = load(&careless()).test(&ResolveOptions::default());
    assert_eq!(
        results[0].failures,
        ["does not hold: state.settlements <= 1", "shortest way there: settle -> settle", r#"state: {"status":"paid","settlements":2}"#]
    );
    assert_eq!((results[0].cases, results[0].unit.as_str()), (7, "states"));
    assert!(results[1].passed() && results[2].passed());
    let found = model(&careless()).explore(None);
    assert_eq!(found.counterexamples[0].path, ["settle", "settle"]);
    assert_eq!(found.counterexamples[0].invariant, "settled_once");
}

#[test]
fn a_walk_that_stops_at_the_limit_passes_nothing() {
    let endless = "$state:\n  n: { type: integer, default: 0 }\n$actions:\n  add:\n    set:\n      n!: state.n + 1\n$invariants:\n  positive:\n    holds!: state.n >= 0\n";
    let found = model(endless).explore(Some(5));
    assert_eq!((found.states, found.complete), (5, false));
    assert!(found.never.is_empty());
    let results = load(endless).test(&ResolveOptions::default());
    assert_eq!(results.iter().map(|r| r.passed()).collect::<Vec<_>>(), [false, false]);
    assert_eq!(results[0].failures, ["not checked in every state: stopped at 10000; bound the numbers of $state with min and max"]);
}

#[test]
fn an_action_that_leads_out_of_state_and_one_that_never_happens_fail() {
    let over = load("$state:\n  n: { type: integer, default: 0, max: 1 }\n$actions:\n  add:\n    set:\n      n!: state.n + 1\n")
        .test(&ResolveOptions::default());
    let text = over[0].failures.join("\n");
    assert!(text.contains(r#"field "n" is at most 1; it is 2"#), "{text}");
    assert!(text.contains("shortest way there: add -> add"), "{text}");
    let half = load("$state:\n  n: { type: integer, default: 1 }\n$actions:\n  halve:\n    set:\n      n!: state.n / 2\n")
        .test(&ResolveOptions::default());
    assert!(half[0].failures.join("\n").contains("must be an integer"));
    let never = load(&CHECKOUT.replace(r#"when!: state.status = "paid""#, "when!: state.settlements = 2")).test(&ResolveOptions::default());
    assert_eq!(never.last().unwrap().failures, [r#"no reachable state allows "refund""#]);
}

#[test]
fn a_guard_or_an_invariant_that_is_neither_true_nor_false_is_a_mistake_not_a_no() {
    let guard = load(&CHECKOUT.replace(r#"when!: state.status = "paid""#, "when!: null")).test(&ResolveOptions::default());
    assert!(guard.last().unwrap().failures.join("\n").contains("must be true or false; it is null"));
    let rule = load(&CHECKOUT.replace("holds!: state.settlements <= 1", "holds!: state.settlements")).test(&ResolveOptions::default());
    assert!(rule[0].failures.join("\n").contains("must be true or false; it is 0"));
}

#[test]
fn actions_read_vars_keys_and_functions_of_the_file() {
    let document = load(
        "$vars:\n  limit: { default: 2 }\n$functions:\n  below(n)!: n < top\n$state:\n  tries: { default: 0 }\n$actions:\n  fail:\n    when!: below(state.tries)\n    set:\n      tries!: state.tries + 1\ntop!: vars.limit\n",
    );
    assert_eq!(document.model(&vars! {}, &ResolveOptions::default()).unwrap().explore(None).states, 3);
    assert_eq!(document.model(&vars! { limit: 4 }, &ResolveOptions::default()).unwrap().explore(None).states, 5);
}

#[test]
fn other_keys_read_the_state_given_to_resolve_or_the_defaults() {
    let document = load(&format!("{CHECKOUT}\nlabel!: '\"Payment \" + state.status'\n"));
    let label = |options: &ResolveOptions| document.resolve(&vars! {}, options).unwrap().as_map().unwrap()["label"].clone();
    assert_eq!(label(&ResolveOptions::default()), Value::from("Payment pending"));
    assert_eq!(label(&ResolveOptions::default().state(checkout_state("paid", 1))), Value::from("Payment paid"));
    let wrong = document.resolve(&vars! {}, &ResolveOptions::default().state(checkout_state("lost", 1))).unwrap_err();
    assert!(wrong.to_string().contains(r#"field "status" is one of"#), "{wrong}");
}

#[test]
fn a_patch_adds_actions_and_invariants_to_its_base() {
    let base = scrusted_yaml::Input::Text(CHECKOUT.into());
    let patch =
        scrusted_yaml::Input::Text("$actions:\n  dispute:\n    when!: state.status = \"paid\"\n    set:\n      status: refunded\n".into());
    let document = library().load_input(&patch, "patch.yml", Some(&base)).unwrap();
    assert_eq!(document.model(&vars! {}, &ResolveOptions::default()).unwrap().actions(), ["settle", "refund", "dispute"]);
    assert!(document.test(&ResolveOptions::default()).iter().all(|r| r.passed()));
}

#[test]
fn a_file_without_state_has_no_model_and_a_key_named_state_is_as_before() {
    let error = load("a: 1").model(&vars! {}, &ResolveOptions::default()).unwrap_err();
    assert!(error.to_string().contains("has no $state"), "{error}");
    let value = load("state: open\nshown!: state").resolve(&vars! {}, &ResolveOptions::default()).unwrap();
    assert_eq!(value, Value::map([("state", Value::from("open")), ("shown", Value::from("open"))]));
}

#[test]
fn validation_of_a_formal_spec() {
    let wrong: &[(&str, String, &str)] = &[
        (
            "an unknown state in set",
            CHECKOUT.replace("status: paid", "status: payed"),
            r#"$actions.settle.set.status  field "status" is one of"#,
        ),
        (
            "a field $state does not have",
            CHECKOUT.replace("settlements!:", "setlements!:"),
            r#""setlements" is not a field of $state; did you mean "settlements"?"#,
        ),
        (
            "a formula that reads an unknown field",
            CHECKOUT.replace("state.settlements <= 1", "state.settled <= 1"),
            r#"there is no "settled" in $state"#,
        ),
        (
            "a misspelt when",
            CHECKOUT.replace(r#"    when!: state.status = "paid""#, r#"    wen!: state.status = "paid""#),
            r#"unknown key "wen!""#,
        ),
        ("when without its mark", CHECKOUT.replace(r#"when!: state.status = "paid""#, "when: paid"), r#"write "when!""#),
        ("an invariant without holds!", CHECKOUT.replace("holds!: state.settlements <= 1", "about: none"), "needs holds!"),
        ("a default out of range", CHECKOUT.replace("default: 0", "default: 9"), "is at most 3; it is 9"),
        ("a field without a default", CHECKOUT.replace("default: pending, ", ""), "needs a default"),
        ("an unknown type", CHECKOUT.replace("type: integer", "type: int"), r#"unknown type "int""#),
        ("actions without a state", "$actions:\n  go:\n    set:\n      a: 1\n".into(), "$actions needs $state"),
        ("a key named state beside $state", format!("{CHECKOUT}\nstate: open\n"), r#"the key "state" has the name"#),
    ];
    for (about, text, message) in wrong {
        let found = problems(text);
        assert!(found.contains(message), "{about}: {found}");
    }
}

#[test]
fn integer_min_and_max_in_vars_are_checked_by_resolve_and_give_a_property_its_values() {
    let file = |settings: &str| {
        load(&format!(
            "$vars:\n  n: {{ type: integer, {settings} }}\ntwice!: vars.n * 2\n$tests:\n  - {{ about: Never six, for: all, holds!: twice != 6 }}\n"
        ))
    };
    let error = |settings: &str, n: Value| file(settings).resolve(&vars! { n: n }, &ResolveOptions::default()).unwrap_err().to_string();
    assert!(error("default: 1", Value::Number("1.5".parse().unwrap())).contains(r#"variable "n" must be an integer"#));
    assert!(error("default: 1, min: 1", Value::from(0)).contains(r#"variable "n" is at least 1; it is 0"#));
    let first = |settings: &str| {
        let result = file(settings).test(&ResolveOptions::default()).remove(0);
        (result.passed(), result.cases)
    };
    assert_eq!(first("default: 1, min: 1, max: 2"), (true, 2));
    assert_eq!(first("default: 1, min: 1, max: 4"), (false, 4));
    assert_eq!(first("default: 1").1, 2);
}

// ── Checking the application (docs/formal-specs.md) ──

/// The application of the guide. `careful` is the check a developer forgot.
struct Payment {
    status: &'static str,
    settlements: Vec<u32>,
    careful: bool,
}

impl Payment {
    fn new(careful: bool) -> Self {
        Payment { status: "pending", settlements: Vec::new(), careful }
    }

    fn act(&mut self, action: &str) -> Result<(), String> {
        match action {
            "settle" => {
                if self.careful && self.status != "pending" {
                    return Err("Already settled".into());
                }
                self.settlements.push(100);
                self.status = "paid";
            }
            "refund" => {
                if self.status != "paid" {
                    return Err("Not paid".into());
                }
                self.status = "refunded";
            }
            other => return Err(format!("no action {other}")),
        }
        Ok(())
    }

    /// The application's state, in the words of the spec.
    fn read(&self) -> Map {
        checkout_state(self.status, self.settlements.len() as i64)
    }
}

/// Does the same actions on the application and on the spec, and compares them after each.
fn follow(model: &Model, payment: &mut Payment, actions: &[&str]) -> Result<(), String> {
    let mut state = model.start();
    for action in actions {
        if model.can(&state, action).map_err(|e| e.to_string())? {
            payment.act(action)?;
            state = model.next(&state, action).map_err(|e| e.to_string())?;
        } else if payment.act(action).is_ok() {
            return Err(format!("{}: {action} must be refused when {}", actions.join(" -> "), state["status"].as_str().unwrap_or("")));
        }
        if payment.read() != state {
            return Err(format!("{}: the application is {:?}, the spec {:?}", actions.join(" -> "), payment.read(), state));
        }
    }
    Ok(())
}

#[test]
fn an_application_follows_the_spec_on_every_path_and_a_careless_one_does_not() {
    let model = model(CHECKOUT);
    for path in model.explore(None).paths {
        follow(&model, &mut Payment::new(true), &path.actions()).unwrap();
    }
    let error = follow(&model, &mut Payment::new(false), &["settle", "settle"]).unwrap_err();
    assert_eq!(error, "settle -> settle: settle must be refused when paid");
}

#[test]
fn long_random_sequences_follow_the_spec() {
    // A small generator, so the test needs no crate: the same sequences every run.
    let model = model(CHECKOUT);
    let actions = model.actions();
    let mut seed: u64 = 0x5eed;
    for _ in 0..200 {
        let length = 1 + (seed % 20) as usize;
        let sequence: Vec<&str> = (0..length)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                actions[(seed >> 33) as usize % actions.len()].as_str()
            })
            .collect();
        follow(&model, &mut Payment::new(true), &sequence).unwrap();
    }
}

#[test]
fn a_model_is_send_and_sync_and_shared_between_threads() {
    fn check<T: Send + Sync + Clone + 'static>() {}
    check::<Model>();
    let model = Arc::new(model(CHECKOUT));
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let model = model.clone();
            std::thread::spawn(move || model.explore(None).states)
        })
        .collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap(), 3);
    }
}

// ── order-spec.yml and the state machine of order-states.yml ──

const ORDER_SPEC: &str = include_str!("fixtures/orders/order-spec.yml");
const ORDER_STATES: &str = include_str!("fixtures/orders/order-states.yml");

#[derive(Serialize, Clone, Copy)]
struct Order {
    total: u32,
    in_stock: bool,
}

#[derive(Debug)]
struct Job(&'static str);

impl HostValue for Job {
    fn read(&self) -> Result<Value, HostError> {
        Ok(Value::from(self.0))
    }
}

#[derive(Deserialize)]
struct Fired {
    moved: bool,
    to: String,
    effects: Vec<Marked<Job>>,
}

fn check_machine(machine_text: &str) -> String {
    let spec = load(ORDER_SPEC).model(&vars! {}, &ResolveOptions::default()).unwrap();
    let machine = library().load_text(machine_text, "order-states.yml").unwrap();
    let job = |name: &'static str| Value::Host(Arc::new(Job(name)));
    let functions = Functions::new()
        .add_raw("SendReceipt", move |_| Ok(job("SendReceipt")))
        .add_raw("RefundPayment", move |_| Ok(job("RefundPayment")))
        .add_raw("WriteAudit", move |_| Ok(job("WriteAudit")));
    let options = ResolveOptions::default().functions(functions);
    let order = Order { total: 100, in_stock: true };
    for path in spec.explore(None).paths {
        let events = path.actions();
        let (mut status, mut charged, mut refunds) = (String::from("draft"), false, 0i64);
        let mut state = spec.start();
        for event in &events {
            let fired: Fired = machine.resolve_as(&vars! { state: status, event: event, order: order }, &options).unwrap();
            if fired.moved != spec.can(&state, event).unwrap() {
                return format!("{}: {event} {}", events.join(" -> "), if fired.moved { "happened" } else { "was refused" });
            }
            if fired.moved {
                status = fired.to;
                charged |= *event == "pay";
                refunds += fired.effects.iter().filter(|job| job.get().0 == "RefundPayment").count() as i64;
                state = spec.next(&state, event).unwrap();
            }
            let app = state_of(&status, charged, refunds);
            assert_eq!(state, app, "{}", events.join(" -> "));
        }
    }
    "follows".into()
}

fn state_of(status: &str, charged: bool, refunds: i64) -> Map {
    state(&[("status", Value::from(status)), ("charged", Value::Bool(charged)), ("refunds", Value::from(refunds))])
}

#[test]
fn the_order_spec_holds_in_every_reachable_state() {
    let results = load(ORDER_SPEC).test(&ResolveOptions::default());
    assert_eq!(results.len(), 4);
    assert!(results.iter().all(|r| r.passed() && r.cases == 6), "{results:?}");
}

#[test]
fn the_state_machine_of_order_states_follows_the_order_spec() {
    assert_eq!(check_machine(ORDER_STATES), "follows");
}

#[test]
fn a_machine_that_cancels_a_shipped_order_does_not() {
    let careless =
        ORDER_STATES.replace("  cancel:\n    from(draft): cancelled", "  cancel:\n    from(draft): cancelled\n    from(shipped): refunded");
    assert_ne!(careless, ORDER_STATES);
    assert_eq!(check_machine(&careless), "pay -> ship -> cancel: cancel happened");
}
