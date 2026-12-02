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
    for file in ["fixed.yml", "shop.yml", "plans.yml", "base.yml", "patch.yml"] {
        let (code, out, _) = run(&["validate", "--strict", &examples("scrusted-yaml", file)]);
        assert_eq!(code, 0, "{file}: {out}");
    }
    let (code, out, _) = run(&["validate", "--strict", &examples("scrusted-yaml-convert", "pricing.yml")]);
    assert_eq!(code, 0, "{out}");
    for (skill, file) in [("scrusted-yaml", "shop.yml"), ("scrusted-yaml-convert", "pricing.yml")] {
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
