//! `$extends`: a patch applied to its base, which is changed in place (SPEC 4.11).

use crate::node::{EntryId, KeyKind, NodeId, NodeKind, Tree, js_string};
use crate::problem::Problems;

/// Keys of a patch's top level that are merged into the base, entry by entry.
const MERGED: &[&str] = &["$vars", "$functions", "$import", "$tests", "$schema", "$state", "$actions", "$invariants"];
/// Keys of a patch's top level that replace the base's.
const REPLACED: &[&str] = &["$dsl"];

/// Applies a patch to its base.
pub struct Patch<'a> {
    /// The arena holding both.
    pub tree: &'a mut Tree,
    /// Problems found.
    pub problems: &'a mut Problems,
}

impl Patch<'_> {
    /// Applies the map `patch` to the map `base`.
    pub fn apply(&mut self, patch: NodeId, base: NodeId) {
        let mut changes = Vec::new();
        for e in self.tree.entries_of(patch).to_vec() {
            let name = self.tree.entry(e).key.name.clone();
            if &*name == "$extends" {
                continue;
            }
            if MERGED.contains(&&*name) {
                self.merge(e, base);
            } else if REPLACED.contains(&&*name) {
                self.put(base, e, None);
            } else {
                changes.push(e);
            }
        }
        self.change(&changes, base);
    }

    /// Puts an entry of the patch into a base map, in place of the one with its name.
    fn put(&mut self, map: NodeId, entry: EntryId, base: Option<EntryId>) -> EntryId {
        let name = self.tree.entry(entry).key.name.clone();
        let old = self.tree.get(map, &name);
        let at = old.and_then(|o| self.tree.entries_of(map).iter().position(|x| *x == o));
        if let Some(o) = old {
            self.tree.remove(o);
        }
        let source = self.tree.entry(entry).clone();
        let added = self.tree.set(map, &source.key.raw, source.value, source.pos, at);
        self.tree.entries[added].base = base;
        added
    }

    fn merge(&mut self, entry: EntryId, base: NodeId) {
        let name = self.tree.entry(entry).key.name.clone();
        let value = self.tree.entry(entry).value;
        let target = self.tree.get(base, &name).map(|e| self.tree.entry(e).value);
        match target {
            Some(t) if self.tree.is_map(t) && self.tree.is_map(value) => {
                for item in self.tree.entries_of(value).to_vec() {
                    self.merge_item(t, item, &name);
                }
            }
            Some(t) if self.tree.is_list(t) && self.tree.is_list(value) => {
                for item in self.tree.items(value).to_vec() {
                    self.tree.push_item(t, item, None);
                }
            }
            _ => {
                self.put(base, entry, None);
            }
        }
    }

    fn merge_item(&mut self, target: NodeId, item: EntryId, keyword: &str) {
        let name = self.tree.entry(item).key.name.clone();
        let value = self.tree.entry(item).value;
        let old = self.tree.get(target, &name).map(|e| self.tree.entry(e).value);
        let grows = keyword == "$schema"
            && matches!(&*name, "required" | "optional")
            && old.is_some_and(|o| self.tree.is_list(o))
            && self.tree.is_list(value);
        if grows {
            let old = old.unwrap_or_default();
            for word in self.tree.items(value).to_vec() {
                self.tree.push_item(old, word, None);
            }
        } else {
            self.put(target, item, None);
        }
    }

    fn change(&mut self, changes: &[EntryId], target: NodeId) {
        for &e in changes {
            let raw = self.tree.entry(e).key.raw.clone();
            match &*raw {
                "$replace" => self.replace(e, target),
                "$add" => self.insert(e, target, false, true),
                "$before" => self.insert(e, target, true, false),
                "$after" => self.insert(e, target, false, false),
                "$remove" => self.remove(e, target),
                _ => self.descend(e, target),
            }
        }
    }

    fn child(&self, target: NodeId, name: &str) -> Option<NodeId> {
        if self.tree.is_map(target) {
            self.tree.get(target, name).map(|e| self.tree.entry(e).value)
        } else if self.tree.is_list(target) {
            self.tree.by_id(target, name)
        } else {
            None
        }
    }

    fn descend(&mut self, e: EntryId, target: NodeId) {
        let entry = self.tree.entry(e).clone();
        let at = self.tree.entry_place(e);
        if entry.key.keyword() {
            self.problems.error(&at, format!("\"{}\" cannot be used in a patch here", entry.key.raw));
            return;
        }
        if self.tree.is_map(target)
            && let Some(slot) = self.tree.get(target, &entry.key.name)
            && self.empty(slot)
        {
            self.put(target, e, None);
            return;
        }
        let Some(child) = self.child(target, &entry.key.name) else {
            self.problems
                .error(&at, format!("\"{}\" matches nothing in the base; a patch adds with $add, $before or $after", entry.key.name));
            return;
        };
        if entry.key.kind() != KeyKind::Plain || !self.tree.is_map(entry.value) {
            self.problems.error(&at, format!("a plain field in a patch does not overwrite; write $replace: {{ {}: … }}", entry.key.raw));
            return;
        }
        if let Some(ce) = self.tree.node(child).entry
            && self.tree.entry(ce).key.kind() != KeyKind::Plain
        {
            self.problems.error(&at, format!("\"{}\" is a formula or a marked key in the base; change it with $replace", entry.key.name));
            return;
        }
        let inner = self.tree.entries_of(entry.value).to_vec();
        self.change(&inner, child);
    }

    /// A slot of the base: a plain key left empty (`states:`, `[]`, `{}`) for the patch to fill by writing it.
    fn empty(&self, slot: EntryId) -> bool {
        let entry = self.tree.entry(slot);
        if entry.key.kind() != KeyKind::Plain {
            return false;
        }
        match &self.tree.node(entry.value).kind {
            NodeKind::Scalar(s) => s.value.is_null(),
            NodeKind::List(items) => items.is_empty(),
            NodeKind::Map(entries) => entries.is_empty(),
        }
    }

    fn replace(&mut self, e: EntryId, target: NodeId) {
        let value = self.tree.entry(e).value;
        if !self.tree.is_map(target) || !self.tree.is_map(value) {
            let at = self.tree.entry_place(e);
            self.problems.error(&at, "$replace lists fields of a map: $replace: { field: value }");
            return;
        }
        for field in self.tree.entries_of(value).to_vec() {
            let name = self.tree.entry(field).key.name.clone();
            match self.tree.get(target, &name) {
                Some(old) => {
                    self.put(target, field, Some(old));
                }
                None => {
                    let at = self.tree.entry_place(field);
                    self.problems.error(&at, format!("\"{name}\" does not exist in the base, so it cannot be replaced; add it with $add"));
                }
            }
        }
    }

    fn remove(&mut self, e: EntryId, target: NodeId) {
        let value = self.tree.entry(e).value;
        let names: Vec<String> = if self.tree.is_list(value) {
            self.tree.items(value).iter().map(|i| js_string(&self.tree.to_data(*i))).collect()
        } else {
            vec![js_string(&self.tree.to_data(value))]
        };
        for name in names {
            match self.child(target, &name) {
                None => {
                    let at = self.tree.entry_place(e);
                    self.problems.error(&at, format!("\"{name}\" does not exist in the base, so it cannot be removed"));
                }
                Some(child) => {
                    if self.tree.is_map(target) {
                        if let Some(ce) = self.tree.node(child).entry {
                            self.tree.remove(ce);
                        }
                    } else if let NodeKind::List(items) = &mut self.tree.nodes[target].kind {
                        items.retain(|i| *i != child);
                    }
                }
            }
        }
    }

    fn insert(&mut self, e: EntryId, target: NodeId, start: bool, must_be_new: bool) {
        let entry = self.tree.entry(e).clone();
        let added = entry.value;
        if self.tree.scalar_of(target).is_some() {
            self.text(e, target, start);
            return;
        }
        if self.tree.is_list(target) && !self.tree.is_map(added) {
            let values = if self.tree.is_list(added) { self.tree.items(added).to_vec() } else { vec![added] };
            for (index, value) in values.into_iter().enumerate() {
                self.tree.push_item(target, value, if start { Some(index) } else { None });
            }
            return;
        }
        if !self.tree.is_map(added) {
            let at = self.tree.entry_place(e);
            self.problems.error(&at, format!("{} takes a map of new items, each under its name", entry.key.raw));
            return;
        }
        let parent = self.tree.node(target).parent;
        let beside = if !must_be_new && self.tree.is_map(target) { parent.filter(|p| self.tree.is_list(*p)) } else { None };
        let into = beside.unwrap_or(target);
        for (index, item) in self.tree.entries_of(added).to_vec().into_iter().enumerate() {
            let item_entry = self.tree.entry(item).clone();
            if self.child(into, &item_entry.key.name).is_some() {
                let at = self.tree.entry_place(item);
                self.problems.error(&at, format!("\"{}\" already exists in the base", item_entry.key.name));
                continue;
            }
            if self.tree.is_map(into) {
                self.tree.set(into, &item_entry.key.raw, item_entry.value, item_entry.pos.clone(), if start { Some(index) } else { None });
            } else if self.tree.is_list(into) {
                let len = self.tree.items(into).len();
                let at = match beside {
                    Some(_) => {
                        let pos = self.tree.items(into).iter().position(|i| *i == target).unwrap_or(len);
                        if start { pos } else { pos + 1 + index }
                    }
                    None => {
                        if start {
                            index
                        } else {
                            len
                        }
                    }
                };
                let field = self.tree.node(into).key_field.clone();
                let node = self.named(item, &field);
                self.tree.push_item(into, node, Some(at));
            }
        }
    }

    /// A new item of a list: the fields written in the patch, and its name as the list's key field.
    fn named(&mut self, item: EntryId, key_field: &str) -> NodeId {
        let entry = self.tree.entry(item).clone();
        if !self.tree.is_map(entry.value) {
            let at = self.tree.entry_place(item);
            self.problems.error(&at, format!("the new item \"{}\" must be a map of its fields", entry.key.name));
            return entry.value;
        }
        let node = self.tree.map(entry.pos.clone());
        let id = self.tree.scalar(scrusted_feel::Value::String(entry.key.name.clone()), entry.key.name.clone(), entry.pos.clone());
        self.tree.set(node, key_field, id, entry.pos.clone(), None);
        for field in self.tree.entries_of(entry.value).to_vec() {
            let f = self.tree.entry(field).clone();
            let added = self.tree.set(node, &f.key.raw, f.value, f.pos, None);
            self.tree.entries[added].base = f.base;
        }
        node
    }

    fn text(&mut self, e: EntryId, target: NodeId, start: bool) {
        let entry = self.tree.entry(e).clone();
        // An earlier $before or $after of the same patch may already have put new text in place of the target.
        let holder = self.tree.node(target).entry.and_then(|te| {
            let t = self.tree.entry(te);
            self.tree.get(t.map, &t.key.name)
        });
        let now = holder.map(|h| self.tree.entry(h).value);
        let now_text = now.and_then(|n| self.tree.scalar_of(n)).and_then(|s| s.value.as_str().map(str::to_string));
        let added = self.tree.scalar_of(entry.value).map(|s| s.source.to_string());
        let (Some(holder), Some(now_text), Some(added)) = (holder, now_text, added) else {
            let at = self.tree.entry_place(e);
            self.problems.error(&at, format!("{} adds text to a text field; this field is not text", entry.key.raw));
            return;
        };
        if self.tree.entry(holder).key.kind() != KeyKind::Plain {
            let at = self.tree.entry_place(e);
            self.problems.error(&at, format!("{} adds text to a text field; this field is not text", entry.key.raw));
            return;
        }
        let joined = if start { format!("{added}\n{now_text}") } else { format!("{}\n{added}", now_text.trim_end()) };
        let h = self.tree.entry(holder).clone();
        let at = self.tree.entries_of(h.map).iter().position(|x| *x == holder);
        self.tree.remove(holder);
        let node = self.tree.scalar(scrusted_feel::Value::String(joined.clone().into()), joined, entry.pos.clone());
        let new = self.tree.set(h.map, &h.key.raw, node, h.pos.clone(), at);
        self.tree.entries[new].base = h.base;
    }
}
