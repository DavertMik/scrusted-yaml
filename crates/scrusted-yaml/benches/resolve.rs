//! The performance targets of SPEC 8.

use criterion::{Criterion, criterion_group, criterion_main};
use scrusted_yaml::{MemoryFiles, ResolveOptions, ScrustedYaml, vars};
use std::hint::black_box;

const RATE_LIMITS: &str = "$vars:\n  plan: { default: free }\n  route: { default: api }\nper_minute!: if vars.plan = \"pro\" then 600 else if vars.plan = \"team\" then 300 else 60\nper_day!: if vars.plan = \"free\" then 1000 else null\nbucket: \"{{ vars.route }}-{{ vars.plan }}\"\n";

fn signup() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../reference/scripted-yaml/examples/signup.yml")).unwrap()
}

/// A file of 300 lines: 30 stages of ten lines, with formulas and text.
fn big_file() -> String {
    let mut text = String::from(
        "$vars:\n  CI: { optional: true }\nprerequisites:\n  ci:\n    $value!: vars.CI != null\n    message: Not on CI.\nstages:\n",
    );
    for i in 0..30 {
        text.push_str(&format!(
            "  - id: stage{i}\n    title: Stage {i}\n    when!: prerequisites.ci and {i} > 3\n    task: Run stage {i} on {{{{ vars.CI }}}}\n    timeout: 10m\n    retries!: if {i} > 10 then 3 else 1\n    tags: [a, b, c]\n    owner: team-{i}\n    note: Plain text {i}\n    order!: {i} * 2\n"
        ));
    }
    text
}

fn benches(c: &mut Criterion) {
    let lib = ScrustedYaml::builder()
        .files(MemoryFiles::from_pairs([("rate-limits.yml", RATE_LIMITS.to_string()), ("signup.yml", signup()), ("big.yml", big_file())]))
        .build()
        .unwrap();
    let limits = lib.load("rate-limits.yml").unwrap();
    let options = ResolveOptions::default();
    let vars = vars! { plan: "team", route: "web" };
    c.bench_function("resolve rate-limits.yml", |b| b.iter(|| black_box(limits.resolve(&vars, &options).unwrap())));

    let form = lib.load("signup.yml").unwrap();
    let values = vars! { values: serde_json::json!({ "email": "a@b.c", "password": "secret123", "confirm": "secret12", "age": 17, "plan": "team" }) };
    form.resolve(&values, &options).unwrap();
    c.bench_function("resolve the forms template with 6 fields", |b| b.iter(|| black_box(form.resolve(&values, &options).unwrap())));

    let big = big_file();
    assert!(big.lines().count() >= 300);
    c.bench_function("load and validate a 300-line file", |b| b.iter(|| black_box(lib.load_text(&big, "big.yml").unwrap())));

    #[cfg(feature = "live")]
    {
        let live = lib.live().unwrap();
        c.bench_function("snapshot()", |b| b.iter(|| black_box(live.snapshot())));
        live.stop();
    }
}

criterion_group!(group, benches);
criterion_main!(group);
