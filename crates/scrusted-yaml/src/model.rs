//! The formal part of a file: `$state`, `$actions` and `$invariants` (SPEC 4.13), walked state by
//! state, and followed by a test of the application.

use scrusted_feel::{Map, Value};
use std::sync::Arc;

use crate::document::{CaseUnit, Document, ResolveError, ResolveOptions, TestResult};
use crate::node::{KeyKind, NodeId};
use crate::problem::{Problem, Severity};
use crate::resolution::{Fail, Resolution};
use crate::source::json_text;

/// More reachable states than this is a model without bounds, not a test.
pub const LIMIT: usize = 10_000;

/// A problem with no place in the file: the file as a whole.
pub(crate) fn whole_file(file: &str, message: impl Into<String>) -> Problem {
    Problem { file: file.to_string(), line: 0, column: 0, key: String::new(), message: message.into(), severity: Severity::Error }
}

/// A sequence of actions from the start, shared with the paths it continues: cloning one is cheap,
/// so a walk of many states keeps each path once.
#[derive(Clone, Default)]
pub struct Path {
    last: Option<Arc<Step>>,
}

struct Step {
    action: Arc<str>,
    before: Option<Arc<Step>>,
    len: usize,
}

impl Drop for Step {
    // A long path is a long chain: drop it in a loop, not by recursion.
    fn drop(&mut self) {
        let mut next = self.before.take();
        while let Some(step) = next {
            match Arc::try_unwrap(step) {
                Ok(mut step) => next = step.before.take(),
                Err(_) => break,
            }
        }
    }
}

impl Path {
    /// This path, and then one more action.
    pub fn then(&self, action: impl Into<Arc<str>>) -> Path {
        let len = self.len() + 1;
        Path { last: Some(Arc::new(Step { action: action.into(), before: self.last.clone(), len })) }
    }

    /// How many actions.
    pub fn len(&self) -> usize {
        self.last.as_ref().map_or(0, |s| s.len)
    }

    /// True for the path of no action: the start.
    pub fn is_empty(&self) -> bool {
        self.last.is_none()
    }

    /// The actions, first to last.
    pub fn actions(&self) -> Vec<&str> {
        let mut out = Vec::with_capacity(self.len());
        let mut at = self.last.as_deref();
        while let Some(step) = at {
            out.push(&*step.action);
            at = step.before.as_deref();
        }
        out.reverse();
        out
    }

    /// The actions as owned text, first to last.
    pub fn to_vec(&self) -> Vec<String> {
        self.actions().into_iter().map(str::to_string).collect()
    }
}

impl std::fmt::Debug for Path {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.actions()).finish()
    }
}

impl std::fmt::Display for Path {
    /// `settle -> settle`, or `the start` for no action.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_empty() { f.write_str("the start") } else { f.write_str(&self.actions().join(" -> ")) }
    }
}

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        self.actions() == other.actions()
    }
}

impl<S: AsRef<str>> PartialEq<[S]> for Path {
    fn eq(&self, other: &[S]) -> bool {
        self.len() == other.len() && self.actions().iter().zip(other).all(|(a, b)| *a == b.as_ref())
    }
}

impl<S: AsRef<str>, const N: usize> PartialEq<[S; N]> for Path {
    fn eq(&self, other: &[S; N]) -> bool {
        self == &other[..]
    }
}

impl<S: AsRef<str>> FromIterator<S> for Path {
    fn from_iter<I: IntoIterator<Item = S>>(iter: I) -> Self {
        iter.into_iter().fold(Path::default(), |path, action| path.then(action.as_ref()))
    }
}

/// An invariant that some reachable state breaks, and the shortest way to that state.
#[derive(Debug, Clone)]
pub struct Counterexample {
    /// The name of the invariant under `$invariants`.
    pub invariant: String,
    /// The actions that lead from the start to the state, in order.
    pub path: Path,
    /// The state that breaks it.
    pub state: Map,
    /// Why the invariant could not be computed; None when it was false.
    pub problem: Option<String>,
}

/// An action that could not be computed, or that leads out of what `$state` allows.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionError {
    /// The actions from the start, the failing one last.
    pub path: Path,
    /// Why.
    pub message: String,
}

/// What walking every reachable state of a model found.
#[derive(Debug, Clone)]
pub struct Exploration {
    /// How many different states the actions reach, with the start.
    pub states: usize,
    /// At most one per invariant, the shortest.
    pub counterexamples: Vec<Counterexample>,
    /// Actions that could not be computed, or lead out of what `$state` allows.
    pub errors: Vec<ActionError>,
    /// Actions no reachable state allows. Empty when the walk was not complete.
    pub never: Vec<String>,
    /// Every action tried in every reachable state, as a path from the start; the last action of a
    /// path may be one the state refuses. Following all of them on the application covers the model.
    pub paths: Vec<Path>,
    /// False when the walk stopped at the limit: what was not found is then not proven.
    pub complete: bool,
}

/// The formal part of a file: `$state`, `$actions` and `$invariants`. It keeps no state of its
/// own: each call takes one and gives an answer, so a test can walk it beside the application.
/// `Send + Sync` and cheap to clone.
#[derive(Clone)]
pub struct Model {
    document: Document,
    vars: Map,
    options: ResolveOptions,
}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Model").field("file", &self.document.file()).field("actions", &self.actions()).finish()
    }
}

#[allow(clippy::boxed_local)] // the error type of the resolution, passed whole to `map_err`
fn fail(p: Fail) -> ResolveError {
    ResolveError { problems: vec![*p] }
}

impl Model {
    pub(crate) fn new(document: Document, vars: Map, options: ResolveOptions) -> Model {
        Model { document, vars, options }
    }

    fn source(&self) -> &crate::source::Model {
        &self.document.inner.model
    }

    /// A resolution of the file in a state.
    pub(crate) fn resolution(&self, state: &Map) -> Result<Resolution<'_>, Fail> {
        Resolution::in_state(&self.document.inner, &self.vars, &self.options.functions.0, self.options.eval_options(), Some(state))
    }

    /// The state the model starts in: the defaults of `$state`.
    pub fn start(&self) -> Map {
        self.source().start()
    }

    /// The names of the actions, as in the file.
    pub fn actions(&self) -> Vec<String> {
        self.names("$actions")
    }

    /// The names of the invariants, as in the file.
    pub fn invariants(&self) -> Vec<String> {
        self.names("$invariants")
    }

    /// Whether an action may happen in a state: its `when!` is true, or it has none.
    pub fn can(&self, state: &Map, action: &str) -> Result<bool, ResolveError> {
        let item = self.item("$actions", action)?;
        self.can_in(&self.resolution(state), item).map_err(fail)
    }

    fn can_in(&self, resolution: &Result<Resolution<'_>, Fail>, item: NodeId) -> Result<bool, Fail> {
        let tree = &self.source().tree;
        match tree.get(item, "when") {
            None => Ok(true),
            Some(when) => self.flag(resolution, tree.entry(when).value),
        }
    }

    /// The state after an action. Every formula of `set` reads the state before it. An error when
    /// the action may not happen in the state, or leads out of what `$state` allows.
    pub fn next(&self, state: &Map, action: &str) -> Result<Map, ResolveError> {
        let item = self.item("$actions", action)?;
        let resolution = self.resolution(state);
        if !self.can_in(&resolution, item).map_err(fail)? {
            let message = format!("Cannot {action} in {}", json_text(&Value::from(state.clone())));
            return Err(ResolveError { problems: vec![whole_file(self.document.file(), message)] });
        }
        self.next_in(&resolution, state, item)
    }

    fn next_in(&self, resolution: &Result<Resolution<'_>, Fail>, state: &Map, item: NodeId) -> Result<Map, ResolveError> {
        let tree = &self.source().tree;
        let mut next = state.clone();
        let Some(set) = tree.get(item, "set") else { return Ok(next) };
        let changes = match resolution {
            Ok(r) => r.part(tree.entry(set).value).map_err(fail)?,
            Err(p) => return Err(ResolveError { problems: vec![(**p).clone()] }),
        };
        if let Some(changes) = changes.as_map() {
            for (name, value) in changes.iter() {
                next.insert(name.clone(), value.clone());
            }
        }
        let wrong = self.source().misfits(&next);
        if !wrong.is_empty() {
            let at = tree.entry_place(set);
            let problem = Problem {
                file: at.file,
                line: at.line,
                column: at.column,
                key: at.key,
                message: wrong.join("; "),
                severity: Severity::Error,
            };
            return Err(ResolveError { problems: vec![problem] });
        }
        Ok(next)
    }

    /// The names of the invariants a state breaks: none, for a good state. It may be the state of the
    /// application, read in the words of the spec.
    pub fn broken(&self, state: &Map) -> Result<Vec<String>, ResolveError> {
        let mut out = Vec::new();
        let resolution = self.resolution(state);
        for name in self.invariants() {
            if !self.holds(&resolution, &name).map_err(fail)? {
                out.push(name);
            }
        }
        Ok(out)
    }

    /// Walks every state the actions reach from the start, nearest first, and checks each invariant
    /// in each. `limit` is the most states to visit: [`LIMIT`] when None.
    pub fn explore(&self, limit: Option<usize>) -> Exploration {
        let limit = limit.unwrap_or(LIMIT);
        let actions = self.actions();
        let invariants = self.invariants();
        let mut found = Exploration {
            states: 0,
            counterexamples: Vec::new(),
            errors: Vec::new(),
            never: Vec::new(),
            paths: Vec::new(),
            complete: true,
        };
        let start = self.start();
        let mut seen = std::collections::HashSet::new();
        seen.insert(self.key(&start));
        let mut queue: std::collections::VecDeque<(Map, Path)> = std::collections::VecDeque::from([(start, Path::default())]);
        let names: Vec<Arc<str>> = actions.iter().map(|a| Arc::from(a.as_str())).collect();
        let mut waiting: Vec<String> = invariants.clone();
        let mut never: Vec<String> = actions.clone();
        let items: Vec<Option<NodeId>> = actions.iter().map(|a| self.item("$actions", a).ok()).collect();
        while let Some((state, path)) = queue.pop_front() {
            // Every formula here reads this one state: one resolution computes them all.
            let resolution = self.resolution(&state);
            let mut sound = true;
            for name in &invariants {
                let Some(counterexample) = self.check(&resolution, name, &state, &path) else { continue };
                sound = false;
                if let Some(at) = waiting.iter().position(|w| w == name) {
                    waiting.remove(at);
                    found.counterexamples.push(counterexample);
                }
            }
            for ((action, item), name) in actions.iter().zip(&items).zip(&names) {
                let way = path.then(name.clone());
                found.paths.push(way.clone());
                let Some(item) = *item else { continue };
                let step = self.can_in(&resolution, item).map_err(fail).and_then(|can| {
                    if !can {
                        return Ok(None);
                    }
                    never.retain(|n| n != action);
                    self.next_in(&resolution, &state, item).map(Some)
                });
                match step {
                    Ok(None) => {}
                    Ok(Some(next)) => {
                        let key = self.key(&next);
                        if seen.contains(&key) {
                            continue;
                        }
                        if seen.len() >= limit {
                            found.complete = false;
                            continue;
                        }
                        seen.insert(key);
                        queue.push_back((next, way));
                    }
                    // Past a broken invariant, a field out of its range is the same mistake again.
                    Err(e) => {
                        if sound {
                            found.errors.push(ActionError { path: way, message: e.to_string() });
                        }
                    }
                }
            }
        }
        found.states = seen.len();
        if found.complete {
            found.never = never;
        }
        found
    }

    /// The model in TLA+, for its own tools: the module and the configuration of TLC. `name` is the
    /// name of the module; the name of the file when None. The values of the variables are written
    /// into it. An [`ExportFailed`](crate::tla::ExportFailed) names every part TLA+ has no equal for.
    pub fn tla(&self, name: Option<&str>) -> Result<crate::tla::TlaSpec, crate::tla::ExportFailed> {
        let start = self.start();
        let resolution = self.resolution(&start).map_err(|p| crate::tla::ExportFailed { problems: vec![*p] })?;
        let variable = |path: &str| resolution.probe(path).map_err(|p| p.to_string());
        crate::tla::TlaWriter::new(&self.document.inner, &variable).write(name)
    }

    /// What an invariant says, for a report: its `rule`, or its name.
    pub fn rule(&self, invariant: &str) -> String {
        let tree = &self.source().tree;
        self.item("$invariants", invariant)
            .ok()
            .and_then(|item| tree.get(item, "rule"))
            .and_then(|e| tree.scalar_of(tree.entry(e).value))
            .filter(|s| !s.value.is_null())
            .map(|s| crate::node::js_string(&s.value))
            .unwrap_or_else(|| invariant.to_string())
    }

    /// The `holds!` formula of an invariant, as written.
    pub fn formula(&self, invariant: &str) -> String {
        let tree = &self.source().tree;
        self.item("$invariants", invariant)
            .ok()
            .and_then(|item| tree.get(item, "holds"))
            .map(|e| crate::node::js_string(&tree.to_data(tree.entry(e).value)))
            .unwrap_or_default()
    }

    /// What exploring found, as test results: one per invariant, then one for the actions. What the
    /// walk did not finish checking does not pass.
    pub(crate) fn results(&self) -> Vec<TestResult> {
        let found = self.explore(None);
        let cut: Vec<String> = if found.complete {
            Vec::new()
        } else {
            vec![format!("not checked in every state: stopped at {}; bound the numbers of $state with min and max", found.states)]
        };
        let mut results: Vec<TestResult> = self
            .invariants()
            .iter()
            .map(|name| {
                let failures = match found.counterexamples.iter().find(|c| &c.invariant == name) {
                    Some(broken) => vec![
                        broken.problem.clone().unwrap_or_else(|| format!("does not hold: {}", self.formula(name))),
                        format!("shortest way there: {}", broken.path),
                        format!("state: {}", json_text(&Value::from(broken.state.clone()))),
                    ],
                    None => cut.clone(),
                };
                TestResult { about: self.rule(name), failures, cases: found.states, unit: CaseUnit::States }
            })
            .collect();
        let mut actions: Vec<String> = Vec::new();
        if let Some(first) = found.errors.first() {
            actions.push(first.message.clone());
            actions.push(format!("shortest way there: {}", first.path));
        }
        actions.extend(found.never.iter().map(|name| format!("no reachable state allows \"{name}\"")));
        actions.extend(cut);
        results.push(TestResult {
            about: "Every action can happen and keeps to $state".into(),
            failures: actions,
            cases: found.states,
            unit: CaseUnit::States,
        });
        results
    }

    fn check(&self, resolution: &Result<Resolution<'_>, Fail>, invariant: &str, state: &Map, path: &Path) -> Option<Counterexample> {
        let counterexample =
            |problem| Counterexample { invariant: invariant.to_string(), path: path.clone(), state: state.clone(), problem };
        match self.holds(resolution, invariant) {
            Ok(true) => None,
            Ok(false) => Some(counterexample(None)),
            Err(p) => Some(counterexample(Some(p.to_string()))),
        }
    }

    fn holds(&self, resolution: &Result<Resolution<'_>, Fail>, invariant: &str) -> Result<bool, Fail> {
        let item = self.item("$invariants", invariant).map_err(|e| Box::new(e.problems[0].clone()))?;
        let tree = &self.source().tree;
        match tree.get(item, "holds").filter(|e| tree.entry(*e).key.kind() == KeyKind::Formula) {
            Some(holds) => self.flag(resolution, tree.entry(holds).value),
            None => Ok(true),
        }
    }

    /// A formula that must be true or false: null, as from a misspelt comparison, is a mistake and not a no.
    fn flag(&self, resolution: &Result<Resolution<'_>, Fail>, node: NodeId) -> Result<bool, Fail> {
        let value = match resolution {
            Ok(r) => r.part(node)?,
            Err(p) => return Err(p.clone()),
        };
        match value {
            Value::Bool(b) => Ok(b),
            other => {
                let at = self.source().tree.place(node);
                Err(Box::new(Problem {
                    file: at.file,
                    line: at.line,
                    column: at.column,
                    key: at.key,
                    message: format!("must be true or false; it is {}", json_text(&other)),
                    severity: Severity::Error,
                }))
            }
        }
    }

    fn item(&self, keyword: &str, name: &str) -> Result<NodeId, ResolveError> {
        let tree = &self.source().tree;
        tree.get(self.source().root, keyword)
            .map(|e| tree.entry(e).value)
            .and_then(|map| tree.get(map, name))
            .map(|e| tree.entry(e).value)
            .filter(|n| tree.is_map(*n))
            .ok_or_else(|| ResolveError {
                problems: vec![whole_file(self.document.file(), format!("there is no \"{name}\" under {keyword}"))],
            })
    }

    fn names(&self, keyword: &str) -> Vec<String> {
        let tree = &self.source().tree;
        match tree.get(self.source().root, keyword).map(|e| tree.entry(e).value) {
            Some(map) => tree.entries_of(map).iter().map(|e| tree.entry(*e).key.name.to_string()).collect(),
            None => Vec::new(),
        }
    }

    /// One text per state, whatever the order of its fields.
    fn key(&self, state: &Map) -> String {
        let values: Vec<Value> =
            self.source().state.declared.keys().map(|name| state.get(name.as_str()).cloned().unwrap_or(Value::Null)).collect();
        json_text(&Value::from(values))
    }
}
