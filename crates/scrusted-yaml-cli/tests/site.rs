//! The tests and formal specs sections of the site (`docs/index.html`, `const SHOWN`) show each file, a careless
//! edit of it, and what `scrusted-yaml` printed for both. This runs the command again and compares, so the
//! page never shows an output the command does not give.

use std::process::Command;

const PAGE: &str = include_str!("../../../docs/index.html");

/// The text of `key:R`…`` in the entry `id` of `SHOWN`.
fn shown(id: &str, key: &str) -> Option<String> {
    let table = &PAGE[PAGE.find("const SHOWN={").expect("the page has its SHOWN table")..];
    let entry = &table[table.find(&format!("{id}:{{file:")).unwrap_or_else(|| panic!("SHOWN has no {id}"))..];
    let end = entry[1..].find("}},\n").map_or(entry.len(), |at| at + 1);
    let entry = &entry[..end];
    let start = entry.find(&format!("\n{key}:R`"))? + key.len() + 4;
    let body = &entry[start..];
    Some(body[..body.find('`').expect("a block ends with a backtick")].to_string())
}

/// Runs the command on a file of this text, named `name`, in a folder of its own: exit code and stdout.
fn run(name: &str, text: &str, command: &[&str]) -> (i32, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(name), format!("{text}\n")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_scrusted-yaml")).args(command).arg(name).current_dir(dir.path()).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

#[test]
fn every_output_on_the_site_is_what_the_command_prints() {
    for (id, name) in [("access", "access.yml"), ("checkout", "checkout.yml")] {
        let yaml = shown(id, "yaml").unwrap();
        let careless = shown(id, "careless").unwrap();
        assert_ne!(yaml, careless, "{id}: the careless edit changes nothing");
        assert_eq!(run(name, &yaml, &["test"]), (0, shown(id, "passing").unwrap()), "{id} as written");
        assert_eq!(run(name, &careless, &["test"]), (1, shown(id, "failing").unwrap()), "{id} after the careless edit");
        if let Some(tla) = shown(id, "tla") {
            assert_eq!(run(name, &yaml, &["export", "tla"]), (0, tla), "{id} exported");
        }
    }
    assert!(shown("checkout", "failing").unwrap().contains("shortest way there: settle -> settle"));
    assert!(shown("access", "tla").is_none());
}
