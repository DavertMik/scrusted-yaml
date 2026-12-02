# Scrusted-yaml: working rules

The Rust implementation of the scripted-yaml file language. `SPEC.md` is the
specification and wins over everything else in this repository.

## Layout

| Path | What |
|---|---|
| `SPEC.md` | the specification |
| `crates/scrusted-feel` | the FEEL subset: lexer, parser, references, evaluator, built-ins, `Value` (SPEC 3, 10) |
| `crates/scrusted-yaml` | the file language, Rust API, live reload behind feature `live` (SPEC 4–7) |
| `crates/scrusted-yaml-cli` | the `scrusted-yaml` binary (SPEC 9) |
| `conformance/` | the shared cases (SPEC 11), generated; never edited by hand |
| `tools/conformance/` | the `bun` scripts that generate `conformance/` from `reference/scripted-yaml` |
| `reference/scripted-yaml/` | scripted-yaml 0.3.0, commit `4bdd9de`, **read-only**: its `SPEC.md`, `src/`, `test/`, `docs/`, `examples/`, `templates/` |
| `docs/dsntk-spike/` | why dsntk is not used, and what is taken from it (SPEC 3.1, 10.1) |

## Decisions already made

- Numbers are decimals (`rust_decimal`), as SPEC 2.3 says. Cases that depend on
  binary float rounding are marked `float: true` and skipped.
- No `$import` of `.ts`, `.js` or `.md`: a validation error with the hint of SPEC 2.2.
- Template paths keep the prefix `scripted-yaml/` (SPEC 4.11).
- Scope: every milestone of SPEC 13, including 8 (Rust types from `$schema`).

## How to work

- Go milestone by milestone (SPEC 13). Each ends green: `cargo test --workspace`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`.
- Milestone 0 comes first: the conformance suite is how every later step is checked.
  Generate it from `reference/scripted-yaml` with `bun` (`cd reference/scripted-yaml && bun install`).
  It must cover:
  - every formula of `docs/examples/*.yml` with `docs/examples/data.yml` and its host functions;
  - every row of `docs/functions.md`;
  - every file under `examples/` and `templates/`, loaded and validated, and resolved with
    the variables its own `$tests` give, or with variables the scripts choose, recording
    scripted-yaml's full result as JSON;
  - every `$tests` entry of every file;
  - the invalid fixtures and edge cases of `test/*.test.ts` that do not depend on `.ts` or `.md`
    imports: the problems scripted-yaml reports (file, line, key, severity);
  - the FEEL expressions of dsntk's evaluator tests, run through `feelin` (SPEC 10.1).
- A case where Scrusted-yaml deliberately differs (SPEC 2.3, 3.8) goes to
  `conformance/differs/` with both answers, never silently into a skip list.
- Port the relevant tests of `reference/scripted-yaml/test/*.test.ts` to Rust as well:
  they hold edge cases the examples do not.
- Where the spec is silent, do what scripted-yaml does (read its `src/`) and add a line to
  a section "Implementation notes" at the end of `SPEC.md`, as scripted-yaml's SPEC 11 does.
  Where the spec looks wrong, keep going with the closest reading and list it there too.
- Commit at each milestone, with the milestone in the message. Push the branch often.
- Set up GitHub Actions CI (test, clippy, fmt) on push and pull request.

## Code style

- Search crates.io before writing infrastructure (watching, swapping, case conversion,
  YAML events, regex, dates). Hand-write only what the spec makes ours: the FEEL parser,
  the evaluator, the file language.
- Modules that play the same role share one trait that defines their interface
  (sources of files, marker outputs, host values, importers).
- `#![forbid(unsafe_code)]` in library crates. Public items have doc comments.
- Error and problem messages follow the wording of scripted-yaml where one exists.
- YAML in examples, docs and tests: list items as block YAML, not inline maps
  (`- about: …` with keys on their own lines), as in the spec.
