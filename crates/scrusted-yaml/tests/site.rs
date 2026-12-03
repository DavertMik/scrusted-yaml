//! Every rule file shown on the site (`docs/index.html`, the `yaml:` text of each case) validates:
//! the page says so, and the pages workflow deploys only after this test passes.

use scrusted_yaml::{ScrustedYaml, Severity};

const PAGE: &str = include_str!("../../../docs/index.html");

/// The YAML of each case: the text between "yaml:R`" and the closing backtick.
fn cases() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = PAGE;
    while let Some(start) = rest.find("yaml:R`") {
        let body = &rest[start + 7..];
        let end = body.find('`').expect("a case's YAML ends with a backtick");
        let text = body[..end].to_string();
        let name = text.lines().next().unwrap_or("").trim_start_matches("# ").to_string();
        found.push((name, text));
        rest = &body[end..];
    }
    found
}

#[test]
fn every_rule_file_on_the_site_validates() {
    let library = ScrustedYaml::builder().build().unwrap();
    let cases = cases();
    assert!(cases.len() >= 8, "found only {} cases on the page", cases.len());
    for (name, text) in cases {
        let errors: Vec<_> = library.validate_text(&text, &name).into_iter().filter(|p| p.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "{name}: {errors:?}");
    }
}
