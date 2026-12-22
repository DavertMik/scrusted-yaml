//! A loaded file: its data with formulas kept as formulas, and the way to compute them (SPEC 5.4).

use indexmap::IndexMap;
use rustc_hash::FxHashMap as HashMap;
use scrusted_feel::{EvalOptions, Map, Value};
use std::sync::{Arc, RwLock};

use crate::checker::Checked;
use crate::marker::Markers;
use crate::node::{EntryId, KeyKind, NodeId};
use crate::problem::{Problem, Problems};
use crate::resolution::{HostFunctions, Resolution};
use crate::scope::{Expression, Scope, Target};
use crate::source::{HostFunctionDecl, Model, Variable};

/// One marked key of a loaded file: what is written under it, and the value its marker gave.
#[derive(Clone)]
pub struct MarkedKey {
    inner: Arc<DocInner>,
    entry: EntryId,
}

impl MarkedKey {
    /// The path of the key, as problems name it: `stages.build.check.$value!sh`.
    pub fn path(&self) -> String {
        self.inner.model.tree.entry_path(self.entry)
    }

    /// The marker name.
    pub fn marker(&self) -> String {
        self.inner.model.tree.entry(self.entry).key.marker_name().to_string()
    }

    /// The value as written.
    pub fn source(&self) -> Value {
        let tree = &self.inner.model.tree;
        tree.to_data(tree.entry(self.entry).value)
    }

    /// What the marker function returned, or what the application set since.
    pub fn value(&self) -> Value {
        self.inner.marked_value(self.entry)
    }

    /// Sets the value the next resolve reads (SPEC 4.6).
    pub fn set(&self, value: Value) {
        if let Some(cell) = self.inner.marked.get(&self.entry) {
            *cell.write().unwrap_or_else(|e| e.into_inner()) = (value, true);
        }
    }
}

/// The result of one test of `$tests`, or of one invariant checked in every reachable state.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TestResult {
    /// What the test says it checks.
    pub about: String,
    /// One line per expectation that did not hold.
    pub failures: Vec<String>,
    /// How many combinations of variables the test tried (1 without `for`), or how many states an
    /// invariant was checked in.
    pub cases: usize,
    /// What `cases` counts.
    pub unit: CaseUnit,
}

/// What [`TestResult::cases`] counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CaseUnit {
    /// Combinations of variables of a test of `$tests`.
    Cases,
    /// States of a model an invariant or the actions were checked in.
    States,
}

impl CaseUnit {
    /// The word: `cases` or `states`.
    pub fn as_str(&self) -> &'static str {
        match self {
            CaseUnit::Cases => "cases",
            CaseUnit::States => "states",
        }
    }
}

impl std::fmt::Display for CaseUnit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl TestResult {
    /// A result of one case.
    pub fn new(about: impl Into<String>, failures: Vec<String>) -> TestResult {
        TestResult { about: about.into(), failures, cases: 1, unit: CaseUnit::Cases }
    }

    /// True when every expectation held.
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Options of `resolve` (SPEC 5.5).
#[derive(Clone, Default)]
pub struct ResolveOptions {
    /// Declared `$functions`, by name.
    pub functions: crate::api::Functions,
    /// `now()` and `today()`; the system clock when None.
    pub clock: Option<scrusted_feel::Clock>,
    /// Every "null, not reported" case of SPEC 3.4 is an error.
    pub strict_nulls: bool,
    /// The limits of SPEC 7.
    pub limits: scrusted_feel::Limits,
    /// The state formulas read as `state.NAME`: every field of `$state`. The defaults when None.
    pub state: Option<Map>,
}

impl ResolveOptions {
    /// Adds a host function taking and giving values.
    pub fn function(mut self, name: &str, f: impl Fn(&[Value]) -> Result<Value, scrusted_feel::HostError> + Send + Sync + 'static) -> Self {
        self.functions = self.functions.add_raw(name, f);
        self
    }

    /// Sets the functions.
    pub fn functions(mut self, functions: crate::api::Functions) -> Self {
        self.functions = functions;
        self
    }

    /// Sets the state formulas read as `state.NAME`.
    pub fn state(mut self, state: impl Into<Map>) -> Self {
        self.state = Some(state.into());
        self
    }

    pub(crate) fn eval_options(&self) -> EvalOptions {
        EvalOptions { clock: self.clock.clone(), strict_nulls: self.strict_nulls, limits: self.limits }
    }
}

impl std::fmt::Debug for ResolveOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolveOptions").field("functions", &self.functions).field("strict_nulls", &self.strict_nulls).finish()
    }
}

/// What a resolve that fails reports.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolveError {
    /// The problems; the first is where it failed.
    pub problems: Vec<Problem>,
}

impl ResolveError {
    /// The file of the first problem.
    pub fn file(&self) -> &str {
        self.problems.first().map(|p| p.file.as_str()).unwrap_or("")
    }

    /// The key of the first problem.
    pub fn key(&self) -> &str {
        self.problems.first().map(|p| p.key.as_str()).unwrap_or("")
    }

    /// The message of the first problem.
    pub fn message(&self) -> &str {
        self.problems.first().map(|p| p.message.as_str()).unwrap_or("")
    }
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::problem::error_text(&self.problems))
    }
}

impl std::error::Error for ResolveError {}

/// The shared inside of a document.
pub struct DocInner {
    pub(crate) model: Model,
    pub(crate) checked: Checked,
    pub(crate) imports: IndexMap<String, Document>,
    pub(crate) markers: Markers,
    pub(crate) marked: HashMap<EntryId, RwLock<(Value, bool)>>,
    pub(crate) marked_order: Vec<EntryId>,
}

impl DocInner {
    pub(crate) fn marked_value(&self, e: EntryId) -> Value {
        self.marked.get(&e).map(|c| c.read().unwrap_or_else(|e| e.into_inner()).0.clone()).unwrap_or(Value::Null)
    }

    pub(crate) fn marked_set(&self, e: EntryId) -> bool {
        self.marked.get(&e).is_some_and(|c| c.read().unwrap_or_else(|e| e.into_inner()).1)
    }
}

/// A loaded file. Immutable apart from marked values the application sets; cheap to clone and
/// share between threads.
#[derive(Clone)]
pub struct Document {
    pub(crate) inner: Arc<DocInner>,
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document").field("file", &self.inner.model.file).finish()
    }
}

/// A node of the file as `Document::data` shows it.
#[derive(Debug, Clone)]
pub enum Data {
    /// Plain data.
    Value(Value),
    /// A formula: its source and the names it reads.
    Formula {
        /// As written.
        source: String,
        /// The names it reads: `vars.URL`, `b.c`.
        reads: Vec<String>,
    },
    /// Text with `{{ }}`.
    Text {
        /// As written.
        source: String,
        /// The names it reads.
        reads: Vec<String>,
    },
    /// A map, keys without markers.
    Map(IndexMap<String, Data>),
    /// A list.
    List(Vec<Data>),
    /// What a marker function returned.
    Marked(Value),
}

impl Document {
    pub(crate) fn build(
        model: Model,
        checked: Checked,
        imports: IndexMap<String, Document>,
        markers: Markers,
        problems: &mut Problems,
    ) -> Document {
        let mut marked = HashMap::default();
        let mut marked_order = Vec::new();
        {
            let scope = Scope { model: &model, shapes: &checked.shapes };
            let tree = &model.tree;
            // walk in file order
            let mut order = Vec::new();
            fn walk(tree: &crate::node::Tree, model: &Model, node: NodeId, scope: &Scope<'_>, checked: &Checked, out: &mut Vec<EntryId>) {
                for item in tree.items(node) {
                    walk(tree, model, *item, scope, checked, out);
                }
                let own: Vec<EntryId> = if node == model.root { model.data() } else { tree.entries_of(node).to_vec() };
                for e in own {
                    let entry = tree.entry(e);
                    if entry.key.kind() == KeyKind::Marked {
                        out.push(e);
                    } else {
                        walk(tree, model, entry.value, scope, checked, out);
                    }
                    let mut holder = e;
                    while let Some(base) = tree.entry(holder).base {
                        if !reads_base(scope, checked, holder) {
                            break;
                        }
                        if tree.entry(base).key.kind() == KeyKind::Marked {
                            out.push(base);
                        } else {
                            walk(tree, model, tree.entry(base).value, scope, checked, out);
                        }
                        holder = base;
                    }
                }
            }
            walk(tree, &model, model.root, &scope, &checked, &mut order);
            for e in order {
                let entry = tree.entry(e);
                let marker = entry.key.marker_name().to_string();
                let at = tree.entry_place(e);
                match markers.functions.get(&marker) {
                    Some(Some(f)) => {
                        let source = tree.to_data(entry.value);
                        match f(&source) {
                            Ok(out) => {
                                marked.insert(e, RwLock::new((out.into_value(), false)));
                                marked_order.push(e);
                            }
                            Err(error) => problems.error(&at, format!("the function of the marker \"{marker}\" failed: {error}")),
                        }
                    }
                    _ => problems
                        .error(&at, format!("the marker \"{marker}\" was registered by name only; loading a file needs its function")),
                }
            }
        }
        Document { inner: Arc::new(DocInner { model, checked, imports, markers, marked, marked_order }) }
    }

    /// The name of the file.
    pub fn file(&self) -> &str {
        &self.inner.model.file
    }

    /// The variables the file declares under `$vars`.
    pub fn vars(&self) -> Vec<Variable> {
        self.inner.model.variables.declared.values().cloned().collect()
    }

    /// The functions the file declares for the application to pass.
    pub fn functions(&self) -> Vec<HostFunctionDecl> {
        self.inner.model.hosted.values().cloned().collect()
    }

    /// Every marked key, in file order.
    pub fn marked(&self) -> Vec<MarkedKey> {
        self.inner.marked_order.iter().map(|e| MarkedKey { inner: self.inner.clone(), entry: *e }).collect()
    }

    /// The file as a tree: formulas as formulas, markers removed from key names.
    pub fn data(&self) -> Data {
        self.data_of(self.inner.model.root)
    }

    fn data_of(&self, node: NodeId) -> Data {
        let inner = &self.inner;
        let tree = &inner.model.tree;
        if let Some(expression) = inner.checked.expressions.get(&node) {
            let reads = inner.checked.reads.get(&node).cloned().unwrap_or_default();
            let source = expression.source().to_string();
            return match expression {
                Expression::Formula(_) => {
                    Data::Formula { source: tree.scalar_of(node).map(|s| s.source.to_string()).unwrap_or(source), reads }
                }
                Expression::Text(_) => Data::Text { source, reads },
            };
        }
        if tree.is_list(node) {
            return Data::List(tree.items(node).iter().map(|i| self.data_of(*i)).collect());
        }
        if tree.is_map(node) {
            let entries = if node == inner.model.root { inner.model.data() } else { tree.entries_of(node).to_vec() };
            let mut out = IndexMap::new();
            for e in entries {
                let entry = tree.entry(e);
                let value =
                    if entry.key.kind() == KeyKind::Marked { Data::Marked(inner.marked_value(e)) } else { self.data_of(entry.value) };
                out.insert(entry.key.name.to_string(), value);
            }
            return Data::Map(out);
        }
        Data::Value(tree.to_data(node))
    }

    /// All variables in, all values out (SPEC 5.5).
    pub fn resolve(&self, vars: &(impl crate::api::AsVars + ?Sized), options: &ResolveOptions) -> Result<Value, ResolveError> {
        let vars = vars.as_vars();
        let resolution = Resolution::in_state(&self.inner, vars, &options.functions.0, options.eval_options(), options.state.as_ref())
            .map_err(|p| ResolveError { problems: vec![*p] })?;
        resolution.run().map_err(|p| ResolveError { problems: vec![*p] })
    }

    /// The formal part of the file: `$state`, `$actions` and `$invariants` (SPEC 4.13). With it a
    /// test walks the application and the file side by side. `vars` and `options` are those of
    /// `resolve`; `options.state` is not used.
    pub fn model(&self, vars: &(impl crate::api::AsVars + ?Sized), options: &ResolveOptions) -> Result<crate::model::Model, ResolveError> {
        if !self.inner.model.has_state() {
            let message = format!("{} has no $state, so it has no model", self.file());
            return Err(ResolveError { problems: vec![crate::model::whole_file(self.file(), message)] });
        }
        Ok(crate::model::Model::new(self.clone(), vars.as_vars().clone(), options.clone()))
    }

    /// Resolves into any `Deserialize` type: `$value` maps with `#[serde(rename = "$value")]`.
    pub fn resolve_as<T: serde::de::DeserializeOwned>(
        &self,
        vars: &(impl crate::api::AsVars + ?Sized),
        options: &ResolveOptions,
    ) -> Result<T, ResolveError> {
        let value = self.resolve(vars, options)?;
        scrusted_feel::serde_value::from_value(value).map_err(|e| ResolveError {
            problems: vec![Problem {
                file: self.file().to_string(),
                line: 0,
                column: 0,
                key: String::new(),
                message: format!("the result does not fit the type {}: {}", std::any::type_name::<T>(), e.0),
                severity: crate::problem::Severity::Error,
            }],
        })
    }

    /// The file as a formula of another file reads it.
    pub(crate) fn view(&self, vars: &Map, functions: &HostFunctions, options: EvalOptions) -> Result<Value, Vec<Problem>> {
        let resolution = Resolution::new(&self.inner, vars, functions, options).map_err(|p| vec![*p])?;
        resolution.view().map_err(|p| vec![*p])
    }

    /// Runs the file's `$tests` (SPEC 4.8): examples with `expect`, and properties with `holds!`
    /// and `for`. A file with `$actions` or `$invariants` is also explored: one result per invariant,
    /// checked in every reachable state, and one for the actions (SPEC 4.13).
    pub fn test(&self, options: &ResolveOptions) -> Vec<TestResult> {
        let model = &self.inner.model;
        let resolve = |vars: &Map| Resolution::new(&self.inner, vars, &options.functions.0, options.eval_options());
        let mut results: Vec<TestResult> = model
            .tests()
            .iter()
            .enumerate()
            .map(|(index, test)| {
                let spec = test.as_map().cloned().unwrap_or_default();
                let about = spec.get("about").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(|| format!("test {}", index + 1));
                let outcome = crate::property::Property { spec: &spec, variables: &model.variables, resolve: &resolve }.run();
                TestResult { about, failures: outcome.failures, cases: outcome.cases, unit: CaseUnit::Cases }
            })
            .collect();
        let root = model.root;
        if model.tree.get(root, "$actions").is_some() || model.tree.get(root, "$invariants").is_some() {
            match self.model(&Map::new(), options) {
                Ok(formal) => results.extend(formal.results()),
                Err(e) => results.push(TestResult::new("The model", e.problems.iter().map(|p| p.to_string()).collect())),
            }
        }
        results
    }

    /// The merged form (SPEC 4.11): one file with the base applied, as data.
    pub fn merged(&self) -> Value {
        let inner = &self.inner;
        let scope = Scope { model: &inner.model, shapes: &inner.checked.shapes };
        let reads = |e: EntryId| reads_base(&scope, &inner.checked, e);
        crate::merged::write(&inner.model.tree, inner.model.root, &reads)
    }

    /// The merged form as YAML text.
    pub fn merged_text(&self) -> String {
        crate::yaml_out::to_yaml(&self.merged())
    }

    /// The parsed formula or template of a node, for tools.
    pub fn expressions(&self) -> usize {
        self.inner.checked.expressions.len()
    }
}

/// True when a formula under the entry reads `base` and means this entry's base.
pub(crate) fn reads_base(scope: &Scope<'_>, checked: &Checked, entry: EntryId) -> bool {
    let tree = &scope.model.tree;
    let Some(base) = tree.entry(entry).base else { return false };
    fn visit(scope: &Scope<'_>, checked: &Checked, node: NodeId, base: EntryId) -> bool {
        let tree = &scope.model.tree;
        if let Some(expression) = checked.expressions.get(&node) {
            for f in expression.formulas() {
                for r in f.references() {
                    if &*r.head == "base" && scope.resolve(node, r) == Target::Base(base) {
                        return true;
                    }
                }
            }
        }
        if tree.items(node).iter().any(|i| visit(scope, checked, *i, base)) {
            return true;
        }
        tree.entries_of(node).iter().any(|e| {
            let entry = tree.entry(*e);
            visit(scope, checked, entry.value, base) || entry.base.is_some_and(|b| visit(scope, checked, tree.entry(b).value, base))
        })
    }
    visit(scope, checked, tree.entry(entry).value, base)
}
