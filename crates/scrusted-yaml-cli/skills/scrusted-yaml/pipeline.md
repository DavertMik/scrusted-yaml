# Checks in the test pipeline

A rule file that tests itself protects nothing until the pipeline runs it. When you add `$tests`, a
property or a formal spec to a project, wire it in the same change, and tell the user what you added.

## 1. `cargo test`

The fastest way needs no new step: a test in the crate that loads every rule file and runs its tests.
`Document::test` runs every kind at once: examples, properties (`holds!`), and every `$invariants` in
every reachable state.

```rust
// tests/rules.rs
use scrusted_yaml::{DiskFiles, ResolveOptions, ScrustedYaml};

#[test]
fn every_rule_file_passes_its_tests() {
    let library = ScrustedYaml::builder().files(DiskFiles::new("rules")).build().unwrap();
    for name in ["checkout.yml", "card.yml"] {
        let document = library.load(name).unwrap();
        for result in document.test(&ResolveOptions::default()) {
            assert!(result.passed(), "{name}: {}: {}", result.about, result.failures.join("; "));
        }
    }
}
```

`load` refuses a file with an error, so this also validates. Register the markers the files use on
the builder, as the application does.

## 2. CI with the command line

Where the rule files live outside a crate, or for one line per test in the log, install the CLI and
run both commands after the build. GitHub Actions:

```yaml
- run: cargo install scrusted-yaml-cli --locked
- run: scrusted-yaml validate rules/*.yml
- run: scrusted-yaml test rules/*.yml
```

- Both commands exit with 1 on an error or a failing test, so the step fails the build.
- A file without tests prints `no tests` and does not fail.
- Name the markers the files use, on both commands: `--markers job`.
- Keep the existing `cargo test` step; add to it, do not replace it.

GitLab CI, CircleCI and others: the same commands in the job that runs the tests.

## 3. The application against its spec

`scrusted-yaml test` checks the spec, not the code. For a formal spec, add a test to the crate that
follows every path on the application (`formal-specs.md`, "Testing the application"):

```rust
#[test]
fn the_application_follows_the_spec() {
    let library = ScrustedYaml::builder().files(DiskFiles::new("rules")).build().unwrap();
    let spec = library.load("checkout.yml").unwrap().model(&vars! {}, &ResolveOptions::default()).unwrap();
    for path in spec.explore(None).paths {
        follow(&spec, &path.actions()); // does each action on both, compares
    }
}
```

It runs with `cargo test`, so it needs no step of its own.

## 4. TLA+ (only when the user asks for it)

`scrusted-yaml test` already walks every state, as TLC does. A team that wants TLC itself, or keeps
modules of its own beside the export (an "eventually", `EXTENDS checkout`), adds a job:

```yaml
tla:
  runs-on: ubuntu-latest
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - uses: actions/setup-java@v4
      with:
        distribution: temurin
        java-version: 21
    - run: cargo install scrusted-yaml-cli --locked
    - run: scrusted-yaml export tla rules/checkout.yml --out specs/checkout.tla
    - run: curl -sSLo tla2tools.jar https://github.com/tlaplus/tlaplus/releases/latest/download/tla2tools.jar
    - run: java -cp ../tla2tools.jar tlc2.TLC checkout
      working-directory: specs
```

`--out` creates `specs/` when it is missing. Export in the pipeline; do not commit the exported `.tla`
and `.cfg` as if someone wrote them: the YAML file is the source.
