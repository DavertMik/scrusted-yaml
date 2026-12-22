//! One call of `resolve`: all variables in, all values out. Each formula is computed when first
//! read, once (SPEC 4.4).

use indexmap::IndexMap;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use scrusted_feel::{Budget, Env, EvalError, EvalOptions, EvalResult, Function, Map, Reference, Template, TemplatePart, Value};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use crate::document::DocInner;
use crate::node::{EntryId, KeyKind, NodeId, NodeKind, Tree};
use crate::problem::{Place, Problem, Severity};
use crate::scope::{Expression, Scope, Target};

/// A failure of resolve: the problem, with where and why.
pub type Fail = Box<Problem>;

type R<T> = Result<T, Fail>;

/// What a name means at a reader: the reader, the name, whether it is called, whether at the top.
type TargetKey = (NodeId, Arc<str>, bool, bool);

/// The items of a list as they are in the result, each with the frame it is computed in.
type Items = Rc<Vec<(NodeId, usize)>>;

/// The values of one place in the file. A `$each!` item has its own per value.
struct Frame {
    owner: Option<NodeId>,
    value: Value,
    parent: Option<usize>,
    values: RefCell<HashMap<NodeId, Value>>,
    open: RefCell<HashSet<NodeId>>,
    lists: RefCell<HashMap<NodeId, Items>>,
    maps: RefCell<HashMap<NodeId, Rc<Vec<EntryId>>>>,
    views: RefCell<HashMap<NodeId, Value>>,
}

impl Frame {
    fn new(owner: Option<NodeId>, value: Value, parent: Option<usize>) -> Frame {
        Frame {
            owner,
            value,
            parent,
            values: Default::default(),
            open: Default::default(),
            lists: Default::default(),
            maps: Default::default(),
            views: Default::default(),
        }
    }
}

/// Functions the application passes to `resolve`, by name (SPEC 5.8).
pub type HostFunctions = IndexMap<String, scrusted_feel::HostFn>;

/// One resolve.
pub struct Resolution<'d> {
    doc: &'d DocInner,
    scope: Scope<'d>,
    pub(crate) budget: Budget,
    vars: Map,
    functions: &'d HostFunctions,
    frames: RefCell<Vec<Rc<Frame>>>,
    read: RefCell<HashMap<EntryId, Value>>,
    definitions: RefCell<HashMap<EntryId, Value>>,
    defining: RefCell<HashSet<EntryId>>,
    documents: RefCell<HashMap<String, Value>>,
    broken: RefCell<Vec<Problem>>,
    check_rules: std::cell::Cell<bool>,
    data: Rc<Vec<EntryId>>,
    targets: RefCell<HashMap<TargetKey, Target>>,
    /// The fields of `$state` as formulas read them.
    state: Map,
    /// The variables the formulas computed so far read, by name, in the order read.
    vars_read: RefCell<indexmap::IndexSet<String>>,
}

fn problem(at: Place, message: impl Into<String>) -> Fail {
    Box::new(Problem { file: at.file, line: at.line, column: at.column, key: at.key, message: message.into(), severity: Severity::Error })
}

fn json_of(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        other => scrusted_feel::json::to_json(other).to_string(),
    }
}

/// Where a function value was made: the reader and its frame.
struct Origin {
    doc: usize,
    reader: NodeId,
    frame: usize,
}

struct FileEnv<'r, 'd> {
    res: &'r Resolution<'d>,
    reader: NodeId,
    frame: usize,
    /// A formula at the top of the file, not in it: a key under `expect` of `$tests`.
    top: bool,
}

impl<'d> Resolution<'d> {
    /// Checks the variables and functions; computes nothing yet.
    pub fn new(doc: &'d DocInner, input: &Map, functions: &'d HostFunctions, options: EvalOptions) -> R<Resolution<'d>> {
        Resolution::in_state(doc, input, functions, options, None)
    }

    /// The same, with formulas reading `state.NAME` from a state: the defaults of `$state` when None.
    pub fn in_state(
        doc: &'d DocInner,
        input: &Map,
        functions: &'d HostFunctions,
        options: EvalOptions,
        state: Option<&Map>,
    ) -> R<Resolution<'d>> {
        let scope = Scope { model: &doc.model, shapes: &doc.checked.shapes };
        let vv = doc.model.variables.values(input);
        let tree = &doc.model.tree;
        let root = doc.model.root;
        let at = |name: &str| tree.get(root, name).map(|e| tree.entry_place(e)).unwrap_or_else(|| tree.place(root));
        if !vv.missing.is_empty() {
            let s = if vv.missing.len() > 1 { "s" } else { "" };
            return Err(problem(at("$vars"), format!("missing required variable{s}: {}", vv.missing.join(", "))));
        }
        if !vv.mismatches.is_empty() {
            return Err(problem(at("$vars"), vv.mismatches.join("; ")));
        }
        let state = state.cloned().unwrap_or_else(|| doc.model.start());
        let misfits = doc.model.misfits(&state);
        if !misfits.is_empty() {
            return Err(problem(at("$state"), misfits.join("; ")));
        }
        let mut wrong = Vec::new();
        for name in doc.model.hosted.keys() {
            if !functions.contains_key(name) {
                wrong.push(format!("the function \"{name}\" is declared in $functions for the application to pass; it was not passed"));
            }
        }
        for name in functions.keys() {
            if !doc.model.hosted.contains_key(name) {
                wrong.push(format!("the function \"{name}\" is passed to resolve, but the file does not declare it under $functions"));
            }
        }
        if !wrong.is_empty() {
            return Err(problem(at("$functions"), wrong.join("; ")));
        }
        Ok(Resolution {
            doc,
            scope,
            budget: Budget::new(options),
            vars: vv.values,
            functions,
            frames: RefCell::new(vec![Rc::new(Frame::new(None, Value::Null, None))]),
            read: Default::default(),
            definitions: Default::default(),
            defining: Default::default(),
            documents: Default::default(),
            broken: Default::default(),
            check_rules: std::cell::Cell::new(true),
            data: Rc::new(doc.model.data()),
            targets: Default::default(),
            state,
            vars_read: Default::default(),
        })
    }

    fn tree(&self) -> &'d Tree {
        &self.doc.model.tree
    }

    fn frame(&self, i: usize) -> Rc<Frame> {
        self.frames.borrow()[i].clone()
    }

    fn fail<T>(&self, at: Place, message: impl Into<String>) -> R<T> {
        Err(problem(at, message))
    }

    /// The whole file as plain data: no formulas left, structure keywords applied.
    pub fn run(&self) -> R<Value> {
        let root = self.doc.model.root;
        self.check_rules.set(true);
        let _ = self.output(root, 0)?;
        let broken = self.broken.borrow().clone();
        if let Some(first) = broken.into_iter().next() {
            return Err(Box::new(first));
        }
        // a second pass, all cached: marked values that a formula read hold what was read
        self.check_rules.set(false);
        self.output(root, 0)
    }

    /// One node computed on its own, such as the `when!` of an action or the `set` of one.
    pub fn part(&self, node: NodeId) -> R<Value> {
        self.output(node, 0)
    }

    /// The variables the formulas computed so far read, in the order first read.
    pub fn vars_read(&self) -> Vec<String> {
        self.vars_read.borrow().iter().cloned().collect()
    }

    /// The file as a formula of another file sees it.
    pub fn view(&self) -> R<Value> {
        self.view_of(self.doc.model.root, 0)
    }

    /// A key under `expect` of `$tests`: a path through the file as problems name it, or else a formula.
    pub fn probe(&self, source: &str) -> R<Value> {
        let tree = self.tree();
        let mut parts = source.split('.');
        let head = parts.next().unwrap_or("");
        let path: Vec<Arc<str>> = parts.map(Into::into).collect();
        let root = self.doc.model.root;
        let effective = self.effective(root, 0)?;
        if let Some(start) = effective.iter().copied().find(|e| &*tree.entry(*e).key.name == head)
            && !tree.entry(start).key.keyword()
        {
            let find = |map: NodeId, name: &str| {
                self.effective(map, 0).ok().and_then(|es| es.iter().copied().find(|e| &*tree.entry(*e).key.name == name))
            };
            let reach = self.scope.walk(start, &path, &find);
            if reach.rest().is_empty() {
                return match reach.entry {
                    Some(e) => self.entry_view(e, 0),
                    None => self.view_of(reach.node, 0),
                };
            }
        }
        let at = Place { file: self.doc.model.file.clone(), line: 0, column: 0, key: source.to_string() };
        let formula = scrusted_feel::Formula::parse(source).map_err(|e| problem(at.clone(), e.message))?;
        let env = FileEnv { res: self, reader: root, frame: 0, top: true };
        formula.evaluate(&env, &self.budget).map_err(|e| self.eval_fail(at, e))
    }

    // ── the result ──

    fn output(&self, node: NodeId, frame: usize) -> R<Value> {
        let tree = self.tree();
        if self.doc.checked.expressions.contains_key(&node) {
            return self.compute(node, frame);
        }
        match &tree.node(node).kind {
            NodeKind::Scalar(s) => Ok(s.value.clone()),
            NodeKind::List(_) => {
                let items = self.items(node, frame)?;
                let mut out = Vec::with_capacity(items.len());
                for (item, f) in items.iter() {
                    out.push(self.output(*item, *f)?);
                }
                Ok(Value::from(out))
            }
            NodeKind::Map(_) => {
                let mut out = Map::new();
                for e in self.effective(node, frame)?.iter().copied() {
                    let entry = tree.entry(e);
                    let name = entry.key.name.clone();
                    if entry.key.keyword() && &*name != "$value" {
                        continue;
                    }
                    if self.is_computed_marker(e) {
                        let value = self.output(entry.value, frame)?;
                        out.insert(name, self.call_marker(e, &value)?);
                    } else if entry.key.kind() == KeyKind::Marked {
                        let value = match self.read.borrow().get(&e) {
                            Some(v) => v.clone(),
                            None => self.doc.marked_value(e),
                        };
                        out.insert(name, value);
                    } else if !tree.is_map(entry.value) || self.kept(entry.value, frame)? {
                        out.insert(name, self.output(entry.value, frame)?);
                    }
                }
                if self.check_rules.get() {
                    self.rules(node, frame)?;
                }
                Ok(Value::from(out))
            }
        }
    }

    // ── what a formula sees ──

    fn view_of(&self, node: NodeId, frame: usize) -> R<Value> {
        let tree = self.tree();
        if self.doc.checked.expressions.contains_key(&node) {
            return self.compute(node, frame);
        }
        if let NodeKind::Scalar(s) = &tree.node(node).kind {
            return Ok(s.value.clone());
        }
        // a map or a list is built once per resolve (and per `$each!` value)
        let own = self.frame_for(node, frame);
        if let Some(v) = self.frame(own).views.borrow().get(&node) {
            return Ok(v.clone());
        }
        let value = self.build_view(node, own)?;
        self.frame(own).views.borrow_mut().insert(node, value.clone());
        Ok(value)
    }

    fn build_view(&self, node: NodeId, frame: usize) -> R<Value> {
        let tree = self.tree();
        match &tree.node(node).kind {
            NodeKind::Scalar(s) => Ok(s.value.clone()),
            NodeKind::List(_) => {
                let items = self.items(node, frame)?;
                let mut out = Vec::with_capacity(items.len());
                for (item, f) in items.iter() {
                    out.push(self.view_of(*item, *f)?);
                }
                Ok(Value::from(out))
            }
            NodeKind::Map(_) => {
                if let Some(v) = tree.get(node, "$value") {
                    return self.entry_view(v, frame);
                }
                let mut out = Map::new();
                for e in self.effective(node, frame)?.iter().copied() {
                    let entry = tree.entry(e);
                    if entry.key.keyword() {
                        continue;
                    }
                    if !tree.is_map(entry.value) || entry.key.kind() != KeyKind::Plain || self.kept(entry.value, frame)? {
                        out.insert(entry.key.name.clone(), self.entry_view(e, frame)?);
                    }
                }
                Ok(Value::from(out))
            }
        }
    }

    fn entry_view(&self, e: EntryId, frame: usize) -> R<Value> {
        let entry = self.tree().entry(e);
        if entry.key.kind() == KeyKind::Marked { self.marker_value(e, frame) } else { self.view_of(entry.value, frame) }
    }

    fn is_computed_marker(&self, e: EntryId) -> bool {
        let entry = self.tree().entry(e);
        entry.key.kind() == KeyKind::Marked && self.doc.markers.computed.contains(entry.key.marker_name())
    }

    fn call_marker(&self, e: EntryId, value: &Value) -> R<Value> {
        let entry = self.tree().entry(e);
        let marker = entry.key.marker_name();
        match self.doc.markers.functions.get(marker) {
            Some(Some(f)) => match f(value) {
                Ok(out) => Ok(out.into_value()),
                Err(error) => self.fail(self.tree().entry_place(e), format!("the function of the marker \"{marker}\" failed: {error}")),
            },
            _ => Ok(value.clone()),
        }
    }

    /// A marker's value as a formula reads it (SPEC 4.6): a boolean, a list or a map as it is;
    /// a host value through `read()`; anything else as text, where "1" is true and "0" false. Once.
    fn marker_value(&self, e: EntryId, frame: usize) -> R<Value> {
        if let Some(v) = self.read.borrow().get(&e) {
            return Ok(v.clone());
        }
        let set = self.doc.marked_set(e);
        let raw = if self.is_computed_marker(e) && !set {
            let value = self.view_of(self.tree().entry(e).value, frame)?;
            self.call_marker(e, &value)?
        } else {
            self.doc.marked_value(e)
        };
        let raw = match raw {
            Value::Host(h) => match h.read() {
                Ok(v) => v,
                Err(error) => {
                    let marker = self.tree().entry(e).key.marker_name().to_string();
                    return self.fail(self.tree().entry_place(e), format!("reading the value of the marker \"{marker}\" failed: {error}"));
                }
            },
            other => other,
        };
        let value = match raw {
            Value::Null => Value::Null,
            v @ (Value::Bool(_) | Value::List(_) | Value::Map(_)) => v,
            Value::String(s) if &*s == "1" => Value::Bool(true),
            Value::String(s) if &*s == "0" => Value::Bool(false),
            Value::String(s) => Value::String(s),
            Value::Number(n) if n == rust_decimal::Decimal::ONE => Value::Bool(true),
            Value::Number(n) if n.is_zero() => Value::Bool(false),
            other => Value::from(other.to_text()),
        };
        self.read.borrow_mut().insert(e, value.clone());
        Ok(value)
    }

    // ── structure: $if, $unless, $each, $when ──

    fn kept(&self, node: NodeId, frame: usize) -> R<bool> {
        let tree = self.tree();
        if !tree.is_map(node) {
            return Ok(true);
        }
        if let Some(c) = tree.get(node, "$if")
            && !self.flag(c, frame)?
        {
            return Ok(false);
        }
        if let Some(c) = tree.get(node, "$unless")
            && self.flag(c, frame)?
        {
            return Ok(false);
        }
        Ok(true)
    }

    fn flag(&self, e: EntryId, frame: usize) -> R<bool> {
        let entry = self.tree().entry(e);
        let value = self.compute(entry.value, frame)?;
        match value {
            Value::Bool(b) => Ok(b),
            other => self.fail(
                self.tree().entry_place(e),
                format!(
                    "{} must be true or false; it is {}. FEEL has no truthiness: compare, for example \"x != null\"",
                    entry.key.name,
                    json_of(&other)
                ),
            ),
        }
    }

    /// The frame a node is computed in: the nearest one whose item holds the node.
    fn frame_for(&self, node: NodeId, mut frame: usize) -> usize {
        loop {
            let f = self.frame(frame);
            match (f.owner, f.parent) {
                (Some(owner), Some(parent)) if !self.tree().within(node, owner) => frame = parent,
                _ => return frame,
            }
        }
    }

    fn given(&self, owner: NodeId, mut frame: usize) -> Value {
        loop {
            let f = self.frame(frame);
            if f.owner == Some(owner) {
                return f.value.clone();
            }
            match f.parent {
                Some(p) => frame = p,
                None => return Value::Null,
            }
        }
    }

    fn items(&self, list: NodeId, from: usize) -> R<Items> {
        let frame = self.frame_for(list, from);
        if let Some(items) = self.frame(frame).lists.borrow().get(&list) {
            return Ok(items.clone());
        }
        let tree = self.tree();
        let mut items = Vec::new();
        for item in tree.items(list).iter().copied() {
            let each = if tree.is_map(item) { tree.get(item, "$each") } else { None };
            let Some(each) = each else {
                if self.kept(item, frame)? {
                    items.push((item, frame));
                }
                continue;
            };
            let values = self.compute(tree.entry(each).value, frame)?;
            let Value::List(values) = values else {
                return self.fail(tree.entry_place(each), format!("$each needs a list; it is {}", json_of(&values)));
            };
            self.budget.check_list(values.len()).map_err(|e| problem(tree.entry_place(each), e.message))?;
            for value in values.iter() {
                let own = {
                    let mut frames = self.frames.borrow_mut();
                    frames.push(Rc::new(Frame::new(Some(item), value.clone(), Some(frame))));
                    frames.len() - 1
                };
                if self.kept(item, own)? {
                    items.push((item, own));
                }
            }
        }
        let items = Rc::new(items);
        self.frame(frame).lists.borrow_mut().insert(list, items.clone());
        Ok(items)
    }

    /// The entries of a map after its `$when` cases.
    fn effective(&self, map: NodeId, from: usize) -> R<Rc<Vec<EntryId>>> {
        let tree = self.tree();
        let top = map == self.doc.model.root;
        if tree.get(map, "$when").is_none() {
            if top {
                return Ok(self.data.clone());
            }
            let frame = self.frame_for(map, from);
            if let Some(entries) = self.frame(frame).maps.borrow().get(&map) {
                return Ok(entries.clone());
            }
            let entries = Rc::new(tree.entries_of(map).to_vec());
            self.frame(frame).maps.borrow_mut().insert(map, entries.clone());
            return Ok(entries);
        }
        let frame = self.frame_for(map, from);
        if let Some(entries) = self.frame(frame).maps.borrow().get(&map) {
            return Ok(entries.clone());
        }
        let mut by_name: IndexMap<Arc<str>, EntryId> = IndexMap::new();
        let own = if top { self.doc.model.data() } else { tree.entries_of(map).to_vec() };
        for e in own {
            let entry = tree.entry(e);
            if &*entry.key.name != "$when" {
                by_name.insert(entry.key.name.clone(), e);
            }
        }
        let mut matched = false;
        for case in tree.cases(map) {
            let otherwise = tree.get(case, "$else").is_some();
            let applies = if otherwise { !matched } else { self.kept(case, frame)? };
            if !applies {
                continue;
            }
            if !otherwise {
                matched = true;
            }
            for e in tree.entries_of(case) {
                let entry = tree.entry(*e);
                if !entry.key.keyword() {
                    by_name.insert(entry.key.name.clone(), *e);
                }
            }
        }
        let entries = Rc::new(by_name.into_values().collect::<Vec<_>>());
        self.frame(frame).maps.borrow_mut().insert(map, entries.clone());
        Ok(entries)
    }

    /// The rules of a schema, checked on one item; a marked field is seen as written.
    fn rules(&self, map: NodeId, frame: usize) -> R<()> {
        let Some(shape) = self.doc.checked.shapes.get(&map) else { return Ok(()) };
        if shape.rules.is_empty() {
            return Ok(());
        }
        let tree = self.tree();
        let entries = self.effective(map, frame)?;
        let mut context = Map::new();
        for name in shape.fields.keys() {
            let value = match entries.iter().copied().find(|e| *tree.entry(*e).key.name == **name) {
                None => Value::Null,
                Some(e) if tree.entry(e).key.kind() == KeyKind::Marked => tree.to_data(tree.entry(e).value),
                Some(e) => self.entry_view(e, frame)?,
            };
            context.insert(name.as_str().into(), value);
        }
        for rule in &shape.rules {
            if let Some(failure) = rule.failure(context.clone(), &self.budget.options) {
                let at = tree.place(map);
                self.broken.borrow_mut().push(*problem(at, failure));
            }
        }
        Ok(())
    }

    // ── formulas ──

    fn compute(&self, node: NodeId, from: usize) -> R<Value> {
        let frame_id = self.frame_for(node, from);
        let frame = self.frame(frame_id);
        if let Some(v) = frame.values.borrow().get(&node) {
            return Ok(v.clone());
        }
        let tree = self.tree();
        if !frame.open.borrow_mut().insert(node) {
            return self.fail(tree.at(node), "reads itself, directly or through other keys");
        }
        let result = self.compute_inner(node, frame_id);
        frame.open.borrow_mut().remove(&node);
        let value = result?;
        frame.values.borrow_mut().insert(node, value.clone());
        Ok(value)
    }

    fn compute_inner(&self, node: NodeId, frame: usize) -> R<Value> {
        let at = self.tree().at(node);
        let env = FileEnv { res: self, reader: node, frame, top: false };
        match self.doc.checked.expressions.get(&node) {
            Some(Expression::Formula(f)) => f.evaluate(&env, &self.budget).map_err(|e| self.eval_fail(at, e)),
            Some(Expression::Text(t)) => self.render(t, &env, at),
            None => Ok(Value::Null),
        }
    }

    fn render(&self, template: &Template, env: &FileEnv<'_, 'd>, at: Place) -> R<Value> {
        let mut out = String::new();
        for part in template.parts() {
            match part {
                TemplatePart::Text(t) => out.push_str(t),
                TemplatePart::Formula(f) => {
                    let v = f.evaluate(env, &self.budget).map_err(|e| self.eval_fail(at.clone(), e))?;
                    out.push_str(&v.to_text());
                }
            }
        }
        self.budget.check_text(out.len()).map_err(|e| problem(at, e.message))?;
        Ok(Value::from(out))
    }

    /// Keeps the values of secret variables out of a message (SPEC 4.5).
    fn redact(&self, message: String) -> String {
        let mut message = message;
        for name in self.doc.model.variables.secrets() {
            if let Some(value) = self.vars.get(name.as_str()) {
                let text = value.to_text();
                if text.chars().count() >= 3 {
                    message = message.replace(&text, "***");
                }
            }
        }
        message
    }

    fn eval_fail(&self, at: Place, error: EvalError) -> Fail {
        // An error raised deeper, at another key, is passed on as it is.
        if let Some(inner) = error.message.strip_prefix("\u{0}")
            && let Ok(p) = serde_json::from_str::<Problem>(inner)
        {
            return Box::new(p);
        }
        problem(at, self.redact(error.message))
    }

    /// A function of `$functions`, as a FEEL function value.
    fn definition(&self, e: EntryId) -> R<Value> {
        if let Some(v) = self.definitions.borrow().get(&e) {
            return Ok(v.clone());
        }
        let tree = self.tree();
        let at = tree.entry_place(e);
        let name = crate::source::Signature::new(&tree.entry(e).key.name).name;
        if !self.defining.borrow_mut().insert(e) {
            return self.fail(at, format!("the function \"{name}\" calls itself, directly or through other functions"));
        }
        let node = tree.entry(e).value;
        let result = self.compute_inner(node, 0);
        self.defining.borrow_mut().remove(&e);
        let value = match result? {
            Value::Function(f) => match &*f {
                Function::Feel { params, body, captured, origin, .. } => Value::Function(Arc::new(Function::Feel {
                    params: params.clone(),
                    body: body.clone(),
                    captured: captured.clone(),
                    origin: origin.clone(),
                    name: Some(name.as_str().into()),
                })),
                _ => Value::Function(f.clone()),
            },
            other => other,
        };
        self.definitions.borrow_mut().insert(e, value.clone());
        Ok(value)
    }

    fn hosted(&self, name: &str) -> Option<Value> {
        let call = self.functions.get(name)?.clone();
        Some(Value::Function(Arc::new(Function::Host { name: name.into(), call })))
    }

    fn imported(&self, name: &str) -> R<Value> {
        if let Some(v) = self.documents.borrow().get(name) {
            return Ok(v.clone());
        }
        let Some(doc) = self.doc.imports.get(name) else { return Ok(Value::Null) };
        let value =
            doc.view(&self.vars, self.functions, self.budget.options.clone()).map_err(|mut problems| Box::new(problems.remove(0)))?;
        self.documents.borrow_mut().insert(name.to_string(), value.clone());
        Ok(value)
    }

    /// What a name means for a formula at `reader`, computed.
    fn read_name(&self, reader: NodeId, frame: usize, top: bool, head: &str, path: &[Arc<str>], call: bool) -> R<Option<(Value, usize)>> {
        let tree = self.tree();
        let key = (reader, Arc::<str>::from(head), call, top);
        let cached = self.targets.borrow().get(&key).cloned();
        let target = match cached {
            Some(t) => t,
            None => {
                // what a name means depends on the place only, not on the path after it
                let r = Reference { head: key.1.clone(), path: Vec::new(), call, in_filter: false, span: Default::default() };
                let t = if top { self.scope.resolve_root(&r) } else { self.scope.resolve(reader, &r) };
                self.targets.borrow_mut().insert(key, t.clone());
                t
            }
        };
        Ok(match target {
            Target::Vars => match path.first() {
                Some(name) => {
                    self.vars_read.borrow_mut().insert(name.to_string());
                    Some((self.vars.get(&**name).cloned().unwrap_or(Value::Null), 1))
                }
                None => {
                    self.vars_read.borrow_mut().extend(self.vars.keys().map(|k| k.to_string()));
                    Some((Value::from(self.vars.clone()), 0))
                }
            },
            Target::State => match path.first() {
                Some(name) => Some((self.state.get(&**name).cloned().unwrap_or(Value::Null), 1)),
                None => Some((Value::from(self.state.clone()), 0)),
            },
            Target::Each(owner) => Some((self.given(owner, frame), 0)),
            Target::Given => Some((Value::Null, 0)),
            Target::Base(e) => Some((self.entry_view(e, frame)?, 0)),
            Target::Function(e) => Some((self.definition(e)?, 0)),
            Target::Hosted(name) => self.hosted(&name).map(|v| (v, 0)),
            Target::Import(name) => Some((self.imported(&name)?, 0)),
            Target::Key(e) => {
                if !top && tree.entry(e).value == reader {
                    // a field of the item named like the key that filters it
                    return Ok(None);
                }
                let find = |map: NodeId, name: &str| {
                    self.effective(map, frame).ok().and_then(|es| es.iter().copied().find(|x| &*tree.entry(*x).key.name == name))
                };
                let reach = self.scope.walk(e, path, &find);
                let value = match reach.entry {
                    Some(e) => self.entry_view(e, frame)?,
                    None => self.view_of(reach.node, frame)?,
                };
                Some((value, reach.steps.len()))
            }
            Target::Builtin | Target::Unknown => None,
        })
    }
}

/// Passes a failure at another key through the evaluator unchanged.
#[allow(clippy::boxed_local)]
fn carry(p: Fail) -> EvalError {
    EvalError::new(format!("\u{0}{}", serde_json::to_string(&*p).unwrap_or_default()))
}

impl Env for FileEnv<'_, '_> {
    fn read(&self, _budget: &Budget, head: &str, path: &[Arc<str>]) -> EvalResult<Option<(Value, usize)>> {
        self.res.read_name(self.reader, self.frame, self.top, head, path, false).map_err(carry)
    }

    fn function(&self, _budget: &Budget, name: &str) -> EvalResult<Option<Value>> {
        match self.res.read_name(self.reader, self.frame, self.top, name, &[], true).map_err(carry)? {
            Some((v @ Value::Function(_), _)) => Ok(Some(v)),
            _ => Ok(None),
        }
    }

    fn origin(&self) -> Option<scrusted_feel::value::Origin> {
        Some(Arc::new(Origin { doc: self.res.doc as *const DocInner as usize, reader: self.reader, frame: self.frame }))
    }

    fn at(&self, origin: &scrusted_feel::value::Origin) -> Option<Box<dyn Env + '_>> {
        let o = (&**origin as &dyn Any).downcast_ref::<Origin>()?;
        if o.doc != self.res.doc as *const DocInner as usize || o.frame >= self.res.frames.borrow().len() {
            return None;
        }
        Some(Box::new(FileEnv { res: self.res, reader: o.reader, frame: o.frame, top: false }))
    }
}
