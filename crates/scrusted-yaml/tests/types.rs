//! Rust types from `$schema` (milestone 8): the generated code is kept beside this test, compiled
//! with it, and must deserialize the resolved file.

#[allow(dead_code)]
#[path = "types/web_testing.rs"]
mod web_testing;

use scrusted_yaml::{ResolveOptions, ScrustedYaml, files::DiskFiles, placeholder, vars};

fn library() -> ScrustedYaml {
    let f = placeholder("sh");
    ScrustedYaml::builder()
        .files(DiskFiles::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../reference/scripted-yaml/examples/pipelines")))
        .marker("sh", move |v| f(v))
        .build()
        .unwrap()
}

#[test]
fn generated_types_match_and_deserialize_the_result() {
    let doc = library().load("web-testing.yml").unwrap();
    let code = scrusted_yaml::types::rust_types(&doc).unwrap();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/types/web_testing.rs");
    if std::env::var("UPDATE_TYPES").is_ok() {
        std::fs::write(path, &code).unwrap();
    }
    assert_eq!(code, std::fs::read_to_string(path).unwrap(), "run with UPDATE_TYPES=1 to accept a change");
    let typed: web_testing::WebTesting =
        doc.resolve_as(&vars! { EXPLORBOT_URL: "https://staging.example.com" }, &ResolveOptions::default()).unwrap();
    assert_eq!(typed.name, scrusted_yaml::Value::from("web-testing"));
    let web_testing::Many::List(stages) = typed.stages else { panic!("stages are a list") };
    assert!(stages.iter().any(|s| s.id == scrusted_yaml::Value::from("explore")));
}
