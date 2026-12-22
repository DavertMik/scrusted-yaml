//! Live reload (SPEC 6): gates, snapshots, watching, polling, status, rollback, and a soak test
//! with saves under load.

use scrusted_yaml::live::{ReloadEvent, required_fields};
use scrusted_yaml::{DiskFiles, MemoryFiles, ResolveOptions, ScrustedYaml, vars};
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Deserialize, Debug, PartialEq)]
struct Limits {
    per_minute: u32,
    #[serde(default)]
    bucket: String,
    per_day: Option<u32>,
}

const GOOD: &str = "$vars:\n  plan: { default: free }\nper_minute!: if vars.plan = \"pro\" then 600 else 60\nbucket: api\n$tests:\n  - vars:\n      plan: pro\n    expect:\n      per_minute: 600\n";

fn wait_for(what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if what() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn required_fields_come_from_the_type() {
    assert_eq!(required_fields::<Limits>(), Some(vec!["per_minute".to_string()]));
}

#[test]
fn a_change_goes_live_only_through_the_gates() {
    let files = Arc::new(MemoryFiles::from_pairs([("rate-limits.yml", GOOD)]));
    let live = ScrustedYaml::builder()
        .shared_files(files.clone())
        .run_tests(true)
        .shape::<Limits>("rate-limits.yml")
        .build()
        .unwrap()
        .live()
        .unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    live.on_reload(move |e| seen.lock().unwrap().push(e.clone()));
    assert_eq!(live.generation(), 1);
    let limits: Limits = live.resolve_as("rate-limits.yml", &vars! { plan: "pro" }, &ResolveOptions::default()).unwrap();
    assert_eq!(limits, Limits { per_minute: 600, bucket: "api".into(), per_day: None });

    // a broken formula is refused, and the previous version keeps serving
    files.set("rate-limits.yml", GOOD.replace("then 600", "then 600 +"));
    assert!(live.reload_now().is_err());
    assert_eq!(live.generation(), 1);
    assert_eq!(live.resolve_as::<Limits>("rate-limits.yml", &vars! { plan: "pro" }, &ResolveOptions::default()).unwrap().per_minute, 600);
    let status = live.status();
    assert!(status[0].refused.is_some());

    // a failing test is refused
    files.set("rate-limits.yml", GOOD.replace("then 600", "then 601"));
    assert!(live.reload_now().unwrap_err().to_string().contains("test"));

    // a key the type needs is missing: the shape gate refuses it
    files.set("rate-limits.yml", "bucket: api\n");
    assert!(live.reload_now().unwrap_err().to_string().contains("per_minute"));

    // a good change goes live as a new generation
    files.set("rate-limits.yml", GOOD.replace("else 60", "else 90"));
    assert_eq!(live.reload_now().unwrap(), 2);
    assert_eq!(live.resolve_as::<Limits>("rate-limits.yml", &vars! {}, &ResolveOptions::default()).unwrap().per_minute, 90);
    assert!(live.status()[0].refused.is_none());

    // rollback publishes the previous good version through the gates
    assert_eq!(live.rollback("rate-limits.yml").unwrap(), 3);
    assert_eq!(live.resolve_as::<Limits>("rate-limits.yml", &vars! {}, &ResolveOptions::default()).unwrap().per_minute, 60);

    let events = events.lock().unwrap();
    assert_eq!(events.iter().filter(|e| matches!(e, ReloadEvent::Refused { .. })).count(), 3);
    assert_eq!(events.iter().filter(|e| matches!(e, ReloadEvent::Reloaded { .. })).count(), 2);
}

#[test]
fn a_bad_file_stops_the_boot() {
    let files = MemoryFiles::from_pairs([("a.yml", "x!: 1 +\n")]);
    assert!(ScrustedYaml::builder().files(files).build().unwrap().live().is_err());
}

#[test]
fn dependents_are_loaded_again_against_the_change() {
    let files = Arc::new(MemoryFiles::from_pairs([
        ("base.yml", "limit: 5\nname: base\n"),
        ("patch.yml", "$extends: ./base.yml\n$replace:\n  limit: 7\n"),
    ]));
    let live = ScrustedYaml::builder().shared_files(files.clone()).build().unwrap().live().unwrap();
    // removing the key the patch replaces breaks the patch: the change of the base is refused
    files.set("base.yml", "name: base\n");
    assert!(live.reload_now().is_err());
    assert_eq!(
        live.resolve("patch.yml", &vars! {}, &ResolveOptions::default()).unwrap().as_map().unwrap()["limit"],
        scrusted_yaml::Value::from(7)
    );
}

#[test]
fn a_request_sees_one_generation() {
    let files = Arc::new(MemoryFiles::from_pairs([("a.yml", "v: 1\n"), ("b.yml", "v: 1\n")]));
    let live = ScrustedYaml::builder().shared_files(files.clone()).build().unwrap().live().unwrap();
    let snapshot = live.snapshot();
    files.set("a.yml", "v: 2\n");
    files.set("b.yml", "v: 2\n");
    live.reload_now().unwrap();
    // the request that started on generation 1 finishes on 1
    assert_eq!(snapshot.generation, 1);
    assert_eq!(
        snapshot.resolve("b.yml", &vars! {}, &ResolveOptions::default()).unwrap().as_map().unwrap()["v"],
        scrusted_yaml::Value::from(1)
    );
    assert_eq!(
        live.snapshot().resolve("a.yml", &vars! {}, &ResolveOptions::default()).unwrap().as_map().unwrap()["v"],
        scrusted_yaml::Value::from(2)
    );
}

#[test]
fn other_sources_are_polled() {
    let files = Arc::new(MemoryFiles::from_pairs([("a.yml", "v: 1\n")]));
    let live = ScrustedYaml::builder().shared_files(files.clone()).poll(Duration::from_millis(30)).build().unwrap().live().unwrap();
    files.set("a.yml", "v: 2\n");
    assert!(wait_for(|| live.generation() == 2));
    live.stop();
}

#[test]
fn disk_files_are_watched_and_a_save_under_load_never_breaks_a_request() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("rate-limits.yml"), GOOD).unwrap();
    let live = ScrustedYaml::builder()
        .files(DiskFiles::new(dir.path()))
        .run_tests(true)
        .shape::<Limits>("rate-limits.yml")
        .debounce(Duration::from_millis(40))
        .build()
        .unwrap()
        .live()
        .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let resolved = Arc::new(AtomicU64::new(0));
    let mut readers = Vec::new();
    for _ in 0..4 {
        let live = live.clone();
        let stop = stop.clone();
        let resolved = resolved.clone();
        readers.push(std::thread::spawn(move || {
            let mut last = 0;
            while !stop.load(Ordering::SeqCst) {
                let snapshot = live.snapshot();
                assert!(snapshot.generation >= last, "generations only go up");
                last = snapshot.generation;
                let limits: Limits = snapshot
                    .resolve_as("rate-limits.yml", &vars! { plan: "free" }, &ResolveOptions::default())
                    .expect("every request is served");
                assert!(limits.per_minute == 60 || limits.per_minute >= 100);
                resolved.fetch_add(1, Ordering::SeqCst);
            }
        }));
    }
    let path = dir.path().join("rate-limits.yml");
    for round in 0..12u32 {
        // a broken save, then a good one, sometimes in two writes like an editor
        std::fs::write(&path, "per_minute!: 1 +\n").unwrap();
        std::thread::sleep(Duration::from_millis(15));
        let good = GOOD.replace("else 60", &format!("else {}", 100 + round));
        // cut where the first half is not a valid file: a half that is valid on its own would
        // rightly go live, and a request would see its value
        let (first, second) = good.split_at(good.find(" then ").unwrap() + " then".len());
        std::fs::write(&path, first).unwrap();
        std::fs::write(&path, format!("{first}{second}")).unwrap();
        std::thread::sleep(Duration::from_millis(60));
    }
    assert!(wait_for(|| live
        .resolve_as::<Limits>("rate-limits.yml", &vars! {}, &ResolveOptions::default())
        .map(|l| l.per_minute == 111)
        .unwrap_or(false)));
    stop.store(true, Ordering::SeqCst);
    for r in readers {
        r.join().unwrap();
    }
    assert!(resolved.load(Ordering::SeqCst) > 100);
    assert!(live.generation() >= 2);
    live.stop();
}

#[test]
fn the_test_gate_refuses_a_change_that_breaks_an_invariant() {
    let spec = include_str!("fixtures/checkout.yml");
    let files = Arc::new(MemoryFiles::from_pairs([("checkout.yml", spec)]));
    let live = ScrustedYaml::builder().shared_files(files.clone()).run_tests(true).build().unwrap().live().unwrap();
    files.set("checkout.yml", spec.replace(r#"when!: state.status = "pending""#, r#"when!: state.status != "refunded""#));
    let refused = live.reload_now().unwrap_err().to_string();
    assert!(refused.contains(r#"the test "A payment is settled at most once" fails: does not hold: state.settlements <= 1"#), "{refused}");
    assert_eq!(live.generation(), 1);
}
