# scrusted-yaml-laravel

Rule files for [Laravel Rust](https://laravel.com/rust). Your limits, prices and policies live in
`config/*.yml`:

- **In development** the running server reads them from disk. Save a file and the next request
  uses it, with no rebuild or restart, as with `config/` in Laravel PHP.
- **In production** they are checked and compiled into the binary. A broken rule fails
  `cargo build`, like a type error.

The files are [scripted-yaml](https://github.com/DavertMik/scrusted-yaml): YAML with formulas in
marked keys, read with the `scrusted-yaml` crate.

```yaml
# config/rate-limits.yml
$vars:
  plan: { about: "free, pro or team" }

plans:
  free:
    per_minute: 60
  pro:
    per_minute: 600
  team:
    per_minute: 3000

per_minute!: get value(plans, vars.plan).per_minute
burst!: per_minute / 10

$tests:
  - about: free gets 60 a minute
    vars:
      plan: free
    expect:
      per_minute: 60
      burst: 6
```

## Install

Not on crates.io yet; until then, from git:

```toml
scrusted-yaml-laravel = { git = "https://github.com/DavertMik/scrusted-yaml" }
```

Add the provider in `src/app.rs`, with the folder to compile in:

```rust,ignore
use scrusted_yaml_laravel::{RulesProvider, compiled};

Application::configure()
    .with_providers(|providers| {
        providers.add(RulesProvider::new(compiled!("config")).shape::<Limits>("rate-limits.yml"));
    })
```

Add a `build.rs` so that adding or deleting a rule file triggers a rebuild. Cargo already
rebuilds when an existing file changes.

```rust,ignore
fn main() {
    println!("cargo::rerun-if-changed=config");
}
```

A handler takes the rules as `Inject<Rules>`:

```rust,ignore
use scrusted_yaml_laravel::{ResolveOptions, Rules, vars};

#[derive(Deserialize)]
struct Limits {
    per_minute: u32,
    burst: u32,
}

async fn api(rules: Inject<Rules>, team: Team) -> laravel::Result<Response> {
    let limits: Limits = rules.resolve_as("rate-limits.yml", &vars! { plan: team.plan }, &ResolveOptions::default())?;
    // ...
}
```

## One switch: `RULES_MODE`

| `RULES_MODE` | Rules come from | A broken file | Changing a rule |
|---|---|---|---|
| `auto` (default) | `live` when `APP_ENV=local`, `compiled` otherwise | | |
| `live` | `config/` on disk, watched | refused when saved; the previous version keeps serving | save the file |
| `compiled` | built into the binary by `compiled!` | fails `cargo build`, with `file:line` | build and deploy |

`compiled!` checks the files in every build, development included: a broken rule also stops the
next `cargo build` on your machine, the same way a type error does.

`compiled` is like `php artisan config:cache`, done at build time, and a broken rule stops the
build instead of the site.

Live mode reads the folder `compiled!` names, relative to `APP_BASE_PATH`; `RULES_PATH`
names another one. Any other value of `RULES_MODE` stops the application from starting.

## What is checked, and when

| Check | `compiled` | `live` |
|---|---|---|
| YAML and formulas parse | `cargo build` | on save |
| validation: names, schema, imports between files | `cargo build` | on save |
| every file's `$tests` | `cargo build` | on save |
| the file still fits its Rust struct (`.shape::<T>()`) | at boot | at boot and on save |

The struct check needs your types, which a macro cannot see, so in production it runs at boot.
A file that fails it stops the application from starting, with the problem listed.

A file that does not load at boot stops the application in both modes, with every problem
listed. When the server is already running, a broken save is refused, logged as a warning, and
the previous version keeps serving.

## Commands

```sh
laravel rules:status   # where the rules come from, each file's live version and refused change
laravel rules:test     # every file's $tests; exits 1 when one fails
```

## Markers

Markers your app handles, such as `after!job: SendReceipt`, are registered on the provider and
named in `compiled!` too, so the build can check the files:

```rust,ignore
let rules = RulesProvider::new(compiled!("config", markers = ["job"]))
    .marker("job", |source| Ok(MarkerOutput::Host(Arc::new(Job::named(source.to_text())))));
```

`compiled!("config", computed = ["notify"])` names computed markers, and
`compiled!("config", strict)` makes a warning fail the build too.

## Live rules in production

`RULES_MODE=live` works in production too, for rules that change between deploys. The server
then needs the folder: Laravel Cloud and most deploys ship the binary, `public/` and
`resources/views/`, not `config/`. Put the files on a volume and point `RULES_PATH` at it.

## Try it

From `crates/scrusted-yaml-laravel`:

```sh
cargo run --example server                  # compiled rules
APP_ENV=local cargo run --example server    # live: edit examples/config/rate-limits.yml
curl localhost:8000/limits/pro
```

Laravel Rust needs Rust 1.99 or later.
