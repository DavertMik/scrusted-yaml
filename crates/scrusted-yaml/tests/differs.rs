//! `differs/`: the cases where Scrusted-yaml answers otherwise on purpose (SPEC 2.3, 3.4, 3.8).
//! Each case holds both answers; this checks Scrusted-yaml's.

mod common;

use common::{from_tagged, same};
use scrusted_yaml::feel::{Budget, EvalOptions, Formula, MapEnv};
use scrusted_yaml::{MemoryFiles, Problem, ResolveOptions, ScrustedYaml, Severity, placeholder};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance")
}

fn library(case: &serde_json::Value) -> ScrustedYaml {
    let files = MemoryFiles::new();
    for (name, text) in case["files"].as_object().unwrap() {
        files.set(name.clone(), text.as_str().unwrap().to_string());
    }
    let mut builder = ScrustedYaml::builder().files(files);
    for marker in case["markers"].as_array().into_iter().flatten() {
        let f = placeholder(marker.as_str().unwrap());
        builder = builder.marker(marker.as_str().unwrap(), move |v| f(v));
    }
    builder.build().unwrap()
}

fn keys(problems: &[Problem]) -> Vec<(String, u32, String, Severity)> {
    let mut out: Vec<_> = problems.iter().map(|p| (p.file.clone(), p.line, p.key.clone(), p.severity)).collect();
    out.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    out
}

#[test]
fn differs() {
    let examples: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root().join("feel/examples.json")).unwrap()).unwrap();
    let context = from_tagged(&examples["context"]).as_map().cloned().unwrap();
    let mut failures = Vec::new();
    let mut count = 0;
    for entry in std::fs::read_dir(root().join("differs")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let case: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let want = &case["scrusted"];
        count += 1;
        if let Some(feel) = case["feel"].as_str() {
            let parsed = Formula::parse(feel);
            if let Some(refused) = want["refused"].as_str() {
                match parsed {
                    // the message names the formula where SPEC 3.8 writes `x`: compare up to the example
                    Err(e) if e.message.split('`').next() == refused.split('`').next() => {}
                    other => failures.push(format!("{name}: want refused \"{refused}\", got {other:?}")),
                }
                continue;
            }
            let mut names = context.clone();
            if let Some(data) = from_tagged(&case["data"]).as_map() {
                names.extend(data.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            let got = parsed
                .map_err(|e| e.message)
                .and_then(|f| f.evaluate(&MapEnv(names), &Budget::new(EvalOptions::default())).map_err(|e| e.message));
            match got {
                Ok(v) if same(&v, &want["result"]) => {}
                other => failures.push(format!("{name}: want {}, got {other:?}", want["result"])),
            }
            continue;
        }
        let lib = library(&case);
        let file = case["file"].as_str().unwrap();
        if let Some(problems) = want["problems"].as_array() {
            let expected: Vec<Problem> = problems
                .iter()
                .map(|p| Problem {
                    file: p["file"].as_str().unwrap_or("").into(),
                    line: p["line"].as_u64().unwrap_or(0) as u32,
                    column: 0,
                    key: p["key"].as_str().unwrap_or("").into(),
                    message: String::new(),
                    severity: if p["severity"] == "warning" { Severity::Warning } else { Severity::Error },
                })
                .collect();
            let got = lib.validate(file);
            let got_errors: Vec<Problem> =
                got.iter().filter(|p| expected.iter().any(|e| e.line == p.line && e.key == p.key)).cloned().collect();
            if keys(&got_errors) != keys(&expected) {
                failures.push(format!("{name}: want {:?}\n    got {got:?}", keys(&expected)));
            }
            continue;
        }
        let document = match lib.load(file) {
            Ok(d) => d,
            Err(e) => {
                failures.push(format!("{name}: does not load: {e}"));
                continue;
            }
        };
        let runs: Vec<(serde_json::Value, serde_json::Value)> = match want.get("results") {
            Some(list) => list.as_array().unwrap().iter().map(|r| (r["vars"].clone(), r["result"].clone())).collect(),
            None => vec![(case["vars"].clone(), want["result"].clone())],
        };
        for (vars, result) in runs {
            let vars = from_tagged(&vars).as_map().cloned().unwrap_or_default();
            match document.resolve(&vars, &ResolveOptions::default()) {
                Ok(v) if same(&v, &result) => {}
                other => failures.push(format!("{name}: want {result}, got {other:?}")),
            }
        }
    }
    assert!(failures.is_empty(), "{} of {count} fail:\n{}", failures.len(), failures.join("\n"));
}
