//! A Laravel Rust server that reads its rate limits from `examples/config/rate-limits.yml`.
//!
//! ```sh
//! cargo run --example server                          # compiled: the files built in
//! APP_ENV=local cargo run --example server            # live: edit the file, the next request uses it
//! curl localhost:8000/limits/pro
//! ```

use laravel::Application;
use laravel::container::Inject;
use laravel::routing::Params;
use scrusted_yaml_laravel::{ResolveOptions, Rules, RulesProvider, compiled, vars};
use serde::Deserialize;
use std::process::ExitCode;

#[derive(Deserialize)]
struct Limits {
    per_minute: u32,
    burst: u32,
}

async fn limits(Params(plan): Params<String>, rules: Inject<Rules>) -> laravel::Result<String> {
    let limits: Limits = rules.resolve_as("rate-limits.yml", &vars! { plan: plan }, &ResolveOptions::default())?;
    Ok(format!("{plan}: {} per minute, bursts of {} ({} rules)\n", limits.per_minute, limits.burst, rules.mode()))
}

fn main() -> ExitCode {
    Application::configure()
        .with_providers(|providers| {
            providers.add(RulesProvider::new(compiled!("examples/config")).shape::<Limits>("rate-limits.yml"));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/limits/{plan}", limits);
            });
        })
        .run()
}
