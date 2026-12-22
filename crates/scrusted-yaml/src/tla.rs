//! A model as a TLA+ specification (SPEC 4.13): the module, and the configuration its model checker
//! TLC reads beside it. A formula is translated from its syntax tree, with the kind of every value
//! known, so the module means what the file means. What cannot be translated is a problem, never
//! left out.

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use scrusted_feel::ast::{Args, ArithOp, CmpOp, Expr, ExprKind, Test};
use scrusted_feel::{Reference, Value};
use std::sync::Arc;

use crate::document::DocInner;
use crate::node::{EntryId, KeyKind, NodeId, Tree};
use crate::problem::{Place, Problem, Problems};
use crate::scope::{Expression, Scope, Target};
use crate::source::Variable;

/// A model as a TLA+ specification: the module, and the configuration TLC reads beside it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TlaSpec {
    /// The name of the module. TLA+ wants the file named by it: NAME.tla, with NAME.cfg beside it.
    pub name: String,
    /// The text of NAME.tla.
    pub module: String,
    /// The text of NAME.cfg.
    pub config: String,
}

impl TlaSpec {
    /// Whether TLA+ takes a text as the name of a module: letters, digits and _, starting with a
    /// letter, and no word TLA+ keeps for itself.
    pub fn is_name(name: &str) -> bool {
        let mut chars = name.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !name.starts_with("WF_")
            && !name.starts_with("SF_")
            && !RESERVED.contains(&name)
    }
}

/// Why a model cannot be written as TLA+: every part that has no equal there, each with its line.
/// Nothing is left out silently.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportFailed {
    /// The problems, in reading order.
    pub problems: Vec<Problem>,
}

impl std::fmt::Display for ExportFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::problem::error_text(&self.problems))
    }
}

impl std::error::Error for ExportFailed {}

/// Words TLA+ and TLC keep for themselves, and the names the module defines.
const RESERVED: &[&str] = &[
    "ACTION",
    "ASSUME",
    "ASSUMPTION",
    "AXIOM",
    "BOOLEAN",
    "BY",
    "CASE",
    "CHOOSE",
    "CONSTANT",
    "CONSTANTS",
    "COROLLARY",
    "DEF",
    "DEFINE",
    "DEFS",
    "DOMAIN",
    "ELSE",
    "ENABLED",
    "EXCEPT",
    "EXTENDS",
    "FALSE",
    "HAVE",
    "HIDE",
    "IF",
    "IN",
    "INSTANCE",
    "LAMBDA",
    "LEMMA",
    "LET",
    "LOCAL",
    "MODULE",
    "NEW",
    "OBVIOUS",
    "OMITTED",
    "ONLY",
    "OTHER",
    "PICK",
    "PROOF",
    "PROPOSITION",
    "PROVE",
    "QED",
    "RECURSIVE",
    "STATE",
    "STRING",
    "SUBSET",
    "SUFFICES",
    "TAKE",
    "TEMPORAL",
    "THEN",
    "THEOREM",
    "TRUE",
    "UNCHANGED",
    "UNION",
    "USE",
    "VARIABLE",
    "VARIABLES",
    "WITH",
    "WITNESS",
    "Int",
    "Nat",
    "Integers",
    "Naturals",
    "Init",
    "Next",
    "Spec",
    "TypeOK",
    "vars",
    "ACTION_CONSTRAINT",
    "ACTION_CONSTRAINTS",
    "ALIAS",
    "CHECK_DEADLOCK",
    "CONSTRAINT",
    "CONSTRAINTS",
    "INIT",
    "INVARIANT",
    "INVARIANTS",
    "NEXT",
    "POSTCONDITION",
    "PROPERTIES",
    "PROPERTY",
    "SPECIFICATION",
    "SYMMETRY",
    "VIEW",
];

/// The names of one module. TLA+ takes letters, digits and underscores, and no name twice, not even
/// as a parameter.
#[derive(Default)]
struct Names {
    taken: HashSet<String>,
    parameters: HashSet<String>,
}

impl Names {
    /// A name for a definition or a variable: as in the file, unless TLA+ or another one has it.
    fn global(&mut self, name: &str) -> String {
        let free = self.free(name, true);
        self.taken.insert(free.clone());
        free
    }

    /// A name for a parameter: two functions may share it, a definition may not have it.
    fn parameter(&mut self, name: &str) -> String {
        let free = self.free(name, false);
        self.parameters.insert(free.clone());
        free
    }

    fn clean(name: &str) -> String {
        let text: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
        let fine = text.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && !text.starts_with("WF_") && !text.starts_with("SF_");
        if fine { text } else { format!("n_{text}") }
    }

    fn free(&self, name: &str, global: bool) -> String {
        let clean = Names::clean(name);
        let mut count = 1;
        loop {
            let candidate = if count == 1 { clean.clone() } else { format!("{clean}_{count}") };
            let taken = self.taken.contains(&candidate) || (global && self.parameters.contains(&candidate));
            if !RESERVED.contains(&candidate.as_str()) && !taken {
                return candidate;
            }
            count += 1;
        }
    }
}

/// The kind of a value in TLA+.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Number,
    Text,
    Boolean,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Number => "number",
            Kind::Text => "text",
            Kind::Boolean => "boolean",
        }
    }
}

/// How tightly the outermost operator of a TLA+ text binds.
mod level {
    pub const IF: u8 = 0;
    pub const LOGIC: u8 = 3;
    pub const NOT: u8 = 4;
    pub const COMPARE: u8 = 5;
    pub const NEGATIVE: u8 = 9;
    pub const ADD: u8 = 10;
    pub const SUBTRACT: u8 = 11;
    pub const MULTIPLY: u8 = 13;
    pub const ATOM: u8 = 20;
}

/// A formula in TLA+.
#[derive(Debug, Clone)]
struct Term {
    text: String,
    kind: Kind,
    level: u8,
    /// The operator, where a chain of the same one needs no brackets.
    operator: Option<&'static str>,
}

impl Term {
    fn atom(text: impl Into<String>, kind: Kind) -> Term {
        Term { text: text.into(), kind, level: level::ATOM, operator: None }
    }

    fn new(text: impl Into<String>, kind: Kind, level: u8, operator: Option<&'static str>) -> Term {
        Term { text: text.into(), kind, level, operator }
    }

    /// The text as a part of a formula around it, in brackets where TLA+ needs them.
    fn within(&self, level: u8, operator: Option<&str>) -> String {
        if self.level > level || (operator.is_some() && self.operator == operator) { self.text.clone() } else { format!("({})", self.text) }
    }
}

/// Why a part cannot be written: something TLA+ or TLC has no equal for, or a value that failed.
enum Fault {
    Unsupported(String, Place),
    Failed(String),
}

type Result<T> = std::result::Result<T, Fault>;

/// Where a formula is written, and what the parameters around it stand for.
#[derive(Clone)]
struct Spot<'f> {
    reader: NodeId,
    source: &'f str,
    parameters: Arc<HashMap<String, Term>>,
}

/// The value of a path into the variables, such as `vars.limit`.
pub(crate) type VariableOf<'v> = &'v dyn Fn(&str) -> std::result::Result<Value, String>;

/// Writes a model as TLA+.
pub(crate) struct TlaWriter<'d, 'v> {
    doc: &'d DocInner,
    variable: VariableOf<'v>,
    problems: Problems,
    names: Names,
    fields: indexmap::IndexMap<String, Term>,
    /// Keys and functions the formulas read, as definitions, each after those it reads.
    definitions: Vec<String>,
    keys: HashMap<EntryId, Term>,
    functions: HashMap<EntryId, String>,
    calls: HashMap<String, Kind>,
    open: HashSet<EntryId>,
}

fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `name == a`, or its lines as a list of conditions that all hold.
fn block(name: &str, lines: &[String]) -> String {
    if lines.len() < 2 {
        return format!("{name} == {}", lines.first().map(String::as_str).unwrap_or("TRUE"));
    }
    let start = format!("{name} == ");
    let pad = format!("\n{}", " ".repeat(start.chars().count()));
    format!("{start}{}", lines.iter().map(|l| format!("/\\ {l}")).collect::<Vec<_>>().join(&pad))
}

/// Within two bounds, each with its comparison. FEEL takes them in either order: `between 3 and 1` is 1 to 3.
fn range(value: &str, one: (String, &str), other: (String, &str)) -> Term {
    let within = |low: &(String, &str), high: &(String, &str)| format!("{} {} {value} /\\ {value} {} {}", low.0, low.1, high.1, high.0);
    match (one.0.parse::<i64>(), other.0.parse::<i64>()) {
        (Ok(first), Ok(second)) => {
            let text = if first <= second { within(&one, &other) } else { within(&other, &one) };
            Term::new(text, Kind::Boolean, level::LOGIC, Some("/\\"))
        }
        _ => Term::new(format!("({}) \\/ ({})", within(&one, &other), within(&other, &one)), Kind::Boolean, level::LOGIC, Some("\\/")),
    }
}

impl<'d, 'v> TlaWriter<'d, 'v> {
    pub(crate) fn new(doc: &'d DocInner, variable: VariableOf<'v>) -> Self {
        TlaWriter {
            doc,
            variable,
            problems: Problems::default(),
            names: Names::default(),
            fields: indexmap::IndexMap::new(),
            definitions: Vec::new(),
            keys: HashMap::default(),
            functions: HashMap::default(),
            calls: HashMap::default(),
            open: HashSet::default(),
        }
    }

    fn tree(&self) -> &'d Tree {
        &self.doc.model.tree
    }

    fn scope(&self) -> Scope<'d> {
        Scope { model: &self.doc.model, shapes: &self.doc.checked.shapes }
    }

    pub(crate) fn write(mut self, given: Option<&str>) -> std::result::Result<TlaSpec, ExportFailed> {
        let model = &self.doc.model;
        let file = model.file.rsplit(['/', '\\']).next().unwrap_or("").to_string();
        if let Some(given) = given
            && !TlaSpec::is_name(given)
        {
            let message = format!("\"{given}\" cannot name a TLA+ module: use letters, digits and _, starting with a letter");
            return Err(ExportFailed { problems: vec![crate::model::whole_file(&model.file, message)] });
        }
        let name = given.map(str::to_string).unwrap_or_else(|| module_name(&file));
        self.names.global(&name);
        let tree = self.tree();
        let state = tree.get(model.root, "$state").expect("a model has $state");
        let state_map = tree.entry(state).value;
        let declared: Vec<Variable> = model.state.declared.values().cloned().collect();
        if declared.is_empty() {
            self.problems.error(&tree.entry_place(state), "a TLA+ module needs at least one field in $state");
        }
        let mut types: Vec<String> = Vec::new();
        let mut starts: Vec<String> = Vec::new();
        for field in &declared {
            let Some(at) = tree.get(state_map, &field.name) else { continue };
            let place = tree.entry_place(at);
            self.attempt(place.clone(), |w| {
                let start = w.literal(field.default.as_ref().unwrap_or(&Value::Null), &place)?;
                let variable = Term::atom(w.names.global(&field.name), start.kind);
                w.fields.insert(field.name.clone(), variable.clone());
                types.extend(w.type_of(field, &variable, &place)?);
                starts.push(format!("{} = {}", variable.text, start.within(level::COMPARE, None)));
                Ok(())
            });
        }
        // Every name of the file is taken before a formula is read, so that no parameter gets one.
        let actions: Vec<(EntryId, String)> =
            self.entries("$actions").into_iter().map(|e| (e, self.names.global(&tree.entry(e).key.name))).collect();
        let invariants: Vec<(EntryId, String)> =
            self.entries("$invariants").into_iter().map(|e| (e, self.names.global(&tree.entry(e).key.name))).collect();
        let steps: Vec<String> = actions.iter().map(|(e, name)| self.definition(*e, name, "about", |w| w.action(*e))).collect();
        let rules: Vec<String> = invariants
            .iter()
            .map(|(e, name)| {
                self.definition(*e, name, "rule", |w| {
                    let holds = tree.get(tree.entry(*e).value, "holds").ok_or_else(|| Fault::Failed("needs holds!".into()))?;
                    Ok(vec![w.condition(holds)?.text])
                })
            })
            .collect();
        if self.problems.failed() {
            self.problems.sort();
            return Err(ExportFailed { problems: self.problems.list });
        }
        let variables: Vec<String> = self.fields.values().map(|f| f.text.clone()).collect();
        let next: Vec<String> =
            if actions.is_empty() { vec!["UNCHANGED vars".into()] } else { actions.iter().map(|(_, n)| n.clone()).collect() };
        let mut module: Vec<String> = vec![
            format!("---- MODULE {name} ----"),
            format!("\\* Written by scripted-yaml from {}. Change that file, not this one.", line(&file)),
            "EXTENDS Integers".into(),
            format!("VARIABLES {}", variables.join(", ")),
            format!("vars == <<{}>>", variables.join(", ")),
            String::new(),
        ];
        for definition in &self.definitions {
            module.push(definition.clone());
            module.push(String::new());
        }
        module.push(block("TypeOK", &types));
        module.push(String::new());
        module.push(block("Init", &starts));
        module.push(String::new());
        for step in steps {
            module.push(step);
            module.push(String::new());
        }
        module.push(format!("Next == {}", next.join(" \\/ ")));
        module.push("Spec == Init /\\ [][Next]_vars".into());
        module.push(String::new());
        for rule in rules {
            module.push(rule);
            module.push(String::new());
        }
        module.push("====".into());
        module.push(String::new());
        let mut config: Vec<String> = vec!["SPECIFICATION Spec".into(), "INVARIANT TypeOK".into()];
        config.extend(invariants.iter().map(|(_, n)| format!("INVARIANT {n}")));
        config.push("\\* A state with no next action, such as the last one, is not a mistake.".into());
        config.push("CHECK_DEADLOCK FALSE".into());
        config.push(String::new());
        Ok(TlaSpec { name, module: module.join("\n"), config: config.join("\n") })
    }

    fn entries(&self, keyword: &str) -> Vec<EntryId> {
        let tree = self.tree();
        match tree.get(self.doc.model.root, keyword).map(|e| tree.entry(e).value) {
            Some(map) if tree.is_map(map) => tree.entries_of(map).to_vec(),
            _ => Vec::new(),
        }
    }

    // ── parts of the module ──

    /// An action or an invariant, under a comment with its words in the file.
    fn definition(&mut self, e: EntryId, name: &str, words: &str, body: impl FnOnce(&mut Self) -> Result<Vec<String>>) -> String {
        let tree = self.tree();
        let comment = tree.scalar_field(tree.entry(e).value, words).filter(|v| !v.is_null()).map(crate::node::js_string);
        let lines = self.attempt(tree.entry_place(e), body).unwrap_or_default();
        let comment = comment.map(|c| format!("\\* {}\n", line(&c))).unwrap_or_default();
        format!("{comment}{}", block(name, &lines))
    }

    fn action(&mut self, e: EntryId) -> Result<Vec<String>> {
        let tree = self.tree();
        let map = tree.entry(e).value;
        let mut lines = Vec::new();
        if let Some(when) = tree.get(map, "when") {
            lines.push(self.condition(when)?.text);
        }
        let changes: Vec<EntryId> = match tree.get(map, "set").map(|s| tree.entry(s).value) {
            Some(set) if tree.is_map(set) => tree.entries_of(set).to_vec(),
            _ => Vec::new(),
        };
        for change in &changes {
            let change = *change;
            let place = tree.entry_place(change);
            let written = self.attempt(place.clone(), |w| {
                let name = tree.entry(change).key.name.to_string();
                // A field $state does not have is a problem of its own already.
                let Some(field) = w.fields.get(&name).cloned() else { return Ok(None) };
                let value = w.value(change)?;
                if value.kind != field.kind {
                    let message = format!(
                        "\"{name}\" starts as a {} and is set to a {}; in TLA+ a field keeps its kind",
                        field.kind.word(),
                        value.kind.word()
                    );
                    return Err(Fault::Unsupported(message, place.clone()));
                }
                Ok(Some(format!("{}' = {}", field.text, value.within(level::COMPARE, None))))
            });
            if let Some(Some(text)) = written {
                lines.push(text);
            }
        }
        let kept: Vec<String> = self
            .fields
            .iter()
            .filter(|(name, _)| !changes.iter().any(|c| &*tree.entry(*c).key.name == name.as_str()))
            .map(|(_, f)| f.text.clone())
            .collect();
        if !kept.is_empty() {
            lines.push(if kept.len() == 1 { format!("UNCHANGED {}", kept[0]) } else { format!("UNCHANGED <<{}>>", kept.join(", ")) });
        }
        Ok(lines)
    }

    /// What `$state` allows a field to be.
    fn type_of(&mut self, field: &Variable, variable: &Term, at: &Place) -> Result<Vec<String>> {
        let name = &variable.text;
        let low = match field.min {
            Some(min) => Some(self.literal(&Value::Number(min.ceil()), at)?.text),
            None => None,
        };
        let high = match field.max {
            Some(max) => Some(self.literal(&Value::Number(max.floor()), at)?.text),
            None => None,
        };
        let bounds = |low: &Option<String>, high: &Option<String>| {
            let mut out = Vec::new();
            if let Some(low) = low {
                out.push(format!("{name} >= {low}"));
            }
            if let Some(high) = high {
                out.push(format!("{name} <= {high}"));
            }
            out
        };
        if let Some(values) = &field.values {
            let mut terms = Vec::new();
            for value in values {
                terms.push(self.literal(value, at)?);
            }
            if terms.iter().any(|t| t.kind != variable.kind) {
                return Err(Fault::Unsupported(
                    "its values and its default are of different kinds; TLC cannot compare them".into(),
                    at.clone(),
                ));
            }
            let texts: Vec<String> = terms.into_iter().map(|t| t.text).collect();
            let mut out = vec![format!("{name} \\in {{{}}}", texts.join(", "))];
            if variable.kind == Kind::Number {
                out.extend(bounds(&low, &high));
            }
            return Ok(out);
        }
        let set = match variable.kind {
            Kind::Number => "Int",
            Kind::Text => "STRING",
            Kind::Boolean => "BOOLEAN",
        };
        if variable.kind != Kind::Number {
            return Ok(vec![format!("{name} \\in {set}")]);
        }
        if let (Some(low), Some(high)) = (&low, &high) {
            return Ok(vec![format!("{name} \\in {low}..{high}")]);
        }
        let mut out = vec![format!("{name} \\in Int")];
        out.extend(bounds(&low, &high));
        Ok(out)
    }

    /// Runs one part, and keeps its problem, so that one export shows all of them.
    fn attempt<T>(&mut self, at: Place, part: impl FnOnce(&mut Self) -> Result<T>) -> Option<T> {
        match part(self) {
            Ok(value) => Some(value),
            Err(Fault::Unsupported(message, place)) => {
                let known = self.problems.list.iter().any(|p| p.line == place.line && p.key == place.key && p.message == message);
                if !known {
                    self.problems.error(&place, message);
                }
                None
            }
            Err(Fault::Failed(message)) => {
                self.problems.error(&at, message);
                None
            }
        }
    }

    // ── values ──

    fn literal(&self, value: &Value, at: &Place) -> Result<Term> {
        let unsupported = |message: String| Err(Fault::Unsupported(message, at.clone()));
        match value {
            Value::Bool(b) => Ok(Term::atom(if *b { "TRUE" } else { "FALSE" }, Kind::Boolean)),
            Value::Number(n) => {
                let text = scrusted_feel::value::format_number(n);
                if !n.fract().is_zero() {
                    return unsupported(format!(
                        "{text} is not a whole number, and TLC has no others; count in a smaller unit, such as cents"
                    ));
                }
                if n.abs() > rust_decimal::Decimal::from(i32::MAX) {
                    return unsupported(format!("{text} is too large for TLC: at most 2147483647"));
                }
                let level = if n.is_sign_negative() && !n.is_zero() { level::NEGATIVE } else { level::ATOM };
                Ok(Term::new(text, Kind::Number, level, None))
            }
            Value::String(s) => {
                if s.chars().any(|c| !(c == '\n' || c == '\t' || (' '..='~').contains(&c))) {
                    let json = serde_json::Value::String(s.to_string()).to_string();
                    return unsupported(format!("the text {json} has characters TLA+ text cannot be relied on to hold; use plain ASCII"));
                }
                Ok(Term::atom(serde_json::Value::String(s.to_string()).to_string(), Kind::Text))
            }
            Value::Null => unsupported("null has no equal in TLA+; use a value of its own, such as \"none\"".into()),
            _ => unsupported("a list or a map cannot be exported to TLA+ yet".into()),
        }
    }

    /// The value of a key: a formula, or plain data.
    fn value(&mut self, e: EntryId) -> Result<Term> {
        let tree = self.tree();
        let entry = tree.entry(e);
        let place = tree.entry_place(e);
        if entry.key.kind() == KeyKind::Marked {
            let message =
                format!("the value of the marker \"{}\" comes from the application, so TLA+ cannot have it", entry.key.marker_name());
            return Err(Fault::Unsupported(message, place));
        }
        match self.doc.checked.expressions.get(&entry.value) {
            Some(Expression::Text(_)) => Err(Fault::Unsupported("text with {{ }} cannot be exported to TLA+".into(), place)),
            Some(Expression::Formula(f)) => {
                let spot = Spot { reader: entry.value, source: f.source(), parameters: Arc::default() };
                self.term(f.expr(), &spot)
            }
            None => {
                let value = match tree.scalar_of(entry.value) {
                    Some(s) => s.value.clone(),
                    None => tree.to_data(entry.value),
                };
                self.literal(&value, &place)
            }
        }
    }

    fn condition(&mut self, e: EntryId) -> Result<Term> {
        let term = self.value(e)?;
        if term.kind != Kind::Boolean {
            return Err(Fault::Unsupported(format!("must be true or false; it is a {}", term.kind.word()), self.tree().entry_place(e)));
        }
        Ok(term)
    }

    // ── formulas ──

    fn text<'f>(spot: &Spot<'f>, expr: &Expr) -> &'f str {
        spot.source.get(expr.span.start..expr.span.end).unwrap_or("")
    }

    fn at(&self, spot: &Spot<'_>) -> Place {
        self.tree().at(spot.reader)
    }

    fn unsupported(&self, expr: &Expr, spot: &Spot<'_>) -> Fault {
        Fault::Unsupported(format!("\"{}\" cannot be exported to TLA+", Self::text(spot, expr)), self.at(spot))
    }

    fn term(&mut self, expr: &Expr, spot: &Spot<'_>) -> Result<Term> {
        match &expr.kind {
            ExprKind::Number(n) => self.literal(&Value::Number(*n), &self.at(spot)),
            ExprKind::Text(t) => self.literal(&Value::String(t.clone()), &self.at(spot)),
            ExprKind::Bool(b) => self.literal(&Value::Bool(*b), &self.at(spot)),
            ExprKind::Null => self.literal(&Value::Null, &self.at(spot)),
            ExprKind::Name(_) | ExprKind::Path(..) => self.name(expr, spot),
            ExprKind::And(a, b) => self.logic("/\\", a, b, spot),
            ExprKind::Or(a, b) => self.logic("\\/", a, b, spot),
            ExprKind::Compare(op, a, b) => self.comparison(*op, a, b, expr, spot),
            ExprKind::Between(value, low, high) => {
                let value = self.expect(Kind::Number, value, spot)?.within(level::COMPARE, None);
                let low = self.expect(Kind::Number, low, spot)?.within(level::COMPARE, None);
                let high = self.expect(Kind::Number, high, spot)?.within(level::COMPARE, None);
                Ok(range(&value, (low, "<="), (high, "<=")))
            }
            ExprKind::In(value, tests) => {
                let value = self.term(value, spot)?;
                self.membership(value, tests, expr, spot)
            }
            ExprKind::Neg(a) => {
                let inner = self.expect(Kind::Number, a, spot)?;
                Ok(Term::new(format!("-{}", inner.within(level::MULTIPLY, None)), Kind::Number, level::NEGATIVE, None))
            }
            ExprKind::Arith(op, a, b) => self.arithmetic(*op, a, b, expr, spot),
            ExprKind::If(c, a, b) => {
                let condition = self.expect(Kind::Boolean, c, spot)?;
                let yes = self.term(a, spot)?;
                let no = self.term(b, spot)?;
                if yes.kind != no.kind {
                    let message =
                        format!("\"{}\" gives a {} or a {}; in TLA+ use one kind", Self::text(spot, expr), yes.kind.word(), no.kind.word());
                    return Err(Fault::Unsupported(message, self.at(spot)));
                }
                let text = format!("IF {} THEN {} ELSE {}", condition.text, yes.within(level::IF, None), no.within(level::IF, None));
                Ok(Term::new(text, yes.kind, level::IF, None))
            }
            ExprKind::Call(callee, args) => self.call(callee, args, expr, spot),
            _ => Err(self.unsupported(expr, spot)),
        }
    }

    fn logic(&mut self, operator: &'static str, a: &Expr, b: &Expr, spot: &Spot<'_>) -> Result<Term> {
        let left = self.expect(Kind::Boolean, a, spot)?;
        let right = self.expect(Kind::Boolean, b, spot)?;
        let text = format!("{} {operator} {}", left.within(level::LOGIC, Some(operator)), right.within(level::LOGIC, Some(operator)));
        Ok(Term::new(text, Kind::Boolean, level::LOGIC, Some(operator)))
    }

    fn comparison(&mut self, op: CmpOp, a: &Expr, b: &Expr, expr: &Expr, spot: &Spot<'_>) -> Result<Term> {
        let written = match op {
            CmpOp::Eq => "=",
            CmpOp::Ne => "/=",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
        };
        let equality = matches!(op, CmpOp::Eq | CmpOp::Ne);
        let (left, right) = if equality {
            (self.term(a, spot)?, self.term(b, spot)?)
        } else {
            (self.expect(Kind::Number, a, spot)?, self.expect(Kind::Number, b, spot)?)
        };
        if left.kind != right.kind {
            let message =
                format!("\"{}\" compares a {} with a {}; TLC stops at that", Self::text(spot, expr), left.kind.word(), right.kind.word());
            return Err(Fault::Unsupported(message, self.at(spot)));
        }
        let text = format!("{} {written} {}", left.within(level::COMPARE, None), right.within(level::COMPARE, None));
        Ok(Term::new(text, Kind::Boolean, level::COMPARE, None))
    }

    /// `x in [a, b]`, `x in (a, b)` and `x in [1..5]`.
    fn membership(&mut self, value: Term, tests: &[Test], expr: &Expr, spot: &Spot<'_>) -> Result<Term> {
        let left = value.within(level::COMPARE, None);
        let mut only: Vec<&Expr> = Vec::new();
        for test in tests {
            match test {
                Test::Value(e) => only.push(e),
                Test::Compare(..) => return Err(self.unsupported(expr, spot)),
            }
        }
        if let [single] = only.as_slice()
            && let ExprKind::Range { start, end, start_included, end_included } = &single.kind
        {
            if value.kind != Kind::Number {
                return Err(self.unsupported(expr, spot));
            }
            let from = self.expect(Kind::Number, start, spot)?.within(level::COMPARE, None);
            let to = self.expect(Kind::Number, end, spot)?.within(level::COMPARE, None);
            return Ok(range(&left, (from, if *start_included { "<=" } else { "<" }), (to, if *end_included { "<=" } else { "<" })));
        }
        let list = matches!(only.as_slice(), [single] if matches!(single.kind, ExprKind::List(_)));
        let items: Vec<&Expr> = match only.as_slice() {
            [single] if list => match &single.kind {
                ExprKind::List(items) => items.iter().collect(),
                _ => Vec::new(),
            },
            _ => only.clone(),
        };
        let literal = |e: &Expr| {
            matches!(&e.kind, ExprKind::Number(_) | ExprKind::Text(_) | ExprKind::Bool(_) | ExprKind::Name(_) | ExprKind::Path(..))
        };
        // FEEL reads "x in (test)" with a boolean as the answer itself, so only a list of booleans is plain membership.
        if items.iter().any(|item| !literal(item)) || (!list && value.kind == Kind::Boolean) {
            return Err(self.unsupported(expr, spot));
        }
        let mut terms = Vec::new();
        for item in items {
            terms.push(self.expect(value.kind, item, spot)?.text);
        }
        Ok(Term::new(format!("{left} \\in {{{}}}", terms.join(", ")), Kind::Boolean, level::COMPARE, None))
    }

    fn arithmetic(&mut self, op: ArithOp, a: &Expr, b: &Expr, expr: &Expr, spot: &Spot<'_>) -> Result<Term> {
        let (operator, level) = match op {
            ArithOp::Add => ("+", level::ADD),
            ArithOp::Sub => ("-", level::SUBTRACT),
            ArithOp::Mul => ("*", level::MULTIPLY),
            ArithOp::Div => {
                let message = format!("\"{}\" divides, which may not give a whole number, and TLC has no others", Self::text(spot, expr));
                return Err(Fault::Unsupported(message, self.at(spot)));
            }
            ArithOp::Pow => return Err(self.unsupported(expr, spot)),
        };
        let left = self.expect(Kind::Number, a, spot)?;
        let right = self.expect(Kind::Number, b, spot)?;
        let text = format!("{} {operator} {}", left.within(level, Some(operator)), right.within(level, None));
        Ok(Term::new(text, Kind::Number, level, Some(operator)))
    }

    fn call(&mut self, callee: &Expr, args: &Args, expr: &Expr, spot: &Spot<'_>) -> Result<Term> {
        let (ExprKind::Name(name), Args::Positional(given)) = (&callee.kind, args) else {
            return Err(self.unsupported(expr, spot));
        };
        let reference = Reference { head: name.clone(), path: Vec::new(), call: true, in_filter: false, span: Default::default() };
        let target = self.scope().resolve(spot.reader, &reference);
        if target == Target::Builtin && &**name == "not" && given.len() == 1 {
            let inner = self.expect(Kind::Boolean, &given[0], spot)?;
            return Ok(Term::new(format!("~{}", inner.within(level::MULTIPLY, None)), Kind::Boolean, level::NOT, None));
        }
        let Target::Function(entry) = target else {
            let why = if target == Target::Builtin { "is built into FEEL and has no equal here" } else { "is Rust" };
            return Err(Fault::Unsupported(format!("the function \"{name}\" {why}, so it cannot be exported to TLA+"), self.at(spot)));
        };
        let mut terms = Vec::new();
        for arg in given {
            terms.push(self.term(arg, spot)?);
        }
        let kind = self.function(entry, &terms.iter().map(|t| t.kind).collect::<Vec<_>>())?;
        let defined = self.functions.get(&entry).cloned().unwrap_or_default();
        let brackets = if terms.is_empty() {
            String::new()
        } else {
            format!("({})", terms.iter().map(|t| t.text.clone()).collect::<Vec<_>>().join(", "))
        };
        Ok(Term::atom(format!("{defined}{brackets}"), kind))
    }

    /// Defines a function of `$functions` once, and gives the kind of its value for arguments of these kinds.
    fn function(&mut self, entry: EntryId, kinds: &[Kind]) -> Result<Kind> {
        let tree = self.tree();
        let key = format!("{} {}", tree.entry_path(entry), kinds.iter().map(|k| k.word()).collect::<Vec<_>>().join(","));
        if let Some(known) = self.calls.get(&key) {
            return Ok(*known);
        }
        self.once(entry, |w| {
            let place = tree.entry_place(entry);
            let node = tree.entry(entry).value;
            let Some(Expression::Formula(formula)) = w.doc.checked.expressions.get(&node) else {
                return Err(Fault::Unsupported(
                    "is not written as a function with parameters, so it cannot be exported to TLA+".into(),
                    place,
                ));
            };
            let ExprKind::Function(wanted, body) = &formula.expr().kind else {
                return Err(Fault::Unsupported(
                    "is not written as a function with parameters, so it cannot be exported to TLA+".into(),
                    place,
                ));
            };
            if wanted.len() != kinds.len() {
                return Err(Fault::Unsupported(format!("takes {} parameters and is called with {}", wanted.len(), kinds.len()), place));
            }
            let mut parameters = HashMap::default();
            let mut order = Vec::new();
            for (parameter, kind) in wanted.iter().zip(kinds) {
                let term = Term::atom(w.names.parameter(parameter), *kind);
                order.push(term.text.clone());
                parameters.insert(parameter.to_string(), term);
            }
            let spot = Spot { reader: node, source: formula.source(), parameters: Arc::new(parameters) };
            let body = w.term(body, &spot)?;
            if !w.functions.contains_key(&entry) {
                let raw = tree.entry(entry).key.name.to_string();
                let short = raw.split('(').next().unwrap_or(&raw).to_string();
                let name = w.names.global(&short);
                w.functions.insert(entry, name.clone());
                let brackets = if order.is_empty() { String::new() } else { format!("({})", order.join(", ")) };
                w.definitions.push(format!("{name}{brackets} == {}", body.text));
            }
            w.calls.insert(key.clone(), body.kind);
            Ok(body.kind)
        })
    }

    /// What a name stands for: a parameter, a field of the state, the value of a variable, or a key of the file.
    fn name(&mut self, expr: &Expr, spot: &Spot<'_>) -> Result<Term> {
        let mut path: Vec<Arc<str>> = Vec::new();
        let mut head = expr;
        while let ExprKind::Path(base, field) = &head.kind {
            path.insert(0, field.clone());
            head = base;
        }
        let ExprKind::Name(name) = &head.kind else { return Err(self.unsupported(expr, spot)) };
        if let Some(parameter) = spot.parameters.get(&**name) {
            return if path.is_empty() { Ok(parameter.clone()) } else { Err(self.unsupported(expr, spot)) };
        }
        let reference = Reference { head: name.clone(), path: path.clone(), call: false, in_filter: false, span: Default::default() };
        let target = self.scope().resolve(spot.reader, &reference);
        if target == Target::Vars && !path.is_empty() {
            let full = std::iter::once(name.to_string()).chain(path.iter().map(|p| p.to_string())).collect::<Vec<_>>().join(".");
            let value = (self.variable)(&full).map_err(Fault::Failed)?;
            return self.literal(&value, &self.at(spot));
        }
        if target == Target::State && path.len() == 1 {
            if let Some(field) = self.fields.get(&*path[0]) {
                return Ok(field.clone());
            }
            return Err(Fault::Unsupported(
                format!("reads \"{}\", which cannot be exported to TLA+", Self::text(spot, expr)),
                self.at(spot),
            ));
        }
        let Target::Key(start) = target else { return Err(self.unsupported(expr, spot)) };
        let tree = self.tree();
        let reach = self.scope().walk(start, &path, &|map, n| tree.find(map, n));
        let fine = reach.missing.is_none() && reach.rest().is_empty();
        match reach.entry {
            Some(entry) if fine && tree.scalar_of(tree.entry(entry).value).is_some() && !self.conditional(entry) => self.key(entry),
            _ => Err(self.unsupported(expr, spot)),
        }
    }

    /// A key of the file as a definition of its own, so that the module reads as the file does.
    fn key(&mut self, entry: EntryId) -> Result<Term> {
        if let Some(known) = self.keys.get(&entry) {
            return Ok(known.clone());
        }
        self.once(entry, |w| {
            let value = w.value(entry)?;
            let name = w.names.global(&w.tree().entry_path(entry).replace('!', ""));
            w.definitions.push(format!("{name} == {}", value.text));
            let term = Term::atom(name, value.kind);
            w.keys.insert(entry, term.clone());
            Ok(term)
        })
    }

    /// Whether a key may be absent or replaced, by `$if`, `$when` and the like around it.
    fn conditional(&self, entry: EntryId) -> bool {
        let tree = self.tree();
        let map = tree.entry(entry).map;
        std::iter::once(map).chain(tree.ancestors(map)).any(|node| {
            tree.is_list(node)
                || (tree.is_map(node) && ["$if", "$unless", "$when", "$each", "$value"].iter().any(|k| tree.get(node, k).is_some()))
        })
    }

    fn once<T>(&mut self, entry: EntryId, define: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if !self.open.insert(entry) {
            return Err(Fault::Unsupported("reads itself, directly or through others".into(), self.tree().entry_place(entry)));
        }
        let result = define(self);
        self.open.remove(&entry);
        result
    }

    fn expect(&mut self, kind: Kind, expr: &Expr, spot: &Spot<'_>) -> Result<Term> {
        let term = self.term(expr, spot)?;
        if term.kind == kind {
            return Ok(term);
        }
        let message = format!("\"{}\" is a {} where a {} is needed", Self::text(spot, expr), term.kind.word(), kind.word());
        Err(Fault::Unsupported(message, self.at(spot)))
    }
}

fn module_name(file: &str) -> String {
    let stem = match file.rfind('.') {
        Some(at) => &file[..at],
        None => file,
    };
    let clean = Names::clean(stem);
    if TlaSpec::is_name(&clean) { clean } else { format!("{clean}_spec") }
}
