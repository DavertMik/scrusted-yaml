//! `rules:status` and `rules:test`: the rules of the running application, from its own binary.

use crate::Rules;
use laravel::console::{Console, clap, command};
use laravel::container::Inject;
use scrusted_yaml::ResolveOptions;
use std::time::SystemTime;

/// Show where the rules come from and which version of each file is live.
#[derive(clap::Parser)]
#[command(name = "rules:status")]
pub struct RulesStatus;

#[command]
impl RulesStatus {
    async fn handle(self, console: &mut Console, rules: Inject<Rules>) -> laravel::Result<()> {
        match rules.folder() {
            Some(folder) => console.info(format!("Rules: live, from {}, reloaded on save.", folder.display())),
            None => console.info("Rules: compiled into the binary. A change needs a build and a deploy."),
        }
        let rows: Vec<[String; 4]> = rules
            .status()
            .into_iter()
            .map(|file| {
                let refused = file.refused.as_ref().and_then(|r| r.problems.first()).map(ToString::to_string).unwrap_or_default();
                [file.file, short(&file.version), ago(file.live_since), refused]
            })
            .collect();
        console.table(["File", "Version", "Live since", "Refused change"], rows);
        Ok(())
    }
}

/// Run the `$tests` of every rule file.
#[derive(clap::Parser)]
#[command(name = "rules:test")]
pub struct RulesTest;

#[command]
impl RulesTest {
    async fn handle(self, console: &mut Console, rules: Inject<Rules>) -> laravel::Result<u8> {
        let snapshot = rules.snapshot();
        let options = ResolveOptions::default();
        let (mut passed, mut failed) = (0, 0);
        for name in snapshot.files() {
            let Some(document) = snapshot.document(name) else { continue };
            for result in document.test(&options) {
                if result.passed() {
                    passed += 1;
                    console.line(format!("pass  {name}  {}", result.about));
                } else {
                    failed += 1;
                    console.error(format!("FAIL  {name}  {}: {}", result.about, result.failures.join("; ")));
                }
            }
        }
        console.line(format!("{passed} passed, {failed} failed"));
        Ok(u8::from(failed > 0))
    }
}

/// A version token short enough for a table.
fn short(version: &str) -> String {
    version.chars().take(12).collect()
}

/// `12s ago`, `5m ago`, `3h ago`.
fn ago(at: SystemTime) -> String {
    let seconds = SystemTime::now().duration_since(at).map(|d| d.as_secs()).unwrap_or(0);
    match seconds {
        0..60 => format!("{seconds}s ago"),
        60..3600 => format!("{}m ago", seconds / 60),
        _ => format!("{}h ago", seconds / 3600),
    }
}
