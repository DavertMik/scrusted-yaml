//! The command line (SPEC 9), on the files of scripted-yaml's `test/fixtures/cli` and examples.

use std::process::Command;

fn reference(path: &str) -> String {
    format!("{}/../../reference/scripted-yaml/{path}", env!("CARGO_MANIFEST_DIR"))
}

fn run(args: &[&str]) -> (i32, String, String) {
    let mut all: Vec<&str> = args.to_vec();
    if matches!(args.first(), Some(&"validate" | &"test" | &"resolve")) && args.iter().any(|a| a.contains("fixtures/cli")) {
        all.extend(["--markers", "sh"]);
    }
    let out = Command::new(env!("CARGO_BIN_EXE_scrusted-yaml")).args(&all).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).to_string(), String::from_utf8_lossy(&out.stderr).to_string())
}

#[test]
fn validate_prints_problems_and_fails_on_an_error() {
    let (code, out, err) = run(&["validate", &reference("test/fixtures/cli/good.yml")]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.starts_with("ok       "), "{out}");
    assert!(err.starts_with("scrusted-yaml "), "the name goes to stderr: {err}");
    let (code, out, _) = run(&["validate", &reference("test/fixtures/cli/bad.yml")]);
    assert_eq!(code, 1);
    assert!(out.starts_with("error    "), "{out}");
    let (code, out, _) = run(&["validate", &reference("test/fixtures/cli/warn.yml")]);
    assert_eq!(code, 0, "a warning alone does not fail: {out}");
    assert!(out.starts_with("warning  "), "{out}");
    let (code, _, _) = run(&["validate", "--strict", &reference("test/fixtures/cli/warn.yml")]);
    assert_eq!(code, 1);
}

#[test]
fn a_marker_is_known_only_when_it_is_named() {
    let file = reference("examples/pipelines/web-testing.yml");
    assert_eq!(run(&["validate", &file]).0, 1);
    assert_eq!(run(&["validate", &file, "--markers", "sh"]).0, 0);
}

#[test]
fn test_prints_pass_and_fail() {
    let (code, out, _) = run(&["test", &reference("test/fixtures/cli/tested.yml")]);
    assert_eq!(code, 0, "{out}");
    assert!(out.lines().all(|l| l.starts_with("pass     ")), "{out}");
    let (code, out, _) = run(&["test", &reference("test/fixtures/cli/failing.yml")]);
    assert_eq!(code, 1);
    assert!(out.contains("FAIL     "), "{out}");
    let (_, out, _) = run(&["test", &reference("test/fixtures/cli/good.yml")]);
    assert!(out.starts_with("no tests "), "{out}");
}

#[test]
fn resolve_prints_yaml_or_json() {
    let file = reference("examples/discounts.yml");
    let vars = format!("{}/tests/discounts-vars.yml", env!("CARGO_MANIFEST_DIR"));
    let (code, out, err) = run(&["resolve", &file, "--vars", &vars, "--json"]);
    assert_eq!(code, 0, "{err}");
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["to_pay"], 114);
    let (code, out, _) = run(&["resolve", &file, "--vars", &vars]);
    assert_eq!(code, 0);
    assert!(out.contains("to_pay: 114"), "{out}");
    let (code, _, err) = run(&["resolve", &file]);
    assert_eq!(code, 1);
    assert!(err.contains("missing required variables"), "{err}");
    let (code, out, _) = run(&["resolve", &reference("test/fixtures/cli/good.yml"), "--var", "NAME=x", "--json"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn merged_and_types_and_templates() {
    let (code, out, err) = run(&["merged", &reference("examples/pipelines/web-testing-smoke.yml"), "--markers", "sh"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("$base:"), "{out}");
    let (code, out, _) = run(&["types", &reference("examples/pipelines/web-testing.yml"), "--markers", "sh"]);
    assert_eq!(code, 0);
    assert!(out.contains("pub struct Stage {") && out.contains("pub enum Continue {"), "{out}");
    let (code, out, _) = run(&["templates"]);
    assert_eq!(code, 0);
    assert!(out.contains("scripted-yaml/state-machine"), "{out}");
    assert_eq!(run(&["nope"]).0, 2);
}
