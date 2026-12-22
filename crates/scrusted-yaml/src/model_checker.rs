//! The form of `$state`, `$actions` and `$invariants` (SPEC 4.13). An unknown key is an error
//! here, not a warning: a guard or a rule under a misspelt name would be a rule never checked.

use crate::checker::hint;
use crate::node::{EntryId, KeyKind};
use crate::problem::Problems;
use crate::source::Model;

const FIELDS: &[&str] = &["type", "default", "values", "min", "max", "about"];
const TYPES: &[&str] = &["text", "number", "integer", "boolean", "list"];
const ACTION: &[&str] = &["when", "set", "about", "source"];
const INVARIANT: &[&str] = &["holds", "rule", "about", "source"];

/// Checks the formal part of one file.
pub(crate) struct ModelChecker<'a> {
    pub(crate) model: &'a Model,
    pub(crate) problems: &'a mut Problems,
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

impl ModelChecker<'_> {
    pub(crate) fn run(&mut self) {
        let tree = &self.model.tree;
        let root = self.model.root;
        let state = tree.get(root, "$state");
        for keyword in ["$actions", "$invariants"] {
            if let Some(e) = tree.get(root, keyword)
                && state.is_none()
            {
                self.problems.error(&tree.entry_place(e), format!("{keyword} needs $state: the fields it reads and changes"));
            }
        }
        if state.is_none() {
            return;
        }
        if let Some(taken) = self.model.data().into_iter().find(|e| &*tree.entry(*e).key.name == "state") {
            self.problems.error(&tree.entry_place(taken), "the key \"state\" has the name formulas read $state by; rename it");
        }
        for e in self.items("$state") {
            self.field(e);
        }
        for e in self.items("$actions") {
            self.action(e);
        }
        for e in self.items("$invariants") {
            self.invariant(e);
        }
    }

    /// The entries of a keyword, each a map under its name.
    fn items(&mut self, keyword: &str) -> Vec<EntryId> {
        let tree = &self.model.tree;
        let Some(k) = tree.get(self.model.root, keyword) else { return Vec::new() };
        let value = tree.entry(k).value;
        if !tree.is_map(value) {
            self.problems.error(&tree.entry_place(k), format!("{keyword} must be a map of names"));
            return Vec::new();
        }
        let mut out = Vec::new();
        for e in tree.entries_of(value) {
            let entry = tree.entry(*e);
            if entry.key.kind() == KeyKind::Plain && !entry.key.keyword() && tree.is_map(entry.value) {
                out.push(*e);
            } else {
                self.problems
                    .error(&tree.entry_place(*e), format!("\"{}\" of {keyword} must be a name with a map under it", entry.key.raw));
            }
        }
        out
    }

    fn field(&mut self, e: EntryId) {
        self.keys(e, FIELDS);
        let tree = &self.model.tree;
        let map = tree.entry(e).value;
        let Some(default) = tree.get(map, "default") else {
            self.problems.error(&tree.entry_place(e), "needs a default: the state the model starts in");
            return;
        };
        if let Some(t) = tree.get(map, "type")
            && let Some(ty) = tree.scalar_of(tree.entry(t).value).map(|s| crate::node::js_string(&s.value))
            && !TYPES.contains(&ty.as_str())
        {
            self.problems.error(&tree.entry_place(t), format!("unknown type \"{ty}\"; one of: {}", TYPES.join(", ")));
        }
        let name = tree.entry(e).key.name.to_string();
        let value = tree.to_data(tree.entry(default).value);
        if let Some(wrong) = self.model.state.declared.get(&name).and_then(|f| f.mismatch(&value)) {
            self.problems.error(&tree.entry_place(e), wrong);
        }
    }

    fn action(&mut self, e: EntryId) {
        self.keys(e, ACTION);
        let tree = &self.model.tree;
        let Some(set) = tree.get(tree.entry(e).value, "set") else { return };
        let entry = tree.entry(set);
        if entry.key.kind() != KeyKind::Plain || !tree.is_map(entry.value) {
            self.problems.error(&tree.entry_place(set), "set is a map: field: value, or field!: formula");
            return;
        }
        let fields = &self.model.state.declared;
        for change in tree.entries_of(entry.value) {
            let c = tree.entry(*change);
            let name = c.key.name.to_string();
            let Some(field) = fields.get(&name) else {
                let known: Vec<String> = fields.keys().cloned().collect();
                self.problems.error(&tree.entry_place(*change), format!("\"{name}\" is not a field of $state{}", hint(&name, &known, "")));
                continue;
            };
            let template = tree.scalar_of(c.value).is_some_and(|s| crate::node::js_string(&s.value).contains("{{"));
            if c.key.kind() == KeyKind::Plain
                && !template
                && let Some(wrong) = field.mismatch(&tree.to_data(c.value))
            {
                self.problems.error(&tree.entry_place(*change), wrong);
            }
        }
    }

    fn invariant(&mut self, e: EntryId) {
        self.keys(e, INVARIANT);
        let tree = &self.model.tree;
        let holds = tree.get(tree.entry(e).value, "holds");
        if holds.is_none_or(|h| tree.entry(h).key.kind() != KeyKind::Formula) {
            self.problems.error(&tree.entry_place(e), "needs holds!: a formula that is true in every state");
        }
    }

    fn keys(&mut self, e: EntryId, known: &[&str]) {
        let tree = &self.model.tree;
        for child in tree.entries_of(tree.entry(e).value) {
            let c = tree.entry(*child);
            if !known.contains(&&*c.key.name) {
                let message =
                    format!("unknown key \"{}\"; one of: {}{}", c.key.raw, known.join(", "), hint(&c.key.name, &names(known), ""));
                self.problems.error(&tree.entry_place(*child), message);
            } else if &*c.key.name == "when" && c.key.kind() != KeyKind::Formula {
                self.problems.error(&tree.entry_place(*child), "when is a formula: write \"when!\"");
            }
        }
    }
}
