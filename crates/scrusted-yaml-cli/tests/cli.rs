//! The command line (SPEC 9), on the files of scripted-yaml's `test/fixtures/cli` and examples.

use std::process::Command;

/// A file of `tests/fixtures`, taken from scripted-yaml 0.3.0 (`test/fixtures/cli`, `examples/`).
fn fixture(path: &str) -> String {
    format!("{}/tests/fixtures/{path}", env!("CARGO_MANIFEST_DIR"))
}

fn run(args: &[&str]) -> (i32, String, String) {
    let mut all: Vec<&str> = args.to_vec();
    if matches!(args.first(), Some(&"validate" | &"test" | &"resolve"))
        && !args.iter().any(|a| a.contains("pipelines/") || a.contains("discounts"))
    {
        all.extend(["--markers", "sh"]);
    }
    let out = Command::new(env!("CARGO_BIN_EXE_scrusted-yaml")).args(&all).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).to_string(), String::from_utf8_lossy(&out.stderr).to_string())
}

#[test]
fn validate_prints_problems_and_fails_on_an_error() {
    let (code, out, err) = run(&["validate", &fixture("good.yml")]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.starts_with("ok       "), "{out}");
    assert!(err.starts_with("scrusted-yaml "), "the name goes to stderr: {err}");
    let (code, out, _) = run(&["validate", &fixture("bad.yml")]);
    assert_eq!(code, 1);
    assert!(out.starts_with("error    "), "{out}");
    let (code, out, _) = run(&["validate", &fixture("warn.yml")]);
    assert_eq!(code, 0, "a warning alone does not fail: {out}");
    assert!(out.starts_with("warning  "), "{out}");
    let (code, _, _) = run(&["validate", "--strict", &fixture("warn.yml")]);
    assert_eq!(code, 1);
}

#[test]
fn a_marker_is_known_only_when_it_is_named() {
    let file = fixture("pipelines/web-testing.yml");
    assert_eq!(run(&["validate", &file]).0, 1);
    assert_eq!(run(&["validate", &file, "--markers", "sh"]).0, 0);
}

#[test]
fn test_prints_pass_and_fail() {
    let (code, out, _) = run(&["test", &fixture("tested.yml")]);
    assert_eq!(code, 0, "{out}");
    assert!(out.lines().all(|l| l.starts_with("pass     ")), "{out}");
    let (code, out, _) = run(&["test", &fixture("failing.yml")]);
    assert_eq!(code, 1);
    assert!(out.contains("FAIL     "), "{out}");
    let (_, out, _) = run(&["test", &fixture("good.yml")]);
    assert!(out.starts_with("no tests "), "{out}");
}

#[test]
fn resolve_prints_yaml_or_json() {
    let file = fixture("discounts.yml");
    let vars = fixture("discounts-vars.yml");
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
    let (code, out, _) = run(&["resolve", &fixture("good.yml"), "--var", "NAME=x", "--json"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn merged_and_types_and_templates() {
    let (code, out, err) = run(&["merged", &fixture("pipelines/web-testing-smoke.yml"), "--markers", "sh"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("$base:"), "{out}");
    let (code, out, _) = run(&["types", &fixture("pipelines/web-testing.yml"), "--markers", "sh"]);
    assert_eq!(code, 0);
    assert!(out.contains("pub struct Stage {") && out.contains("pub enum Continue {"), "{out}");
    let (code, out, _) = run(&["templates"]);
    assert_eq!(code, 0);
    assert!(out.contains("scripted-yaml/state-machine"), "{out}");
    assert_eq!(run(&["nope"]).0, 2);
}

#[test]
fn skill_prints_every_skill() {
    let (code, out, _) = run(&["skill"]);
    assert_eq!(code, 0, "{out}");
    for name in ["scrusted-yaml", "scrusted-yaml-convert", "scrusted-yaml-ui"] {
        assert!(out.contains(&format!("name: {name}\n")), "{name} missing");
    }
}

#[test]
fn skill_install_writes_both_agent_folders_with_examples() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_scrusted-yaml")).args(["skill", "--install"]).current_dir(dir.path()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.starts_with("installed ")).count(), 6);
    for agents in [".claude/skills", ".agents/skills"] {
        let skill = dir.path().join(agents).join("scrusted-yaml");
        assert!(skill.join("SKILL.md").is_file());
        assert!(skill.join("examples/shop.yml").is_file());
    }
    let (code, _, err) = run(&["skill", "--install", "elsewhere"]);
    assert_eq!(code, 2, "an unknown scope is a usage error: {err}");
}

/// Every example a skill quotes is checked: the files that should be valid are, the tests pass,
/// and the mistakes file gives the messages the skill prints.
#[test]
fn skill_examples_are_what_the_skills_say() {
    let examples = |skill: &str, file: &str| format!("{}/skills/{skill}/examples/{file}", env!("CARGO_MANIFEST_DIR"));
    for file in ["fixed.yml", "shop.yml", "plans.yml", "base.yml", "patch.yml", "card.yml", "card-wrong.yml", "checkout.yml"] {
        let (code, out, _) = run(&["validate", "--strict", &examples("scrusted-yaml", file)]);
        assert_eq!(code, 0, "{file}: {out}");
    }
    let (code, out, _) = run(&["validate", "--strict", &examples("scrusted-yaml-convert", "pricing.yml")]);
    assert_eq!(code, 0, "{out}");
    for (skill, file) in [
        ("scrusted-yaml", "shop.yml"),
        ("scrusted-yaml", "card.yml"),
        ("scrusted-yaml", "checkout.yml"),
        ("scrusted-yaml-convert", "pricing.yml"),
    ] {
        let (code, out, _) = run(&["test", &examples(skill, file)]);
        assert_eq!(code, 0, "{out}");
        assert!(!out.contains("FAIL"), "{out}");
    }
    let skill = std::fs::read_to_string(examples("scrusted-yaml", "../SKILL.md")).unwrap();
    for (file, lines) in [("mistakes.yml", 8), ("plans-wrong.yml", 3)] {
        let (code, out, _) = run(&["validate", &examples("scrusted-yaml", file)]);
        assert_eq!(code, 1, "{file}");
        assert_eq!(out.lines().count(), lines, "{out}");
        for line in out.lines() {
            let short = line.replace(&examples("scrusted-yaml", ""), "");
            assert!(skill.contains(&short), "the skill does not show: {short}");
        }
    }
}

/// The output a skill shows is what the command prints, line for line.
#[test]
fn skill_outputs_of_properties_and_formal_specs_are_what_test_prints() {
    let examples = |file: &str| format!("{}/skills/scrusted-yaml/examples/{file}", env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(examples(file)).unwrap();
    for (example, skill, code) in [("card-wrong.yml", "../properties.md", 1), ("checkout.yml", "../formal-specs.md", 0)] {
        let (exit, out, _) = run(&["test", &examples(example)]);
        assert_eq!(exit, code, "{out}");
        let shown = out.replace(&examples(""), "");
        assert!(read(skill).contains(&shown), "{skill} does not show:\n{shown}");
        assert!(read(skill).contains(read(example).trim_end()), "{skill} does not show {example} as it is");
    }
}

fn checkout() -> String {
    format!("{}/../scrusted-yaml/tests/fixtures/checkout.yml", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn test_counts_the_states_of_a_formal_spec_and_the_cases_of_a_property() {
    let (code, out, _) = run(&["test", &checkout()]);
    assert_eq!(code, 0, "{out}");
    let lines: Vec<String> = out.lines().map(|l| l.replace(&checkout(), "checkout.yml")).collect();
    assert_eq!(
        lines,
        [
            "pass     checkout.yml  A payment is settled at most once (3 states)",
            "pass     checkout.yml  Only a settled payment is refunded (3 states)",
            "pass     checkout.yml  Every action can happen and keeps to $state (3 states)",
        ]
    );
    let dir = tempfile::tempdir().unwrap();
    let careless = dir.path().join("checkout.yml");
    let text =
        std::fs::read_to_string(checkout()).unwrap().replace(r#"when!: state.status = "pending""#, r#"when!: state.status != "refunded""#);
    std::fs::write(&careless, text).unwrap();
    let (code, out, _) = run(&["test", careless.to_str().unwrap()]);
    assert_eq!(code, 1);
    let out = out.replace(careless.to_str().unwrap(), "checkout.yml");
    assert_eq!(
        out,
        "FAIL     checkout.yml  A payment is settled at most once (7 states)\n           does not hold: state.settlements <= 1\n           shortest way there: settle -> settle\n           state: {\"status\":\"paid\",\"settlements\":2}\npass     checkout.yml  Only a settled payment is refunded (7 states)\npass     checkout.yml  Every action can happen and keeps to $state (7 states)\n"
    );
}

fn export(args: &[&str], dir: &std::path::Path) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_scrusted-yaml")).args(args).current_dir(dir).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).to_string(), String::from_utf8_lossy(&out.stderr).to_string())
}

#[test]
fn export_tla_prints_the_module_and_the_configuration_or_writes_both() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(checkout(), dir.path().join("checkout.yml")).unwrap();
    let (code, out, _) = export(&["export", "tla", "checkout.yml"], dir.path());
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("---- MODULE checkout ----\n"), "{out}");
    assert!(
        out.contains("====\n\nSave the module as checkout.tla, and this as checkout.cfg beside it, for TLC:\n\nSPECIFICATION Spec\n"),
        "{out}"
    );
    assert!(out.ends_with("CHECK_DEADLOCK FALSE\n"), "{out}");

    let (code, out, _) = export(&["export", "tla", "checkout.yml", "--out", "specs/deep/Pay.tla"], dir.path());
    assert_eq!(code, 0, "{out}");
    assert_eq!(out, "wrote    specs/deep/Pay.tla\nwrote    specs/deep/Pay.cfg\n");
    let module = std::fs::read_to_string(dir.path().join("specs/deep/Pay.tla")).unwrap();
    assert!(module.starts_with("---- MODULE Pay ----\n"));
    assert!(std::fs::read_to_string(dir.path().join("specs/deep/Pay.cfg")).unwrap().starts_with("SPECIFICATION Spec\n"));
}

#[test]
fn export_refuses_what_it_cannot_write() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(checkout(), dir.path().join("checkout.yml")).unwrap();
    std::fs::write(dir.path().join("plain.yml"), "a: 1\n").unwrap();
    std::fs::write(dir.path().join("half.yml"), "$state:\n  n: { default: 0.5 }\n").unwrap();
    let usage = [
        (vec!["export"], "export needs a format: tla"),
        (vec!["export", "quint", "checkout.yml"], "export does not know the format \"quint\"; it writes tla"),
        (vec!["export", "tla"], "export tla takes one file"),
        (vec!["export", "tla", "checkout.yml", "plain.yml"], "export tla takes one file"),
        (
            vec!["export", "tla", "checkout.yml", "--out", "my-pay.tla"],
            "--out names a .tla file with letters, digits and _, starting with a letter: TLA+ names the module by its file; not \"my-pay.tla\"",
        ),
    ];
    for (args, message) in usage {
        let (code, out, err) = export(&args, dir.path());
        assert_eq!(code, 2, "{args:?}: {out}{err}");
        assert!(err.contains(&format!("error: {message}\n")), "{args:?}: {err}");
    }
    let (code, out, err) = export(&["export", "tla", "plain.yml", "--out", "plain.tla"], dir.path());
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.ends_with("\nerror    plain.yml  plain.yml has no $state, so it has no model\n"), "{err}");
    assert!(!dir.path().join("plain.tla").exists());
    let (code, _, err) = export(&["export", "tla", "half.yml"], dir.path());
    assert_eq!(code, 1);
    assert!(err.contains("\nerror    half.yml:2  $state.n  "), "{err}");
}
