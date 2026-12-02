# Scrusted-yaml

A Rust library that validates, loads and resolves **scripted-yaml** files: YAML
with marked formulas (`key!:`, written in FEEL), `{{ }}` in text, `$vars`,
`$schema`, `$extends` and the rest of the language of
[scripted-yaml](https://github.com/DavertMik/scripted-yaml). The same files run
in both libraries. Rule files can be reloaded while a server runs: a change goes
live only after it validates and its tests pass.

```rust
use scrusted_yaml::{DiskFiles, ResolveOptions, ScrustedYaml, vars};

#[derive(serde::Deserialize)]
struct Limits { per_minute: u32, per_day: Option<u32>, bucket: String }

let scrusted = ScrustedYaml::builder().files(DiskFiles::new("rules/")).strict(true).build()?;
let document = scrusted.load("rate-limits.yml")?;
let limits: Limits = document.resolve_as(&vars! { plan: "pro", route: "api" }, &ResolveOptions::default())?;
```

With the feature `live`, `scrusted.live()?` loads every file under the root,
watches it, and publishes each change atomically after the gates of SPEC 6.

| Crate | What |
|---|---|
| [`scrusted-feel`](crates/scrusted-feel) | the FEEL subset: lexer, parser, references, evaluator, built-ins |
| [`scrusted-yaml`](crates/scrusted-yaml) | the file language, the Rust API, live reload (feature `live`) |
| [`scrusted-yaml-cli`](crates/scrusted-yaml-cli) | the `scrusted-yaml` command: `validate`, `test`, `resolve`, `merged`, `types`, `templates` |

## Status

Every milestone of [SPEC.md](SPEC.md) section 13 is built. The conformance suite
in [`conformance/`](conformance), generated from scripted-yaml 0.3.0, passes:
every example and every row of `docs/functions.md`, every file of `examples/`
and `templates/` with its `$tests`, the invalid fixtures and edge cases of the
reference's tests, and dsntk's evaluator expressions within the subset. Cases
where Scrusted-yaml answers otherwise on purpose are in `conformance/differs/`.
Choices the spec left open are listed under "Implementation notes" at the end
of SPEC.md.

Measured with `cargo bench -p scrusted-yaml --features live` (release, one core):

| Operation | Target | Measured |
|---|---|---|
| `snapshot()` | < 50 ns | 27 ns |
| resolve of a rate-limits file | < 5 µs | 2.2 µs |
| resolve of the `forms` template with 6 fields | < 100 µs | 76 µs |
| load and validate of a 300-line file | < 2 ms | 1.0 ms |

## Working on it

```bash
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --check
```

The conformance suite is regenerated from the reference with `bun`:
see [`conformance/README.md`](conformance/README.md).

License: MIT.
