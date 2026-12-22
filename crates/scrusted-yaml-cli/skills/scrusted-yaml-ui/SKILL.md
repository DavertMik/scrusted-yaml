---
name: scrusted-yaml-ui
description: Use when asked to build, add or improve an admin page, rules editor or settings screen in a Rust application (Laravel Rust with Inertia, axum, actix) where people review and change the scripted-yaml rule files that the scrusted-yaml crate serves live - limits, policies, prices, flags, menus, any `.yml` with `key!:` formulas, `$vars`, `$schema` or `$dsl` - including saving a change to the running server, showing why a change was refused, and rolling back.
---

# An admin UI for live rule files

Build the page where the owner of a rule finds it, reads it, changes it and sees it go live on the
running server, without reading YAML and without a deploy. Rich per-field controls first; raw YAML
is one switch away, never the default.

For the language (`key!:`, `$vars`, `$value`, `$if!`, `$each!`, `$when`, `$tests`, FEEL) read the
`scrusted-yaml` skill first. This skill is about the screen and the server routes behind it.

**The core**, built and finished before anything else: the library of cards with status (§2), the
sidebar editor with a control per field (§3), the save route that goes through the live gates and
reports a refusal (§1), and rollback (§1). Items marked *(later)* come after the core works.

## 0. Look at the application first

| The project | Do |
|---|---|
| Laravel Rust with Inertia (React, Vue or Svelte) | An Inertia page under the app's admin layout, its components, tokens, icons and routing. Routes in Rust, `#[middleware]` for auth, a policy for the permission. |
| axum or actix with a front end | A page in that front end; JSON routes in Rust beside the others. |
| No UI at all | A small page served by the Rust app itself, under `/admin/rules`; calm admin look: neutral surfaces, one accent, system font, 14px base, light and dark. |

The editor must look like a page of the app, not a product glued in. Add no second CSS framework.

## 1. The server: four routes, through the live library

The app already has a live library, `SCRUSTED: LazyLock<Live>`, built from a `Files` source
(`DiskFiles::new("rules/")`, or the app's own `impl Files` over a database table). Validation needs
a plain library with the same files and markers:

```rust
static CHECK: LazyLock<ScrustedYaml> = LazyLock::new(|| {
    ScrustedYaml::builder().files(DiskFiles::new("rules/")).marker_names(["job"]).strict(true).build().unwrap()
});
```

| Route | Does |
|---|---|
| `GET /admin/rules` | every file: name, text, its live `version` and `live_since`, and its last refused change, from `SCRUSTED.status()` |
| `POST /admin/rules/check` | `CHECK.validate_text(text, file)`, then `CHECK.load_text(text, file)?.test(&options)`: problems and test results, nothing saved |
| `PUT /admin/rules/{file}` | save: below |
| `POST /admin/rules/{file}/rollback` | `SCRUSTED.rollback(file)`: the previous good version goes live again, through the gates |

**Save**, in this order, in one handler:

1. Refuse a file name that is not in `SCRUSTED.snapshot().files()` or does not end in `.yml`/`.yaml`.
2. Refuse when the version the page loaded is not the current one (`Files::version`): someone else
   changed the file since. Offer to reload it.
3. `CHECK.validate_text`: any error, answer 422 with the problems; nothing is written.
4. Write the new text to the source (the file under `rules/`, or the row), keeping the old text.
5. `SCRUSTED.reload_now()`:
   - `Ok(generation)`: answer "Live in generation N" with the new version.
   - `Err(Refused { problems })`: write the old text back, so the source and the live version
     agree, and answer 422 with the problems. The server never stopped serving the old version.
6. Record who changed which file, when, the old and the new text: an audit row or log line.

The gates in step 5 are the ones the app built `SCRUSTED` with: parse, validate, the files that
depend on this one, `$tests`, the Rust shapes registered with `.shape::<T>()`. A change that breaks
any of them never reaches a request.

## Guardrails: this page changes how the live server behaves

- **Authorization on the server.** Every route needs a signed-in user with a permission of its own
  (`manage-rules`), checked by a policy or middleware in Rust. Hiding the link is not a check.
  Read-only users see the page with the form disabled.
- **Where the text lives.** Files on a container's disk are lost at the next deploy and differ
  between servers. With more than one server, or ephemeral disks, keep the rules in the database
  (`impl Files` over a table, `.poll(Duration::from_secs(5))` on the builder) or on a shared
  volume. Say which on the page: "Saves go to the `rules` table; every server picks them up within
  5 s." With files in git, say that a save edits the working copy and should be committed.
- **Never overwrite a newer version** (step 2), and never write outside the rules folder.
- **Tell the user what a save does.** The button says **Save and go live**. Before the first save
  of a session, confirm once: "This changes `rate-limits.yml` on the running server. Requests use it
  as soon as it passes its checks." After it: "Live: `rate-limits.yml`, generation 14", or the
  problems that kept it out, with "The previous version is still serving."

## 2. The library: every file is a card

- **One card per file**: the file's `name` or `title` key, else the file name; the DSL or template
  it builds on; counts that matter (plans, transitions, tests); a status from `status()` and the
  last check: live and ok, warnings, or a refused change waiting with its first problem.
- **A dimmed preview** of the first 8–12 lines fills the card: monospace, highlighted, 45–60%
  opacity, fading out at the bottom. It says what kind of file it is before opening it.
- **Files with the same `$dsl` form a stack** that opens in place. A file that `$extends` another
  shows "patch of base.yml"; one built on a template shows "state machine".
- Cards are buttons: clickable, focus ring, Enter opens. Search by name, key and text; sort by
  name or by last change. Show "live since" on each card.

## 3. The editor: a sidebar for the selected card

A right sidebar (a drawer on narrow screens), 480–720px, resizable, closable with Esc. Top to bottom:

1. **Header**: title, file path, live version, a `Form | YAML` switch, **Save and go live**,
   Discard, and *(later)* History with Rollback.
2. **Checks bar**: the problems and the `$tests` results from `/check`, rerun on each change
   (debounced ~400ms). A row scrolls to its field; the field shows the message under itself. Save
   is disabled while there is an error, with the reason in its tooltip.
3. **The form**: the file as blocks, `$vars` first, `$tests` last.

Each block edits only its own node, so the saved text changes only the lines the user touched:
parse with a YAML library that keeps positions, replace a value's range in the original text, and
re-serialise only a list or map that was reordered. Never rebuild the file from JSON: comments and
alignment are part of the rule.

| YAML | Block |
|---|---|
| text; text with `{{ }}` | input or textarea; each `{{ formula }}` shown as a code chip |
| number, boolean | number input (keeps decimals as typed); switch |
| one of a set (`Tier: [free, paid]` in the schema) | select, or segmented buttons for 2–4 words |
| `key!:` formula | one-line code input with FEEL highlighting and an `ƒ` badge |
| `key!job:` (any marker) | code input with the marker name as a badge |
| map; map with `$value` | a titled group; the `$value` formula as the group's headline |
| list | draggable item cards with `+` and `–`, Alt+↑/↓ to move from the keyboard |
| `$vars` | a table: name, required / optional / default, `about` |
| `$tests` | a table: about, vars, expect, and pass or fail from the last check |
| `$tests` property (`holds!`, `for`) | a row with the formula and what `for` tries; a failing one shows the smallest failing case, with a button that adds it as an example |
| `$state` | a table: field, default, `values` or `min`–`max`, `about` |
| `$actions`, `$invariants` | a card per action (`when!`, then the fields `set` changes); a card per invariant, its `rule` as the title and `holds!` below, with pass or fail and the shortest way there from the last check. A save that breaks one is refused |
| `$import`, `$dsl`, `$extends` | read-only chips linking to the other file's card |
| anything else | a small YAML editor for that node. Never drop a key. |

Labels in plain words (`per_minute` → "Per minute") with the real key beside them in monospace;
`about:` as help text. The schema drives the controls: required fields always shown, optional
ones in an "Add field" menu, `field*` as a list, `key:` as the item title. Use CodeMirror 6 for code
inputs; FEEL needs a small `StreamLanguage` (keywords `if then else for in return some every
satisfies and or not between`, strings in `"`, numbers, `null true false`).

*(later)* **Preview**: compute the file with the vars of a `$tests` entry (`/check` can return the
resolved value) and show each formula's result beside it; mark nulls.
*(later)* **History**: the audit rows per file, a diff of each change, Rollback on the latest.

## 4. UX rules

- **Save explicitly**, never autosave: a save changes production behaviour.
- **Show what is live**, not only what is typed: the card and header always show the live version;
  a refused change says the old one still serves.
- **Warn before leaving** a file with unsaved changes.
- **Density and hierarchy**: labels 12–13px muted, values 14px, 32–36px controls; one accent; red
  only for errors, amber for warnings; formulas look like code, data does not.
- **Accessibility**: every control labelled; visible focus; drag has a keyboard path; status is
  icon and text, never colour alone; contrast at least 4.5:1.

## 5. Check it before you hand it over

1. Every key of every file appears in the form; none is lost.
2. Edit one number, save: the next request uses it (`curl` the route it limits), the card shows
   the new generation, and the file differs from before by that one line.
3. Save a broken formula: refused with the problem on its field; the source holds the old text;
   requests still get the old value.
4. Save a change that fails a `$tests` entry or no longer fits its Rust struct: refused the same way.
5. Roll back: the previous version serves again.
6. Without the permission, every route answers 403 to `curl`; a stale version is refused; a path
   outside the folder is refused.
7. `scrusted-yaml validate --strict rules/*.yml` prints `ok` for every file after the session.
8. Screenshot the library and the open sidebar, light and dark, and look at them.
