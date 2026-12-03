//! The state machine of the README (`tests/fixtures/orders/order-states.yml`) on the bundled
//! template `scripted-yaml/state-machine`: an application keeps the state, asks the file what an
//! event does, saves `to`, then dispatches the jobs the file's declared functions built.

use scrusted_yaml::feel::{HostError, HostValue};
use scrusted_yaml::{Functions, Marked, ResolveOptions, ScrustedYaml, Value, vars};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const FILE: &str = include_str!("fixtures/orders/order-states.yml");

#[derive(Serialize, Clone, Copy)]
struct Order {
    total: u32,
    in_stock: bool,
}

/// A job of the application: built by a declared function, dispatched by the application later.
#[derive(Debug)]
struct Job(&'static str);

impl HostValue for Job {
    fn read(&self) -> Result<Value, HostError> {
        Ok(Value::from(self.0))
    }
}

fn job(name: &'static str) -> Value {
    Value::Host(Arc::new(Job(name)))
}

fn functions() -> Functions {
    Functions::new()
        .add_raw("SendReceipt", |_| Ok(job("SendReceipt")))
        .add_raw("RefundPayment", |_| Ok(job("RefundPayment")))
        .add_raw("WriteAudit", |_| Ok(job("WriteAudit")))
}

#[derive(Deserialize)]
struct Machine {
    to: String,
    allowed: Vec<String>,
    error: Option<String>,
    #[serde(rename = "final")]
    done: bool,
    effects: Vec<Marked<Job>>,
}

struct OrderMachine {
    document: scrusted_yaml::Document,
    order: Order,
    state: String,
    ran: Vec<&'static str>,
}

impl OrderMachine {
    fn new(order: Order) -> Self {
        let document = ScrustedYaml::builder().build().unwrap().load_text(FILE, "order-states.yml").unwrap();
        OrderMachine { document, order, state: "draft".into(), ran: Vec::new() }
    }

    fn look(&self, event: Option<&str>) -> Machine {
        let options = ResolveOptions::default().functions(functions());
        self.document.resolve_as(&vars! { state: self.state, event: event, order: self.order }, &options).unwrap()
    }

    fn send(&mut self, event: &str) -> Result<String, String> {
        let machine = self.look(Some(event));
        if let Some(error) = machine.error {
            return Err(error);
        }
        self.state = machine.to;
        self.ran.extend(machine.effects.iter().map(|job| job.get().0));
        Ok(self.state.clone())
    }
}

const STOCKED: Order = Order { total: 50, in_stock: true };

#[test]
fn the_file_has_no_problems() {
    assert!(ScrustedYaml::builder().build().unwrap().validate_text(FILE, "order-states.yml").is_empty());
}

#[test]
fn paying_a_draft_order_gives_the_audit_and_the_receipt() {
    let machine = OrderMachine::new(STOCKED).look(Some("pay"));
    assert_eq!(machine.allowed, ["pay", "cancel"]);
    assert_eq!(machine.to, "paid");
    assert!(!machine.done);
    assert_eq!(machine.error, None);
    assert_eq!(machine.effects.iter().map(|job| job.get().0).collect::<Vec<_>>(), ["WriteAudit", "SendReceipt"]);
}

#[test]
fn an_order_walks_from_draft_to_delivered() {
    let mut machine = OrderMachine::new(STOCKED);
    assert_eq!(machine.send("pay").unwrap(), "paid");
    assert_eq!(machine.send("ship").unwrap(), "shipped");
    assert_eq!(machine.send("deliver").unwrap(), "delivered");
    assert_eq!(machine.ran, ["WriteAudit", "SendReceipt", "WriteAudit", "WriteAudit"]);
    let end = machine.look(None);
    assert!(end.done);
    assert!(end.allowed.is_empty());
}

#[test]
fn a_refused_event_keeps_the_state_and_runs_nothing() {
    let mut machine = OrderMachine::new(STOCKED);
    assert_eq!(machine.send("ship").unwrap_err(), "Cannot ship from draft");
    assert_eq!(machine.send("teleport").unwrap_err(), "Cannot teleport from draft");
    assert_eq!(machine.state, "draft");
    assert!(machine.ran.is_empty());
}

#[test]
fn a_guard_removes_an_event() {
    let mut empty = OrderMachine::new(Order { total: 0, in_stock: true });
    assert_eq!(empty.look(None).allowed, ["cancel"]);
    assert_eq!(empty.send("pay").unwrap_err(), "Cannot pay from draft");

    let mut waiting = OrderMachine::new(Order { total: 50, in_stock: false });
    waiting.send("pay").unwrap();
    assert_eq!(waiting.look(None).allowed, ["cancel"]);
    assert_eq!(waiting.send("ship").unwrap_err(), "Cannot ship from paid");
}

#[test]
fn one_event_leads_to_different_states_cancelling_refunds_only_what_was_paid() {
    let mut draft = OrderMachine::new(STOCKED);
    assert_eq!(draft.send("cancel").unwrap(), "cancelled");
    assert_eq!(draft.ran, ["WriteAudit"]);

    let mut paid = OrderMachine::new(STOCKED);
    paid.send("pay").unwrap();
    assert_eq!(paid.send("cancel").unwrap(), "refunded");
    assert_eq!(paid.ran, ["WriteAudit", "SendReceipt", "WriteAudit", "RefundPayment"]);
}

const REVIEW: &str = r#"$extends: scripted-yaml/state-machine
states: [draft, open, merged, closed]
events:
  submit:
    from(draft): open
  comment:
    from(open): open
    do!: '"commented"'
  merge:
    from(open): merged
  close:
    from(*): closed
  reopen:
    from(closed): open
  _any:
    do!: if event = null then null else "saw " + event
enter:
  open!: '"enter " + to'
  _any!: '"entered"'
exit:
  open!: '"exit " + from'
"#;

#[derive(Deserialize)]
struct Review {
    to: String,
    allowed: Vec<String>,
    error: Option<String>,
    effects: Vec<String>,
}

fn review(state: &str, event: Option<&str>) -> Review {
    let document = ScrustedYaml::builder().build().unwrap().load_text(REVIEW, "pr.yml").unwrap();
    document.resolve_as(&vars! { state: state, event: event }, &ResolveOptions::default()).unwrap()
}

#[test]
fn jobs_come_as_exit_event_every_event_enter() {
    assert_eq!(review("open", Some("close")).effects, ["exit open", "saw close", "entered"]);
    assert_eq!(review("closed", Some("reopen")).effects, ["saw reopen", "enter open", "entered"]);
}

#[test]
fn an_event_to_the_same_state_runs_no_exit_and_no_enter() {
    let result = review("open", Some("comment"));
    assert_eq!(result.to, "open");
    assert_eq!(result.effects, ["commented", "saw comment"]);
}

#[test]
fn from_any_covers_every_state_that_is_not_final_but_the_target() {
    assert_eq!(review("draft", None).allowed, ["submit", "close"]);
    assert_eq!(review("closed", None).allowed, ["reopen"]);
    assert!(review("merged", None).allowed.is_empty());
    assert_eq!(review("merged", Some("close")).error.as_deref(), Some("Cannot close from merged"));
}

#[test]
fn a_formula_under_events_cannot_read_to() {
    let library = ScrustedYaml::builder().build().unwrap();
    let problems = library.validate_text(&REVIEW.replace(r#"do!: '"commented"'"#, "do!: to"), "pr.yml");
    assert!(problems.iter().any(|problem| problem.message.contains("reads itself")), "{problems:?}");
}

#[test]
fn validation_catches_an_undeclared_function() {
    let library = ScrustedYaml::builder().build().unwrap();
    let problems = library.validate_text(&FILE.replace("paid!: SendReceipt", "paid!: SendReciept"), "order-states.yml");
    assert!(problems[0].message.contains("unknown function \"SendReciept\""), "{problems:?}");
}

fn refused(changed: &str, message: &str) {
    assert_ne!(changed, FILE);
    let library = ScrustedYaml::builder().build().unwrap();
    let document = library.load_text(changed, "order-states.yml").unwrap();
    let options = ResolveOptions::default().functions(functions());
    let error = document.resolve(&vars! { order: STOCKED }, &options).unwrap_err();
    assert!(error.to_string().contains(message), "{error}");
}

#[test]
fn resolving_refuses_a_state_that_is_not_under_states() {
    refused(&FILE.replace("from(shipped): delivered", "from(shipped): delivred"), "An event leads to a state that is not under states");
    refused(&FILE.replace("from(paid): shipped", "from(payed): shipped"), "An event starts from a state that is not under states");
    refused(
        &FILE.replace("  refunded!: RefundPayment", "  refundd!: RefundPayment"),
        "enter and exit name a state that is not under states",
    );
}
