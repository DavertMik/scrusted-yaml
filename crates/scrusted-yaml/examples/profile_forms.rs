//! Resolves the forms template many times, for a profiler.
use scrusted_yaml::{MemoryFiles, ResolveOptions, ScrustedYaml, vars};

fn main() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../reference/scripted-yaml/examples/signup.yml")).unwrap();
    let lib = ScrustedYaml::builder().files(MemoryFiles::from_pairs([("signup.yml", text)])).build().unwrap();
    let form = lib.load("signup.yml").unwrap();
    let values = vars! { values: serde_json::json!({ "email": "a@b.c", "password": "secret123", "confirm": "secret12", "age": 17, "plan": "team" }) };
    for _ in 0..200 {
        std::hint::black_box(form.resolve(&values, &ResolveOptions::default()).unwrap());
    }
}
