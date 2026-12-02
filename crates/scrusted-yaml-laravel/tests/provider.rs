use laravel::Application;
use laravel::config::Env;
use laravel::testing::MakesConsoleRequests;
use scrusted_yaml_laravel::{Compiled, ResolveOptions, Rules, RulesMode, RulesProvider, compiled, vars};
use serde::Deserialize;
use std::path::Path;
use std::time::{Duration, Instant};

const FIXTURES: Compiled = compiled!("tests/fixtures/config");
const FOLDER: &str = "tests/fixtures/config";

#[derive(Debug, Deserialize)]
struct Limits {
    per_minute: u32,
}

fn app(vars: &[(&str, &str)], provider: RulesProvider) -> Application {
    let mut env = Env::default();
    env.set(vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
    Application::configure()
        .replace_env(env)
        .with_providers(|providers| {
            providers.add(provider);
        })
        .create()
}

/// An application root with a copy of the fixtures, at the folder `compiled!` names.
fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    copy(Path::new(FOLDER), &root.path().join(FOLDER));
    root
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

fn per_minute(rules: &Rules, plan: &str) -> u32 {
    let limits: Limits = rules.resolve_as("rate-limits.yml", &vars! { plan: plan }, &ResolveOptions::default()).unwrap();
    limits.per_minute
}

fn files(rules: &Rules) -> Vec<String> {
    rules.snapshot().files().map(str::to_string).collect()
}

/// Waits for the watcher to pick a change up.
fn eventually(mut check: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[tokio::test]
async fn production_serves_the_compiled_files() {
    let app = app(&[("APP_ENV", "production")], RulesProvider::new(FIXTURES));
    app.boot().await.unwrap();
    let rules = app.resolve::<Rules>().await;
    assert_eq!(rules.mode(), RulesMode::Compiled);
    assert_eq!(rules.folder(), None);
    assert_eq!(files(&rules), ["rate-limits.yml", "shop/discount.yml"]);
    assert_eq!(per_minute(&rules, "pro"), 600);
}

#[tokio::test]
async fn a_local_machine_reads_config_live_and_reloads_on_save() {
    let root = project();
    let base = root.path().to_str().unwrap();
    let app = app(&[("APP_ENV", "local"), ("APP_BASE_PATH", base)], RulesProvider::new(FIXTURES));
    app.boot().await.unwrap();
    let rules = app.resolve::<Rules>().await;
    assert_eq!(rules.mode(), RulesMode::Live);
    assert_eq!(rules.folder(), Some(root.path().join(FOLDER).as_path()));
    assert_eq!(per_minute(&rules, "pro"), 600);

    let file = root.path().join(FOLDER).join("rate-limits.yml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("per_minute: 600", "per_minute: 700")).unwrap();
    assert!(eventually(|| per_minute(&rules, "pro") == 700), "the saved change goes live");

    // A change that fails its own $tests is refused; the previous version keeps serving.
    std::fs::write(&file, text.replace("per_minute: 60\n", "per_minute: 50\n")).unwrap();
    assert!(eventually(|| rules.status().iter().any(|f| f.file == "rate-limits.yml" && f.refused.is_some())));
    assert_eq!(per_minute(&rules, "pro"), 700);
    assert_eq!(per_minute(&rules, "free"), 60);
}

#[tokio::test]
async fn both_modes_serve_the_same_files_and_values() {
    let root = project();
    let base = root.path().to_str().unwrap();
    let live = app(&[("RULES_MODE", "live"), ("APP_BASE_PATH", base)], RulesProvider::new(FIXTURES));
    let compiled = app(&[("RULES_MODE", "compiled"), ("APP_ENV", "local")], RulesProvider::new(FIXTURES));
    live.boot().await.unwrap();
    compiled.boot().await.unwrap();
    let (live, compiled) = (live.resolve::<Rules>().await, compiled.resolve::<Rules>().await);
    assert_eq!((live.mode(), compiled.mode()), (RulesMode::Live, RulesMode::Compiled));
    assert_eq!(files(&live), files(&compiled));
    for plan in ["free", "pro", "team"] {
        assert_eq!(per_minute(&live, plan), per_minute(&compiled, plan), "{plan}");
    }
}

#[tokio::test]
async fn rules_path_names_another_folder() {
    let root = project();
    std::fs::rename(root.path().join(FOLDER), root.path().join("rules")).unwrap();
    let base = root.path().to_str().unwrap();
    let app = app(&[("RULES_MODE", "live"), ("RULES_PATH", "rules"), ("APP_BASE_PATH", base)], RulesProvider::new(FIXTURES));
    app.boot().await.unwrap();
    assert_eq!(app.resolve::<Rules>().await.folder(), Some(root.path().join("rules").as_path()));
}

#[tokio::test]
async fn live_mode_without_the_folder_does_not_start() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().to_str().unwrap();
    let app = app(&[("RULES_MODE", "live"), ("APP_BASE_PATH", base)], RulesProvider::new(FIXTURES));
    let error = app.boot().await.unwrap_err().to_string();
    assert!(error.contains("RULES_MODE is live"), "{error}");
    assert!(error.contains(&root.path().join(FOLDER).display().to_string()), "{error}");
}

#[tokio::test]
async fn a_file_that_does_not_fit_its_struct_does_not_start() {
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Wrong {
        per_hour: u32,
    }
    let app = app(&[("APP_ENV", "production")], RulesProvider::new(FIXTURES).shape::<Wrong>("rate-limits.yml"));
    let error = app.boot().await.unwrap_err().to_string();
    assert!(error.contains("rate-limits.yml"), "{error}");
    assert!(error.contains("per_hour"), "{error}");
    assert!(app.boot().await.is_err(), "a second boot fails too");
}

#[test]
fn a_mistyped_mode_does_not_start() {
    // Laravel refuses an invalid environment before anything is built.
    let stopped = std::panic::catch_unwind(|| app(&[("RULES_MODE", "compild")], RulesProvider::new(FIXTURES))).unwrap_err();
    let message = stopped.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(message.contains("`RULES_MODE` is set to `compild`"), "{message}");
    assert!(message.contains("use auto, live or compiled"), "{message}");
}

#[tokio::test]
async fn rules_status_says_where_the_rules_come_from() {
    let app = app(&[("APP_ENV", "production")], RulesProvider::new(FIXTURES));
    let status = app.command("rules:status").await;
    status.assert_successful();
    let output = format!("{}{}", status.output(), status.error_output());
    assert!(output.contains("compiled into the binary"), "{output}");
    assert!(output.contains("rate-limits.yml"), "{output}");
    assert!(output.contains("shop/discount.yml"), "{output}");
}

#[tokio::test]
async fn rules_test_runs_every_files_tests() {
    let app = app(&[("APP_ENV", "production")], RulesProvider::new(FIXTURES));
    let run = app.command("rules:test").await;
    run.assert_successful();
    let output = format!("{}{}", run.output(), run.error_output());
    assert!(output.contains("pass  rate-limits.yml  free gets 60 a minute"), "{output}");
    assert!(output.contains("2 passed, 0 failed"), "{output}");
}
