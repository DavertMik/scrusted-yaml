//! `$tests` properties: `holds!` and `for` (SPEC 4.8), and `values` in `$vars`. A port of the
//! "$tests: holds! and for" tests of scripted-yaml's `test/files.test.ts`.

use scrusted_yaml::{CaseUnit, ResolveOptions, ScrustedYaml, TestResult, vars};

const CARD: &str = "
$vars:
  added: { default: false }
  needs_auth: { default: false }
  busy: { default: false }
  plan: { default: free, values: [free, pro, team] }
  name: { default: \"\" }
actions:
  - id: sign_in
    $if!: vars.added and vars.needs_auth
  - id: connected
    $if!: vars.added
  - id: connect
    disabled!: vars.busy
reports!: vars.plan != \"free\"
title!: if vars.name = null then \"Service\" else vars.name
";

fn run(tests: &str) -> Vec<TestResult> {
    test_file(&format!("{CARD}$tests:\n{tests}"), "card.yml")
}

fn test_file(text: &str, file: &str) -> Vec<TestResult> {
    ScrustedYaml::builder().build().unwrap().load_text(text, file).unwrap().test(&ResolveOptions::default())
}

fn passed_and_cases(result: &TestResult) -> (bool, usize) {
    (result.passed(), result.cases)
}

#[test]
fn holds_is_a_formula_that_must_be_true_and_without_for_it_is_one_case() {
    let results = run("  - { about: ok, holds!: 'actions[-1].id = \"connect\"' }\n  - { about: wrong, holds!: count(actions) = 2 }\n");
    assert_eq!(passed_and_cases(&results[0]), (true, 1));
    assert_eq!(results[0].unit, CaseUnit::Cases);
    assert_eq!(results[1].failures, ["does not hold: count(actions) = 2"]);
}

#[test]
fn for_all_tries_every_value_of_the_variables_the_formula_reads_and_only_those() {
    let results = run(
        "  - { about: a, for: all, holds!: 'actions[-1].id = \"connect\"' }\n  - { about: b, for: all, holds!: 'reports = (vars.plan in [\"pro\", \"team\"])' }\n",
    );
    assert_eq!(passed_and_cases(&results[0]), (true, 8));
    assert_eq!(passed_and_cases(&results[1]), (true, 3));
}

#[test]
fn a_failure_shows_the_case_with_the_fewest_changes_from_the_defaults_as_a_test_line() {
    let results =
        run("  - { about: Connected comes first once added, for: all, holds!: 'not(vars.added) or actions[1].id = \"connected\"' }\n");
    let result = &results[0];
    assert!(!result.passed());
    assert!(result.failures[0].starts_with("does not hold"));
    assert!(result.failures.last().unwrap().contains("vars: { added: true, needs_auth: true }"), "{:?}", result.failures);
    assert_eq!(
        result.failures.last().unwrap(),
        "  - { about: Connected comes first once added, vars: { added: true, needs_auth: true }, expect: { actions: [ { id: sign_in }, { id: connected }, { id: connect, disabled: false } ] } }"
    );
}

#[test]
fn for_names_variables_or_gives_their_values_and_the_vars_of_the_test_stay_fixed() {
    let results = run(
        "  - { about: a, vars: { added: true }, for: [needs_auth], holds!: count(actions) >= 2 }\n  - { about: b, for: { name: [Jira, GitHub] }, holds!: title != \"Service\" }\n",
    );
    assert_eq!(passed_and_cases(&results[0]), (true, 2));
    assert_eq!(passed_and_cases(&results[1]), (true, 2));
}

#[test]
fn text_tries_empty_and_a_word_and_expect_works_with_for_too() {
    let results = run("  - { about: a, for: [name], expect: { actions.connect.disabled: false } }\n");
    assert_eq!(passed_and_cases(&results[0]), (true, 2));
}

#[test]
fn a_variable_with_nothing_to_try_or_no_variable_at_all_is_a_failure_that_says_what_to_write() {
    let text = "$vars:\n  cart: {}\nx!: vars.cart\n$tests:\n  - { for: [cart], holds!: true }\n  - { for: [nope], holds!: true }\n";
    let results = test_file(text, "x.yml");
    assert!(results[0].failures[0].contains("give it values: [...]"), "{:?}", results[0].failures);
    assert!(results[1].failures[0].contains("\"nope\" is not a variable"), "{:?}", results[1].failures);
}

#[test]
fn holds_that_is_not_a_boolean_fails() {
    let results = run("  - { holds!: count(actions) }\n");
    assert_eq!(results[0].failures, ["holds! must be true or false; it is 1"]);
    assert_eq!(results[0].about, "test 1");
}

#[test]
fn values_also_checks_what_the_application_passes() {
    let document = ScrustedYaml::builder().build().unwrap().load_text(CARD, "card.yml").unwrap();
    let error = document.resolve(&vars! { plan: "gold" }, &ResolveOptions::default()).unwrap_err();
    assert!(error.to_string().contains(r#"variable "plan" is one of "free", "pro", "team"; it is "gold""#), "{error}");
}

#[test]
fn too_many_combinations_and_a_wrong_for_are_failures() {
    let results = run(
        "  - { about: bad for, for: some, holds!: true }\n  - { about: many, for: { a: [1,2,3,4,5,6,7,8,9,10], b: [1,2,3,4,5,6,7,8,9,10], c: [1,2,3,4,5,6,7,8,9,10], d: [1,2,3,4,5,6,7,8,9,10], e: [1, 2] }, holds!: true }\n",
    );
    assert_eq!(results[0].failures, ["for is all, a list of variable names, or a map of names to the values to try"]);
    assert_eq!(results[1].failures, ["for: 20000 combinations of a, b, c, d, e; name fewer variables"]);
    assert_eq!(results[1].cases, 0);
}

#[test]
fn a_counterexample_quotes_text_where_yaml_would_read_it_otherwise() {
    let results = run(
        "  - { about: name, for: { name: ['a, b'] }, holds!: 'title = \"Service\"' }\n  - { about: number, for: { name: ['123'] }, holds!: 'title = \"Service\"' }\n",
    );
    assert!(results[0].failures.last().unwrap().contains(r#"vars: { name: "a, b" }"#), "{:?}", results[0].failures);
    assert!(
        results[1].failures.last().unwrap().contains(r#"vars: { name: "123" }, expect: { title: "123" }"#),
        "{:?}",
        results[1].failures
    );
}

const ACCESS: &str = include_str!("fixtures/access.yml");

#[test]
fn the_access_example_passes_each_property_over_the_cases_it_reads() {
    let results = test_file(ACCESS, "access.yml");
    assert_eq!(
        results.iter().map(passed_and_cases).collect::<Vec<_>>(),
        [(true, 1), (true, 1), (true, 9), (true, 18), (true, 18), (true, 18)]
    );
}
