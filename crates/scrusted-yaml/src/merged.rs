//! The merged form: a patch with its base applied, as one file that needs no base (SPEC 4.11).
//! Where a formula reads `base`, the replaced entry is kept beside it under `$base`.

use scrusted_feel::{Map, Value};

use crate::node::{EntryId, NodeId, NodeKind, Tree};
use crate::problem::Problems;

/// The keyword that keeps replaced entries.
pub const KEYWORD: &str = "$base";

/// Puts back each `$base` of a tree that was read, in every map, and takes it out of the data.
pub fn restore(tree: &mut Tree, node: NodeId, problems: &mut Problems) {
    for item in tree.items(node).to_vec() {
        restore(tree, item, problems);
    }
    if !tree.is_map(node) {
        return;
    }
    for e in tree.entries_of(node).to_vec() {
        if &*tree.entry(e).key.name != KEYWORD {
            let v = tree.entry(e).value;
            restore(tree, v, problems);
        }
    }
    let Some(kept) = tree.get(node, KEYWORD) else { return };
    tree.remove(kept);
    let own: Vec<(String, EntryId)> = tree.entries_of(node).iter().map(|e| (tree.entry(*e).key.name.to_string(), *e)).collect();
    attach(tree, node, kept, &own, problems);
}

fn attach(tree: &mut Tree, holder: NodeId, kept: EntryId, targets: &[(String, EntryId)], problems: &mut Problems) {
    let value = tree.entry(kept).value;
    if !tree.is_map(value) {
        let at = tree.entry_place(kept);
        problems.error(&at, format!("{KEYWORD} holds the replaced entries of its map, by name"));
        return;
    }
    let mut bases = Vec::new();
    for item in tree.entries_of(value).to_vec() {
        let entry = tree.entry(item).clone();
        if &*entry.key.name == KEYWORD {
            continue;
        }
        let Some((_, target)) = targets.iter().find(|(n, _)| **n == *entry.key.name) else {
            let at = tree.entry_place(item);
            problems.error(&at, format!("\"{}\" of {KEYWORD} is the base of no entry beside it", entry.key.name));
            continue;
        };
        restore(tree, entry.value, problems);
        let base = tree.detached(holder, &entry.key.raw, entry.value, entry.pos.clone());
        tree.entries[*target].base = Some(base);
        bases.push((entry.key.name.to_string(), base));
    }
    if let Some(deeper) = tree.get(value, KEYWORD) {
        attach(tree, holder, deeper, &bases, problems);
    }
}

/// Writes the merged form of a tree as plain data. `reads_base` tells whether a formula under the
/// entry reads its `base`.
pub fn write(tree: &Tree, node: NodeId, reads_base: &dyn Fn(EntryId) -> bool) -> Value {
    match &tree.node(node).kind {
        NodeKind::Scalar(s) => s.value.clone(),
        NodeKind::List(items) => Value::from(items.iter().map(|i| write(tree, *i, reads_base)).collect::<Vec<_>>()),
        NodeKind::Map(entries) => {
            let mut data = Map::new();
            let mut bases = Vec::new();
            for e in entries {
                let entry = tree.entry(*e);
                data.insert(entry.key.raw.clone(), write(tree, entry.value, reads_base));
                if let Some(b) = entry.base
                    && reads_base(*e)
                {
                    bases.push(b);
                }
            }
            if !bases.is_empty() {
                data.insert(KEYWORD.into(), write_bases(tree, &bases, reads_base));
            }
            Value::from(data)
        }
    }
}

fn write_bases(tree: &Tree, bases: &[EntryId], reads_base: &dyn Fn(EntryId) -> bool) -> Value {
    let mut data = Map::new();
    let mut deeper = Vec::new();
    for b in bases {
        let entry = tree.entry(*b);
        data.insert(entry.key.raw.clone(), write(tree, entry.value, reads_base));
        if let Some(d) = entry.base
            && reads_base(*b)
        {
            deeper.push(d);
        }
    }
    if !deeper.is_empty() {
        data.insert(KEYWORD.into(), write_bases(tree, &deeper, reads_base));
    }
    Value::from(data)
}
