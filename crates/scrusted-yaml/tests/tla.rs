//! A formal spec written as TLA+: `Model::tla` and `scrusted-yaml export tla`. A port of
//! scripted-yaml's `test/tla.test.ts`; the module and the configuration are the same bytes.

use scrusted_yaml::{ExportFailed, ResolveOptions, ScrustedYaml, TlaSpec, Vars, vars};

const CHECKOUT: &str = include_str!("fixtures/checkout.yml");
const STATE: &str = "$state:\n  n: { type: integer, default: 0 }\n  s: { default: a }\n  b: { default: true }\n";

fn tla_of(text: &str, file: &str, vars: Vars, name: Option<&str>) -> Result<TlaSpec, ExportFailed> {
    let document = ScrustedYaml::builder().build().unwrap().load_text(text, file).unwrap();
    document.model(&vars, &ResolveOptions::default()).unwrap().tla(name)
}

fn tla(text: &str) -> TlaSpec {
    tla_of(text, "checkout.yml", vars! {}, None).unwrap()
}

/// The translation of one formula that is true or false.
fn formula(source: &str) -> String {
    let quoted = serde_json::to_string(source).unwrap();
    let module = tla(&format!("{STATE}$invariants:\n  rule:\n    holds!: {quoted}\n")).module;
    let at = module.find("\nrule == ").expect("the rule") + "\nrule == ".len();
    module[at..].lines().next().unwrap().to_string()
}

fn failure(text: &str) -> String {
    tla_of(text, "checkout.yml", vars! {}, None).expect_err("it was exported").to_string()
}

#[test]
fn gives_a_name_a_module_and_a_configuration() {
    let spec = tla(CHECKOUT);
    assert_eq!(spec.name, "checkout");
    assert!(spec.module.starts_with("---- MODULE checkout ----\n"));
    assert!(spec.module.ends_with("\n====\n"));
    assert!(spec.config.contains("SPECIFICATION Spec\nINVARIANT TypeOK\nINVARIANT settled_once\nINVARIANT refund_needs_payment\n"));
    assert!(spec.config.contains("CHECK_DEADLOCK FALSE"));
}

/// The module scripted-yaml writes for `examples/checkout.yml`, byte for byte.
#[test]
fn the_module_of_the_example_is_what_scripted_yaml_writes() {
    let spec = tla(CHECKOUT);
    assert_eq!(
        spec.module,
        r#"---- MODULE checkout ----
\* Written by scripted-yaml from checkout.yml. Change that file, not this one.
EXTENDS Integers
VARIABLES status, settlements
vars == <<status, settlements>>

TypeOK == /\ status \in {"pending", "paid", "refunded"}
          /\ settlements \in 0..3

Init == /\ status = "pending"
        /\ settlements = 0

settle == /\ status = "pending"
          /\ status' = "paid"
          /\ settlements' = settlements + 1

refund == /\ status = "paid"
          /\ status' = "refunded"
          /\ UNCHANGED settlements

Next == settle \/ refund
Spec == Init /\ [][Next]_vars

\* A payment is settled at most once
settled_once == settlements <= 1

\* Only a settled payment is refunded
refund_needs_payment == status /= "refunded" \/ settlements > 0

====
"#
    );
    assert_eq!(
        spec.config,
        "SPECIFICATION Spec\nINVARIANT TypeOK\nINVARIANT settled_once\nINVARIANT refund_needs_payment\n\\* A state with no next action, such as the last one, is not a mistake.\nCHECK_DEADLOCK FALSE\n"
    );
}

#[test]
fn the_module_is_named_by_the_file_or_by_name() {
    assert_eq!(tla_of(CHECKOUT, "specs/order-states.yml", vars! {}, None).unwrap().name, "order_states");
    assert!(tla_of(CHECKOUT, "checkout.yml", vars! {}, Some("Pay")).unwrap().module.starts_with("---- MODULE Pay ----"));
    let wrong = tla_of(CHECKOUT, "checkout.yml", vars! {}, Some("my-pay")).unwrap_err();
    assert!(wrong.to_string().contains("cannot name a TLA+ module"), "{wrong}");
    assert!(TlaSpec::is_name("checkout") && !TlaSpec::is_name("Next") && !TlaSpec::is_name("WF_x") && !TlaSpec::is_name("1a"));
}

#[test]
fn formulas_are_translated_with_the_brackets_tla_needs() {
    let formulas = [
        (r#"state.s != "a" or state.n >= 0"#, r#"s /= "a" \/ n >= 0"#),
        ("state.b and (state.n = 1 or state.n = 2)", r"b /\ (n = 1 \/ n = 2)"),
        ("not(state.b) = (state.n < 1)", "(~b) = (n < 1)"),
        ("state.n - (1 - 2) * 3 = -1", "n - (1 - 2) * 3 = -1"),
        ("state.n - (1 + 2) > 0", "n - (1 + 2) > 0"),
        ("state.n between 0 and 3", r"0 <= n /\ n <= 3"),
        ("state.n in [1..3)", r"1 <= n /\ n < 3"),
        ("state.n between 3 and 0", r"0 <= n /\ n <= 3"),
        ("state.n in [0..state.n + 1]", r"(0 <= n /\ n <= n + 1) \/ (n + 1 <= n /\ n <= 0)"),
        (r#"state.s in ["a", "b"]"#, r#"s \in {"a", "b"}"#),
        ("(if state.b then 1 else 2) = state.n", "(IF b THEN 1 ELSE 2) = n"),
        ("state.n in (1, 2)", r"n \in {1, 2}"),
        ("state.n in [-1, 2]", r"n \in {-1, 2}"),
        ("-(state.n) = 2 * -state.n", "-n = 2 * (-n)"),
    ];
    for (source, written) in formulas {
        assert_eq!(formula(source), written, "{source}");
    }
}

#[test]
fn a_value_that_is_a_condition_is_kept_whole_after_the_prime() {
    let module = tla(&format!("{STATE}$actions:\n  go:\n    set:\n      b!: state.b and state.n = 0\n")).module;
    assert!(module.contains(r"b' = (b /\ n = 0)"), "{module}");
}

#[test]
fn vars_are_written_as_values_and_keys_and_functions_as_definitions_before_what_reads_them() {
    let text = "$vars:\n  limit: { default: 2 }\n$functions:\n  below(n)!: n < limits.top\n$state:\n  n: { type: integer, default: 0, min: 0 }\n$actions:\n  add:\n    when!: below(state.n)\n    set:\n      n!: state.n + 1\nlimits:\n  top!: vars.limit\n";
    let module = tla_of(text, "checkout.yml", vars! { limit: 5 }, None).unwrap().module;
    assert!(module.contains("limits_top == 5\n\nbelow(n_2) == n_2 < limits_top\n"), "{module}");
    assert!(module.contains("add == /\\ below(n)\n       /\\ n' = n + 1\n"), "{module}");
    assert!(module.contains("TypeOK == /\\ n \\in Int\n          /\\ n >= 0\n"), "{module}");
}

#[test]
fn a_name_tla_has_and_one_used_twice_get_a_number() {
    let spec = tla(&format!("{STATE}$actions:\n  Next: {{}}\n$invariants:\n  n:\n    holds!: state.n = 0\n"));
    assert!(spec.module.contains("Next_2 == UNCHANGED <<n, s, b>>\n\nNext == Next_2\n"), "{}", spec.module);
    assert!(spec.module.contains("n_2 == n = 0"));
    assert!(spec.config.contains("INVARIANT n_2"));
}

#[test]
fn refuses_what_tla_has_no_equal_for() {
    let refused: [(&str, String, &str); 8] = [
        ("a decimal", "$state:\n  n: { default: 0.5 }\n".into(), "0.5 is not a whole number"),
        ("a division", format!("{STATE}$actions:\n  go:\n    set:\n      n!: state.n / 2\n"), "divides"),
        ("null", format!("{STATE}$invariants:\n  r:\n    holds!: state.s != null\n"), "null has no equal in TLA+"),
        ("a list", "$state:\n  l: { default: [] }\n".into(), "a list or a map"),
        (
            "a built-in function",
            format!("{STATE}$invariants:\n  r:\n    holds!: lowercase(state.s) = \"a\"\n"),
            r#"the function "lowercase" is built into FEEL"#,
        ),
        ("text with {{ }}", format!("{STATE}$actions:\n  go:\n    set:\n      s: \"{{{{ state.s }}}}!\"\n"), "text with {{ }}"),
        ("two kinds compared", format!("{STATE}$invariants:\n  r:\n    holds!: state.s = 1\n"), "compares a text with a number"),
        (
            "a field that changes its kind",
            format!("{STATE}$actions:\n  go:\n    set:\n      s: 1\n"),
            "starts as a text and is set to a number",
        ),
    ];
    for (about, text, message) in refused {
        let found = failure(&text);
        assert!(found.contains(message), "{about}: {found}");
    }
}

#[test]
fn one_export_names_every_problem_with_its_line() {
    let error = tla_of("$state:\n  n: { default: 0.5 }\n  l: { default: [] }\n", "checkout.yml", vars! {}, None).unwrap_err();
    let lines: Vec<&str> = error.problems.iter().map(|p| p.file.as_str()).collect();
    assert_eq!(lines, ["checkout.yml", "checkout.yml"]);
    assert_eq!(error.problems.iter().map(|p| p.line).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(error.to_string().lines().map(|l| l.split("  ").next().unwrap()).collect::<Vec<_>>(), ["checkout.yml:2", "checkout.yml:3"]);
}
