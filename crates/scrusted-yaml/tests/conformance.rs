//! The `files/` and `problems/` cases of the conformance suite (SPEC 11).

mod common;

use common::{from_tagged, same};
use scrusted_yaml::{Document, MemoryFiles, Problem, ResolveOptions, ScrustedYaml, Severity, Value, placeholder};
use std::path::PathBuf;

fn folder(name: &str) -> Vec<(String, serde_json::Value)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance").join(name);
    let mut out: Vec<(String, serde_json::Value)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| {
            let text = std::fs::read_to_string(e.path()).unwrap();
            (e.file_name().to_string_lossy().to_string(), serde_json::from_str(&text).unwrap())
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn library(case: &serde_json::Value) -> ScrustedYaml {
    let files = MemoryFiles::new();
    for (name, text) in case["files"].as_object().unwrap() {
        if !name.starts_with("scripted-yaml/") {
            files.set(name.clone(), text.as_str().unwrap().to_string());
        }
    }
    let mut builder = ScrustedYaml::builder().files(files).strict(case["strict"].as_bool().unwrap_or(false));
    let computed: Vec<String> = case["computed"].as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_string()).collect();
    for marker in case["markers"].as_array().unwrap() {
        let name = marker.as_str().unwrap();
        let f = placeholder(name);
        builder = if computed.iter().any(|c| c == name) {
            builder.computed_marker(name, move |v| f(v))
        } else {
            builder.marker(name, move |v| f(v))
        };
    }
    for name in &computed {
        if !case["markers"].as_array().unwrap().iter().any(|m| m.as_str() == Some(name)) {
            let f = placeholder(name);
            builder = builder.computed_marker(name, move |v| f(v));
        }
    }
    builder.build().unwrap()
}

type Key = (String, u32, String, Severity);

fn keys(problems: &[Problem]) -> Vec<Key> {
    let mut out: Vec<Key> = problems.iter().map(|p| (p.file.clone(), p.line, p.key.clone(), p.severity)).collect();
    out.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    out
}

fn expected_keys(list: &serde_json::Value) -> Vec<Key> {
    let problems: Vec<Problem> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Problem {
            file: p["file"].as_str().unwrap().into(),
            line: p["line"].as_u64().unwrap_or(0) as u32,
            column: 0,
            key: p["key"].as_str().unwrap_or("").into(),
            message: p["message"].as_str().unwrap_or("").into(),
            severity: if p["severity"] == "warning" { Severity::Warning } else { Severity::Error },
        })
        .collect();
    keys(&problems)
}

fn show(problems: &[Problem]) -> String {
    problems.iter().map(|p| format!("      {} {}", p.severity, p)).collect::<Vec<_>>().join("\n")
}

fn vars(case: &serde_json::Value) -> scrusted_yaml::Map {
    from_tagged(&case["vars"]).as_map().cloned().unwrap_or_default()
}

fn load(lib: &ScrustedYaml, file: &str) -> Result<Document, Vec<Problem>> {
    lib.load(file).map_err(|e| e.problems().to_vec())
}

#[test]
fn files() {
    let mut failures = Vec::new();
    let cases = folder("files");
    for (name, case) in &cases {
        let lib = library(case);
        let file = case["file"].as_str().unwrap();
        let problems = lib.validate(file);
        if keys(&problems) != expected_keys(&case["problems"]) {
            failures.push(format!("{name}: problems\n    want {:?}\n    got\n{}", expected_keys(&case["problems"]), show(&problems)));
            continue;
        }
        let document = match load(&lib, file) {
            Ok(d) => d,
            Err(p) => {
                failures.push(format!("{name}: does not load\n{}", show(&p)));
                continue;
            }
        };
        let resolved = document.resolve(&vars(case), &ResolveOptions::default());
        match (resolved, case.get("result"), case.get("resolveError")) {
            (Ok(v), Some(want), _) => {
                if !same(&v, want) {
                    failures.push(format!("{name}: result\n    want {want}\n    got  {}", scrusted_yaml::feel::json::to_json(&v)));
                }
            }
            (Err(e), _, Some(want)) => {
                let want_keys = expected_keys(want);
                if keys(&e.problems)[..1.min(e.problems.len())] != want_keys[..1.min(want_keys.len())] {
                    failures.push(format!("{name}: resolve error\n    want {want}\n    got\n{}", show(&e.problems)));
                }
            }
            (Ok(v), None, Some(want)) => {
                failures.push(format!("{name}: resolves to {} but should fail with {want}", scrusted_yaml::feel::json::to_json(&v)))
            }
            (Err(e), Some(_), _) => failures.push(format!("{name}: resolve fails\n{}", show(&e.problems))),
            _ => {}
        }
        if let Some(tests) = case.get("tests") {
            let got = document.test(&ResolveOptions::default());
            let want: Vec<bool> = tests.as_array().unwrap().iter().map(|t| t["passed"].as_bool().unwrap()).collect();
            let have: Vec<bool> = got.iter().map(|t| t.passed()).collect();
            if want != have {
                failures.push(format!("{name}: tests\n    want {want:?}\n    got  {:?}", got));
            }
        }
        if let Some(merged) = case.get("merged")
            && !same(&document.merged(), merged)
        {
            failures
                .push(format!("{name}: merged\n    want {merged}\n    got  {}", scrusted_yaml::feel::json::to_json(&document.merged())));
        }
    }
    if let Ok(path) = std::env::var("FILES_FAILURES") {
        std::fs::write(path, failures.join("\n")).unwrap();
    }
    assert!(failures.is_empty(), "{} of {} fail:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

#[test]
fn problems() {
    let mut failures = Vec::new();
    let cases = folder("problems");
    for (name, case) in &cases {
        let lib = library(case);
        let file = case["file"].as_str().unwrap();
        let want = expected_keys(&case["problems"]);
        let got: Vec<Problem> = match case["stage"].as_str().unwrap() {
            "validate" => lib.validate(file),
            "load" => match load(&lib, file) {
                Ok(_) => Vec::new(),
                Err(p) => p,
            },
            _ => match load(&lib, file) {
                Err(p) => p,
                Ok(d) => match d.resolve(&vars(case), &ResolveOptions::default()) {
                    Ok(_) => Vec::new(),
                    Err(e) => e.problems,
                },
            },
        };
        if keys(&got) != want {
            failures.push(format!("{name} ({}): \n    want {want:?}\n    got\n{}", case["stage"], show(&got)));
        }
    }
    if let Ok(path) = std::env::var("PROBLEMS_FAILURES") {
        std::fs::write(path, failures.join("\n")).unwrap();
    }
    assert!(failures.is_empty(), "{} of {} fail:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

#[allow(dead_code)]
fn unused(_: Value) {}
