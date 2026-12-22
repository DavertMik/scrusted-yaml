//! A test of `$tests` over many inputs: `holds!` and `for` (SPEC 4.8).

use scrusted_feel::{Formula, Map, Value};

use crate::node::js_string;
use crate::resolution::{Fail, Resolution};
use crate::source::{Variables, identical, json_text};

/// What one test found: the failures of its first failing case, and how many cases it tried.
pub(crate) struct Outcome {
    pub(crate) failures: Vec<String>,
    pub(crate) cases: usize,
}

/// More cases than this is a mistake in `for`, not a test.
pub(crate) const LIMIT: usize = 10_000;

/// One test of `$tests` as written, and how to resolve the file for it. With `for`, it tries every
/// combination of the values of the variables it names, fewest changes from the defaults first, and
/// stops at the first that fails: that case is as small as any failing one, and is shown as a test
/// line to paste.
pub(crate) struct Property<'a, 'd> {
    pub(crate) spec: &'a Map,
    pub(crate) variables: &'a Variables,
    pub(crate) resolve: &'a dyn Fn(&Map) -> Result<Resolution<'d>, Fail>,
}

impl Property<'_, '_> {
    fn get(&self, key: &str) -> Option<&Value> {
        self.spec.get(key).filter(|v| !v.is_null())
    }

    pub(crate) fn run(&self) -> Outcome {
        let fixed = self.get("vars").and_then(Value::as_map).cloned().unwrap_or_default();
        let Some(spec) = self.spec.get("for") else {
            return Outcome { failures: self.check(&fixed, true, None), cases: 1 };
        };
        let all = spec.as_str() == Some("all");
        let mut domains = match self.domains(spec, &fixed) {
            Ok(domains) => domains,
            Err(why) => return Outcome { failures: vec![why], cases: 0 },
        };
        let mut names: Vec<String> = domains.keys().cloned().collect();
        loop {
            let size = names.iter().try_fold(1usize, |n, name| n.checked_mul(domains[name].len()));
            if size.is_none_or(|n| n > LIMIT) {
                let count = size.map(|n| n.to_string()).unwrap_or_else(|| "too many".into());
                return Outcome {
                    failures: vec![format!("for: {count} combinations of {}; name fewer variables", names.join(", "))],
                    cases: 0,
                };
            }
            let lists: Vec<&Vec<Value>> = names.iter().map(|name| &domains[name]).collect();
            let cases = combinations(&lists);
            let mut seen = indexmap::IndexSet::new();
            for values in &cases {
                let mut vars = fixed.clone();
                for (name, value) in names.iter().zip(values) {
                    vars.insert(name.as_str().into(), value.clone());
                }
                let failures = self.check(&vars, false, Some(&mut seen));
                if !failures.is_empty() {
                    let mut failures = failures;
                    failures.extend(self.counterexample(&fixed, &names, values));
                    return Outcome { failures, cases: cases.len() };
                }
            }
            // `all`: a case may read a variable the defaults did not, such as through an item a list only has then.
            let more: Vec<String> = if all {
                seen.into_iter().filter(|name| !names.contains(name) && !fixed.contains_key(name.as_str())).collect()
            } else {
                Vec::new()
            };
            let added = self.wider(&mut domains, &more);
            if added.is_empty() {
                return Outcome { failures: Vec::new(), cases: cases.len() };
            }
            names.extend(added);
        }
    }

    /// The failures of one case. `whole` computes the whole file first, as a test without `for` does.
    fn check(&self, vars: &Map, whole: bool, seen: Option<&mut indexmap::IndexSet<String>>) -> Vec<String> {
        let resolution = match (self.resolve)(vars) {
            Ok(resolution) => resolution,
            Err(p) => return vec![p.to_string()],
        };
        let failures = self.expectations(&resolution, whole).unwrap_or_else(|p| vec![p.to_string()]);
        if let Some(seen) = seen {
            seen.extend(resolution.vars_read());
        }
        failures
    }

    fn expectations(&self, resolution: &Resolution<'_>, whole: bool) -> Result<Vec<String>, Fail> {
        let mut failures = Vec::new();
        if whole {
            resolution.run()?;
        }
        if let Some(expect) = self.get("expect").and_then(Value::as_map) {
            for (path, expected) in expect.iter() {
                let actual = resolution.probe(path)?;
                if actual.feel_eq(expected) != Some(true) {
                    failures.push(format!("{path}: expected {}, got {}", json_text(expected), json_text(&actual)));
                }
            }
        }
        if let Some(holds) = self.spec.get("holds!") {
            let holds = js_string(holds);
            match resolution.probe(&holds)? {
                Value::Bool(true) => {}
                Value::Bool(false) => failures.push(format!("does not hold: {holds}")),
                other => failures.push(format!("holds! must be true or false; it is {}", json_text(&other))),
            }
        }
        Ok(failures)
    }

    /// The values to try, by variable; or why there are none.
    fn domains(&self, spec: &Value, fixed: &Map) -> Result<indexmap::IndexMap<String, Vec<Value>>, String> {
        let mut domains = indexmap::IndexMap::new();
        match spec {
            Value::String(s) if &**s == "all" => {
                let mut seen = indexmap::IndexSet::new();
                self.check(fixed, false, Some(&mut seen));
                let names: Vec<String> = seen.into_iter().filter(|name| !fixed.contains_key(name.as_str())).collect();
                self.wider(&mut domains, &names);
            }
            Value::List(names) => {
                for name in names.iter() {
                    self.domain(&js_string(name), &mut domains)?;
                }
            }
            Value::Map(map) => {
                for (name, values) in map.iter() {
                    match values {
                        Value::List(values) => {
                            domains.insert(name.to_string(), values.to_vec());
                        }
                        _ => self.domain(name, &mut domains)?,
                    }
                }
            }
            _ => return Err("for is all, a list of variable names, or a map of names to the values to try".into()),
        }
        Ok(domains)
    }

    /// Adds the domains of variables found to be read. A variable with no values to try stays at its default.
    fn wider(&self, domains: &mut indexmap::IndexMap<String, Vec<Value>>, names: &[String]) -> Vec<String> {
        let mut added = Vec::new();
        for name in names {
            if domains.contains_key(name) {
                continue;
            }
            if let Some(domain) = self.variables.declared.get(name).and_then(|v| v.domain())
                && domain.len() > 1
            {
                domains.insert(name.clone(), domain);
                added.push(name.clone());
            }
        }
        added
    }

    fn domain(&self, name: &str, domains: &mut indexmap::IndexMap<String, Vec<Value>>) -> Result<(), String> {
        let Some(variable) = self.variables.declared.get(name) else {
            return Err(format!("for: \"{name}\" is not a variable of $vars"));
        };
        let Some(domain) = variable.domain() else {
            return Err(format!("for: nothing says which values \"{name}\" takes; give it values: [...] in $vars, or list them under for"));
        };
        domains.insert(name.to_string(), domain);
        Ok(())
    }

    /// The failing case as a line of `$tests`, with what the checked keys are in it.
    fn counterexample(&self, fixed: &Map, names: &[String], values: &[Value]) -> Vec<String> {
        let mut vars = fixed.clone();
        for (name, value) in names.iter().zip(values) {
            let default = self.variables.declared.get(name).and_then(|v| v.default.clone());
            let unchanged = match &default {
                Some(d) => identical(d, value),
                None => value.is_null() || value.as_str() == Some(""),
            };
            if !unchanged {
                vars.insert(name.as_str().into(), value.clone());
            }
        }
        let mut expect = self.get("expect").and_then(Value::as_map).cloned().unwrap_or_default();
        if let Some(holds) = self.spec.get("holds!")
            && let Ok(formula) = Formula::parse(&js_string(holds))
            && let Ok(resolution) = (self.resolve)(&vars)
        {
            for r in formula.references() {
                let name = r.name();
                if &*r.head == "vars" || r.call || expect.contains_key(name.as_str()) {
                    continue;
                }
                // A name that is no key of the file, such as a builtin: not shown.
                if let Ok(value) = resolution.probe(&name) {
                    expect.insert(name.as_str().into(), value);
                }
            }
        }
        let about = self.get("about").map(js_string).unwrap_or_else(|| "…".into());
        let line = Value::map([("about", Value::from(about)), ("vars", Value::from(vars)), ("expect", Value::from(expect))]);
        vec!["smallest failing case:".into(), format!("  - {}", crate::yaml_out::to_flow(&line))]
    }
}

/// Every combination, in order of how many values differ from the first of their domain.
fn combinations(domains: &[&Vec<Value>]) -> Vec<Vec<Value>> {
    let mut all: Vec<Vec<usize>> = vec![Vec::new()];
    for domain in domains {
        all = all.into_iter().flat_map(|prefix| (0..domain.len()).map(move |at| [prefix.clone(), vec![at]].concat())).collect();
    }
    all.sort_by_key(|indexes| indexes.iter().filter(|at| **at > 0).count());
    all.into_iter().map(|indexes| indexes.iter().enumerate().map(|(which, at)| domains[which][*at].clone()).collect()).collect()
}
