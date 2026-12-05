# Conformance cases

Generated from scripted-yaml 0.3.0 (commit `858b593`, fetched into `.scripted-yaml/` by `tools/fetch-reference.sh`) and
`feelin` 8.2.2 by `tools/conformance/`. **Never edited by hand** (SPEC 11): change the
generator and run it again. Every answer here is what the reference computed; nothing is
copied from a test or a document by hand.

## Counts

| Where | Cases |
|---|---|
| `feel/examples.json` | 127 |
| `feel/functions.json` | 619 |
| `feel/dsntk.json` | 3300 |
| `files/` | 285 |
| `problems/` | 143 |
| `differs/` | 22 |

## Regenerating

```sh
sh tools/fetch-reference.sh                             # once: clones and installs the reference
bun tools/conformance/generate.ts                       # rewrites everything but feel/dsntk.json
```

`generate.ts` is deterministic: two runs give the same bytes. It reads
`tools/conformance/data/captured.json`, the inputs the reference's own tests hand the library.
Refresh that file when the reference changes:

```sh
bun tools/conformance/capture.ts      # runs the reference's tests with a recording preload
```

`feel/dsntk.json` needs a download, so it is made by its own script and `generate.ts` leaves it alone:

```sh
mkdir -p /tmp/dsntk && curl -sSL https://crates.io/api/v1/crates/dsntk-feel-evaluator/0.3.0/download | tar xz -C /tmp/dsntk
bun tools/conformance/dsntk.ts /tmp/dsntk/dsntk-feel-evaluator-0.3.0
bun tools/conformance/generate.ts     # again, to update the counts above
```

The crate tarball holds the tests (`src/tests/**/*.rs`); the GitHub repository is not needed.

## Layout

| Path | What a case is |
|---|---|
| `feel/examples.json` | every formula of `docs/examples/[1-6]*.yml`, evaluated by `feelin` against `context` |
| `feel/functions.json` | every table row of `docs/functions.md` (`functions/<row>`), and tricky inputs for the ten one-word text functions (`text/<fn>/<n>`) |
| `feel/dsntk.json` | the FEEL expressions of dsntk's evaluator tests, run through `feelin` (SPEC 10.1) |
| `files/*.json` | one whole file, its siblings, the variables, and scripted-yaml's full answer |
| `problems/*.json` | one invalid input and the problems scripted-yaml reports |
| `differs/*.json` | a case where Scrusted-yaml answers otherwise on purpose (SPEC 2.2, 2.3, 3.8), with both answers |

Paths in cases (`file`, keys of `files`, problem files) are relative to the root of scripted-yaml;
inputs written inline by a test keep the name the test gave them (`x.yml`, `demo.yml`, `(text)`).

## Values: tagged JSON

Every value in every case (results, variables, `data`, `context`) is written this way:

- null, booleans, strings, lists and maps: plain JSON. Map keys are in scripted-yaml's order,
  which is the order written in the file; FEEL's `=` ignores it, but SPEC 3.3 prints in that order.
- Numbers: JSON numbers as JavaScript prints them (`12.9`, `0.30000000000000004`). A number that
  JSON cannot hold is `{"$type": "number", "value": "NaN" | "Infinity" | "-Infinity"}`.
- FEEL's other values are objects with `$type`; `value` is FEEL's `string(x)` of it:
  - `{"$type": "date", "value": "2026-11-25"}`
  - `{"$type": "time", "value": "14:30:00"}` (`"14:30:00+02:00"`, `"14:30:00@Europe/Paris"`)
  - `{"$type": "date and time", "value": "2026-11-25T14:30:00"}`
  - `{"$type": "days and time duration", "value": "P1DT12H"}`
  - `{"$type": "years and months duration", "value": "P1Y2M"}`
  - `{"$type": "range", "start": <value>, "end": <value>, "startIncluded": true, "endIncluded": false}`; an open end is `null`
  - `{"$type": "function"}`: a FEEL function, a built-in, a host function or an imported class
- A marked value, as the placeholder markers below return it: `{"marker": "sh", "source": <value as written>}`.

## feel/

```json
{ "generator": "tools/conformance/generate.ts", "source": "...", "context": { }, "cases": [
  { "id": "1-basics/3", "about": "...", "feel": "cart.subtotal >= 100", "data": { },
    "result": true, "warns": false, "error": false,
    "warnings": [ { "type": "NO_PROPERTY_FOUND", "message": "..." } ], "reported": false,
    "float": true, "why": "..." } ] }
```

- Evaluate `feel` with `context` (only `examples.json` has one: `docs/examples/data.yml`), then
  the case's `data` over it, then the host functions below.
- `error`: `feelin` throws (a parse error, or a host function that crashes); `result` is then null
  and `message` says why. `warns`: `feelin` gave warnings; `warnings` lists them.
  `reported`: scripted-yaml would turn them into a resolve error, which it does for every warning
  but reading a field of null (SPEC 3.4).
- `functions.json` is computed as `test/functions-doc.test.ts` does: through the library, as the
  formula of the only key of a file (`x!: <call>`), so `warns` is always false there and `error`
  means the resolve failed. `doc` is the result written in the table.
- `float: true` with a `why`: the answer depends on binary doubles (SPEC 2.3, 11). Skip it, or
  compare it loosely. Two kinds: `round half down(2.345, 2)` (2.35 here, 2.34 in decimal), and
  every answer whose shortest JavaScript form has 15 or more significant digits.
- `dsntk.json` cases add `dsntk` (dsntk's expected value, the Rust arguments as the test writes
  them), `dsntkHelper` (the test helper: `te_bool`, `te_number`, `te_null`, …), `dsntkValue`
  (the same as plain data where it is one: a boolean, null, text, a number as decimal text, a
  date or a duration as tagged JSON), `agrees` (feelin's answer equals dsntk's: true, false, or
  null when not compared), and `scope` (the FEEL context the test builds; `data` is feelin's
  value of it). Where `agrees` is false, `feelin` and dsntk disagree and the Rust side decides
  (SPEC 10.1); several are `feelin` quirks (` - 10 ` is NaN, `after(point1: …)` is null).

### Host functions

The examples call four functions that are not FEEL. The Rust side provides them exactly as
`test/examples.test.ts` defines them:

| Function | Gives |
|---|---|
| `fileExists(path)` | `path = "coverage.tests.yml"` |
| `ownerOf(service)` | `"payments"` for `"checkout"`, else `"platform"` |
| `truncate(text, n)` | the first `n` characters and `"…"` when the text is longer than `n`, else the text |
| `glob(path, pattern)` | whether `path` matches the glob `pattern`, as `Bun.Glob`: `*` within a segment, `**` across segments, `?`, `[ab]`, `{a,b}` |

No case in `files/`, `problems/` or `differs/` needs a host function: `functions` is always `[]`.

## files/

```json
{ "id": "examples/discounts/1", "about": "...", "test": "test/edge.test.ts: ...",
  "file": "examples/discounts.yml",
  "files": { "examples/discounts.yml": "<text>", "scripted-yaml/forms": "<template text>" },
  "markers": ["sh"], "computed": [], "strict": false,
  "vars": { }, "functions": [],
  "problems": [ { "file": "...", "line": 3, "key": "a.b!", "severity": "warning", "message": "..." } ],
  "result": { }, "resolveError": [ ],
  "tests": [ { "about": "...", "passed": true, "failures": [] } ],
  "merged": { } }
```

- `files` holds the entry first, then every file it names through `$extends`, `$dsl` and `$import`,
  by name. A file not in `files` does not exist. A path written in a file names
  `dirname(naming file) + "/" + path`, normalized (`./` and `..` resolved); a path that starts with
  `scripted-yaml/` is a bundled template, and its text is in `files` under that name.
- `markers`: register each as a placeholder, as `scripted-yaml parse --markers` does (`src/cli.ts`):
  the marker function returns the value as written, and in the result it is
  `{"marker": <name>, "source": <value>}`. A formula that reads it gets its text: the source
  itself when it is a string, else its JSON; then `"1"` is true and `"0"` is false. Once a formula
  has read it, the result holds what the formula read instead (`src/resolution.ts`, `afterwards`).
  `computed`: markers whose value is computed like any value; they are markers too.
- `problems`: `validate(file)`. Compare by file, line, key and severity (SPEC 11); the message is
  informative. With `strict`, every warning is an error.
- `result`: `resolve(vars)` of the loaded file. Or `resolveError`: the problems of the
  `ResolveFailed` it throws instead.
- `tests`: `document.test()`, when the file has `$tests`. `merged`: `document.merged()`, for a file
  with `$extends`.
- `test`: for cases taken from the reference's tests, the test that handed this input to the
  library. Its expectations may differ from this case, which is run with placeholder markers:
  the case records what the library does with them.

Case sources: every `.yml` under `examples/`, `templates/`, `test/fixtures/` and
`test/parsers/*/fixtures/` (named after the path, one case per `$tests` entry and per variable
set of the table `VARS` in `generate.ts`); the inline inputs of the reference's tests
(named after the test file, `describe` and test); and `spec-*` cases written in `generate.ts`
for open questions (SPEC 14, question 4: a function value is kept in the result).

## problems/

```json
{ "id": "edge/keys-and-keywords/if-without-is-an-error",
  "test": "test/edge.test.ts: keys and keywords > $if without \"!\" is an error",
  "file": "x.yml", "files": { "x.yml": "<text>" },
  "markers": ["sh"], "computed": [], "strict": false,
  "stage": "validate", "vars": { }, "functions": [],
  "problems": [ { "file": "x.yml", "line": 3, "key": "list[1].$if", "severity": "error", "message": "..." } ] }
```

- `stage: "validate"`: `validate(file)` gives these problems (errors, or warnings alone).
- `stage: "load"`: validation finds no error, and `load(file)` fails with these problems (an import
  cycle, a problem in an imported file).
- `stage: "resolve"`: the file loads, and `resolve(vars)` fails with these problems; `vars` is set.
- Compare by file, line, key and severity; the message is informative.

## differs/

```json
{ "id": "...", "why": "SPEC 2.3 row ...",
  "feel": "..."  |  "file": "...", "files": { },  "markers": [], "computed": [], "strict": false,
  "scriptedYaml": { "result": ..., "warns": ..., "error": ...  |  "problems": [], "results": [ { "vars": {}, "result": {} } ] },
  "scrusted": { "refused": "equals is one `=`" }  |  { "result": ... }  |  { "problems": [ ] }  |  { "results": [ ] } }
```

- `scrusted.refused`: the formula is a validation error with this message (SPEC 3.8).
- `scrusted.problems`: validation problems Scrusted-yaml reports, compared by file, line, key and
  severity. For an import of `.ts`, `.js` or `.md` it is the line of the import entry, key
  `$import.<path>` (SPEC 2.2); for a YAML tag, the line of the tag; for a SPEC 3.8 form in a file,
  the key that holds the formula. Problems scripted-yaml also reports may come with them.
- `scrusted.result` / `scrusted.results`: what Scrusted-yaml computes instead (decimals, laziness).
- `feel` cases from `docs/examples/` are evaluated with the context of `feel/examples.json`.

## Not covered

Inputs of the reference's tests that are left out, and why:

- 19: depends on a .ts, .js or .md import
- 1: names a file that cannot be read
- 4: passes `base` (FileOptions.base), which a case cannot hold
- 15: passes data already parsed, not text
- 30: resolves with host functions passed by the test
- 3: resolves with variables that are not plain data
- 7: uses a Files class that names files its own way
- 13: validated without problems and does not resolve without variables

Also left out: `test/cli.test.ts` runs the command in another process, so its fixtures
(`test/fixtures/cli/`) are taken directly, with the markers and variables its tests use;
Markdown front matter and `.md` files (not a goal, SPEC 1); the `base` option of `loadText`.
