//! The Rust API (SPEC 5): serde in and out, markers, host functions, limits, and edge cases of
//! scripted-yaml's `test/edge.test.ts` and `test/core.test.ts` that are about the API.

use scrusted_yaml::feel::{HostError, HostValue, Limits};
use scrusted_yaml::{Data, Functions, Marked, MarkerOutput, MemoryFiles, ResolveOptions, ScrustedYaml, Value, Vars, vars};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn library() -> ScrustedYaml {
    ScrustedYaml::builder().build().unwrap()
}

fn resolve(text: &str, vars: Vars) -> Result<Value, String> {
    let doc = library().load_text(text, "x.yml").map_err(|e| e.to_string())?;
    doc.resolve(&vars, &ResolveOptions::default()).map_err(|e| e.to_string())
}

fn json(v: &Value) -> serde_json::Value {
    serde_json::to_value(v).unwrap()
}

#[test]
fn the_library_and_documents_are_send_and_sync() {
    fn check<T: Send + Sync + Clone>() {}
    check::<ScrustedYaml>();
    check::<scrusted_yaml::Document>();
}

#[test]
fn variables_come_from_serde() {
    #[derive(Serialize)]
    struct Team {
        plan: Plan,
        seats: u32,
        domain: Option<String>,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "lowercase")]
    enum Plan {
        Pro,
    }
    let text = "$vars:\n  plan: {}\n  seats: { type: number }\n  domain: { optional: true }\nlimit!: if vars.plan = \"pro\" then vars.seats * 10 else 1\nhas_domain!: vars.domain != null\n";
    let vars = Vars::from_serialize(&Team { plan: Plan::Pro, seats: 3, domain: None }).unwrap();
    assert_eq!(json(&resolve(text, vars).unwrap()), serde_json::json!({ "limit": 30, "has_domain": false }));
    let vars = vars! { plan: "free", seats: 1, domain: "x.io" };
    assert_eq!(json(&resolve(text, vars).unwrap()), serde_json::json!({ "limit": 1, "has_domain": true }));
}

#[test]
fn results_deserialize_into_types() {
    #[derive(Deserialize, Debug, PartialEq)]
    struct Limits {
        per_minute: u32,
        per_day: Option<u32>,
        bucket: String,
        discount: Discount,
        ratio: f64,
        price: rust_decimal::Decimal,
    }
    #[derive(Deserialize, Debug, PartialEq)]
    struct Discount {
        #[serde(rename = "$value")]
        value: u32,
        note: String,
    }
    let text =
        "per_minute!: 60 * 2\nper_day!: null\nbucket: api\ndiscount:\n  $value!: 5\n  note: five\nratio!: 1 / 4\nprice!: 0.1 + 0.2\n";
    let doc = library().load_text(text, "x.yml").unwrap();
    let limits: Limits = doc.resolve_as(&vars! {}, &ResolveOptions::default()).unwrap();
    assert_eq!(limits.per_minute, 120);
    assert_eq!(limits.per_day, None);
    assert_eq!(limits.discount, Discount { value: 5, note: "five".into() });
    assert_eq!(limits.ratio, 0.25);
    assert_eq!(limits.price.to_string(), "0.3");
    let wrong: Result<Vec<u8>, _> = doc.resolve_as(&vars! {}, &ResolveOptions::default());
    assert!(wrong.is_err());
}

#[derive(Debug)]
struct Job {
    name: String,
    asked: Arc<AtomicUsize>,
}

impl HostValue for Job {
    fn read(&self) -> Result<Value, HostError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.name.contains("explode") {
            return Err(HostError::new("cannot run"));
        }
        Ok(Value::from(if self.name.contains("fail") { "0" } else { "1" }))
    }
}

fn with_jobs(asked: Arc<AtomicUsize>) -> ScrustedYaml {
    ScrustedYaml::builder()
        .marker("job", move |source: &Value| Ok(MarkerOutput::Host(Arc::new(Job { name: source.to_text(), asked: asked.clone() }))))
        .build()
        .unwrap()
}

#[test]
fn a_marked_value_is_read_once_and_kept_by_type() {
    let asked = Arc::new(AtomicUsize::new(0));
    let doc = with_jobs(asked.clone())
        .load_text("check!job: ls\na!: check\nb!: not(check)\nc: \"{{ check }}\"\nrun!job: deploy\n", "x.yml")
        .unwrap();
    let value = doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap();
    let map = value.as_map().unwrap();
    assert_eq!(map["a"], Value::Bool(true));
    assert_eq!(map["b"], Value::Bool(false));
    assert_eq!(map["c"], Value::from("true"));
    assert_eq!(map["check"], Value::Bool(true), "a value a formula read holds what was read");
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    #[derive(Deserialize)]
    struct Out {
        run: Marked<Job>,
    }
    let out: Out = doc.resolve_as(&vars! {}, &ResolveOptions::default()).unwrap();
    assert_eq!(out.run.name, "deploy");
}

#[test]
fn a_marked_value_that_fails_to_read_names_the_key() {
    let doc = with_jobs(Arc::new(AtomicUsize::new(0))).load_text("check!job: explode\nok!: check\n", "x.yml").unwrap();
    let error = doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap_err();
    assert_eq!(error.key(), "check!job");
    assert!(error.message().contains("cannot run"));
}

#[test]
fn the_application_sets_a_marked_value_after_load() {
    let lib = ScrustedYaml::builder().marker("extract", |_| Ok(MarkerOutput::Value(Value::Null))).build().unwrap();
    let doc = lib
        .load_text("git:\n  $value!extract: { sha: the commit }\nfound!: git != null\nsha!: if found then git.sha else null\n", "x.yml")
        .unwrap();
    let before = doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap();
    assert_eq!(before.as_map().unwrap()["found"], Value::Bool(false));
    let marked = doc.marked();
    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0].path(), "git.$value!extract");
    marked[0].set(Value::map([("sha", Value::from("4f2a"))]));
    let after = doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap();
    assert_eq!(after.as_map().unwrap()["sha"], Value::from("4f2a"));
}

#[test]
fn a_marker_registered_by_name_only_validates_but_does_not_load() {
    let lib = ScrustedYaml::builder().marker_names(["sh"]).build().unwrap();
    assert!(lib.validate_text("run!sh: ls\n", "x.yml").is_empty());
    let error = lib.load_text("run!sh: ls\n", "x.yml").unwrap_err();
    assert!(error.to_string().contains("name only"));
}

#[test]
fn typed_host_functions() {
    let text = "$functions:\n  fileCount(mask):\n    about: How many files match the mask.\n  many(mask)!: fileCount(mask) > 2\nspecs!: fileCount(\"*.spec.ts\")\ncrowded!: many(\"*.ts\")\n";
    let doc = library().load_text(text, "x.yml").unwrap();
    assert_eq!(doc.functions()[0].about.as_deref(), Some("How many files match the mask."));
    let functions = Functions::new().add("fileCount", |mask: String| -> Result<u32, HostError> { Ok(if mask == "*.ts" { 5 } else { 1 }) });
    let options = ResolveOptions::default().functions(functions);
    assert_eq!(json(&doc.resolve(&vars! {}, &options).unwrap()), serde_json::json!({ "specs": 1, "crowded": true }));
    // a function that is declared and not passed fails before anything is computed
    let error = doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap_err();
    assert!(error.message().contains("not passed"));
    // a parameter that does not convert names the function and the parameter
    let doc = library().load_text("$functions:\n  twice(n):\nx!: twice(\"a\")\n", "x.yml").unwrap();
    let options = ResolveOptions::default().functions(Functions::new().add("twice", |n: i64| -> Result<i64, HostError> { Ok(n * 2) }));
    let error = doc.resolve(&vars! {}, &options).unwrap_err();
    assert!(error.message().contains("twice") && error.message().contains("parameter 1"), "{error}");
    // a function the file does not declare cannot be passed
    let doc = library().load_text("x!: 1\n", "x.yml").unwrap();
    assert!(doc.resolve(&vars! {}, &options).is_err());
}

#[test]
fn strict_nulls_turn_silent_nulls_into_errors() {
    let doc = library().load_text("$vars:\n  user: { optional: true }\nadmin!: vars.user.role = \"admin\"\n", "x.yml").unwrap();
    assert_eq!(doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap().as_map().unwrap()["admin"], Value::Bool(false));
    let strict = ResolveOptions { strict_nulls: true, ..Default::default() };
    assert!(doc.resolve(&vars! {}, &strict).is_err());
}

#[test]
fn errors_at_resolve_name_the_file_and_key() {
    let doc = library().load_text("n: 103\nt!: '\"Total: \" + n'\n", "x.yml").unwrap();
    let error = doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap_err();
    assert_eq!((error.file(), error.key()), ("x.yml", "t!"));
    assert!(resolve("x!: 1 / 0\n", vars! {}).is_err());
}

#[test]
fn limits_stop_a_formula_that_runs_too_long() {
    let doc = library().load_text("x!: count(for a in 1..1000, b in 1..1000 return a * b)\n", "x.yml").unwrap();
    let error = doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap_err();
    assert!(error.message().contains("steps") || error.message().contains("ms") || error.message().contains("items"), "{error}");
    let small = ResolveOptions { limits: Limits { steps: 50, ..Limits::default() }, ..Default::default() };
    assert!(library().load_text("x!: sum(for a in 1..100 return a)\n", "x.yml").unwrap().resolve(&vars! {}, &small).is_err());
    let none = ResolveOptions { limits: Limits::none(), ..Default::default() };
    assert_eq!(
        library().load_text("x!: sum(for a in 1..100 return a)\n", "x.yml").unwrap().resolve(&vars! {}, &none).unwrap().as_map().unwrap()["x"],
        Value::from(5050)
    );
}

#[test]
fn the_clock_can_be_set() {
    let clock: scrusted_yaml::feel::Clock = Arc::new(|| chrono::DateTime::parse_from_rfc3339("2026-11-25T10:00:00+01:00").unwrap());
    let doc = library().load_text("today!: string(today())\nnow!: string(now())\n", "x.yml").unwrap();
    let value = doc.resolve(&vars! {}, &ResolveOptions { clock: Some(clock), ..Default::default() }).unwrap();
    assert_eq!(json(&value), serde_json::json!({ "today": "2026-11-25", "now": "2026-11-25T10:00:00+01:00" }));
}

#[test]
fn data_keeps_formulas_and_the_names_they_read() {
    let doc = library()
        .load_text("$vars:\n  A: { optional: true }\nb: { c: 1 }\nx!: if vars.A != null and b.c > 0 then b.c else count([vars.A])\nt: \"{{ b.c }} and {{ vars.A }} and {{ b.c }}\"\n", "x.yml")
        .unwrap();
    let Data::Map(map) = doc.data() else { panic!() };
    match &map["x"] {
        Data::Formula { reads, .. } => assert_eq!(reads, &["vars.A", "b.c"]),
        other => panic!("{other:?}"),
    }
    match &map["t"] {
        Data::Text { reads, .. } => assert_eq!(reads, &["b.c", "vars.A"]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn resolve_does_not_change_the_document_and_can_be_called_again() {
    let doc = library().load_text("$vars:\n  N: {}\ndouble!: vars.N * 2\n", "x.yml").unwrap();
    for n in [2, 5, 7] {
        assert_eq!(doc.resolve(&vars! { N: n }, &ResolveOptions::default()).unwrap().as_map().unwrap()["double"], Value::from(n * 2));
    }
}

#[test]
fn many_threads_resolve_one_document() {
    let doc = library().load_text("$vars:\n  N: {}\nsquare!: vars.N * vars.N\n", "x.yml").unwrap();
    std::thread::scope(|s| {
        for n in 0..8i64 {
            let doc = &doc;
            s.spawn(move || {
                for _ in 0..50 {
                    let v = doc.resolve(&vars! { N: n }, &ResolveOptions::default()).unwrap();
                    assert_eq!(v.as_map().unwrap()["square"], Value::from(n * n));
                }
            });
        }
    });
}

#[test]
fn variables_are_listed_and_checked() {
    let text = "$vars:\n  STAGE_DIR: { host: true, optional: true }\n  RUN_ID: { host: true }\n  KEY: { optional: true, secret: true, about: The key. }\n  amount: { type: number }\ndir!: vars.STAGE_DIR\n";
    let doc = library().load_text(text, "x.yml").unwrap();
    let vars = doc.vars();
    assert_eq!(
        vars.iter().map(|v| (v.name.as_str(), v.host, v.required(), v.secret)).collect::<Vec<_>>(),
        [("STAGE_DIR", true, false, false), ("RUN_ID", true, true, false), ("KEY", false, false, true), ("amount", false, true, false)]
    );
    let error = doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap_err();
    assert!(error.message().contains("RUN_ID") && error.message().contains("amount"), "all missing in one error: {error}");
    let error = doc.resolve(&vars! { RUN_ID: 7, amount: "5" }, &ResolveOptions::default()).unwrap_err();
    assert!(error.message().contains("amount"));
}

#[test]
fn templates_are_bundled_byte_for_byte() {
    // the conformance cases hold the template texts scripted-yaml 0.3.0 ships
    let dir = format!("{}/../../conformance/files", env!("CARGO_MANIFEST_DIR"));
    let mut seen = std::collections::HashSet::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let case: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap()).unwrap();
        for (name, text) in scrusted_yaml::Templates::ALL {
            if let Some(reference) = case["files"].get(format!("scripted-yaml/{name}")) {
                assert_eq!(Some(*text), reference.as_str(), "{name}");
                seen.insert(*name);
            }
        }
    }
    assert_eq!(seen.len(), scrusted_yaml::Templates::ALL.len());
    let lib = ScrustedYaml::builder().files(MemoryFiles::new()).build().unwrap();
    let problems = lib.validate_text("$extends: scripted-yaml/nope\n", "x.yml");
    assert!(problems[0].message.contains("scripted-yaml/state-machine"), "{problems:?}");
}

#[test]
fn imports_of_code_are_refused_with_the_hint() {
    let problems = library().validate_text("$import:\n  ./host.ts: [fileExists]\n", "x.yml");
    assert_eq!(problems.len(), 1);
    assert!(problems[0].message.contains("Declare `fileExists(…)` under `$functions` without `!`"), "{}", problems[0].message);
    assert_eq!((problems[0].line, problems[0].key.as_str()), (2, "$import../host.ts"));
}

#[test]
fn problems_print_as_scripted_yaml_does() {
    let problems = ScrustedYaml::builder().build().unwrap().validate_text("a:\n  run!bash: x\n", "p.yml");
    assert_eq!(problems[0].to_string(), "p.yml:2  a.run!bash  no function is registered for the marker \"bash\"");
}

#[test]
fn a_patch_from_the_application_and_the_merged_form() {
    let base = scrusted_yaml::Input::Text("stages:\n  - id: a\n    when!: 1 > 2\n    title: A\n".into());
    let patch = scrusted_yaml::Input::Text("stages:\n  a:\n    $replace:\n      when!: not(base)\n".into());
    let doc = library().load_input(&patch, "p.yml", Some(&base)).unwrap();
    assert_eq!(
        json(&doc.resolve(&vars! {}, &ResolveOptions::default()).unwrap()),
        serde_json::json!({ "stages": [{ "id": "a", "when": true, "title": "A" }] })
    );
    let merged = doc.merged_text();
    assert!(merged.contains("$base:"), "{merged}");
    let again = library().load_text(&merged, "m.yml").unwrap();
    assert_eq!(
        json(&again.resolve(&vars! {}, &ResolveOptions::default()).unwrap()),
        serde_json::json!({ "stages": [{ "id": "a", "when": true, "title": "A" }] })
    );
}

#[test]
fn a_cycle_is_printed() {
    let problems = library().validate_text("a!: b + 1\nb!: c\nc!: a\n", "x.yml");
    assert!(problems.iter().any(|p| p.message.ends_with("a! → b! → c! → a!")), "{problems:?}");
}

#[test]
fn a_secret_stays_out_of_problems() {
    let doc = library().load_text("$vars:\n  TOKEN: { secret: true }\nx!: vars.TOKEN + 1\n", "x.yml").unwrap();
    let error = doc.resolve(&vars! { TOKEN: "s3cr3t-value" }, &ResolveOptions::default()).unwrap_err();
    assert!(!error.to_string().contains("s3cr3t"), "{error}");
}
