# Scrusted-yaml

A Rust library that validates, loads and resolves **scripted-yaml** files: YAML
with marked formulas (`key!:`, written in FEEL), `{{ }}` in text, `$vars`,
`$schema`, `$extends` and the rest of the language of
[scripted-yaml](https://github.com/DavertMik/scripted-yaml). The same files run
in both libraries. Rule files can be reloaded while a server runs: a change goes
live only after it validates and its tests pass.

Status: being built. See [SPEC.md](SPEC.md).

License: MIT.
