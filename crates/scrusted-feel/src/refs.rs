//! The names a formula reads, found without evaluating it (SPEC 3.5).

use std::collections::HashSet;
use std::sync::Arc;

use crate::ast::{Args, Expr, ExprKind, Span};

/// A name a formula reads: `prerequisites.local` is head `prerequisites`, path `[local]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The first name.
    pub head: Arc<str>,
    /// The field names that follow, up to the first `[ ]` or call.
    pub path: Vec<Arc<str>>,
    /// The name is called: `fileExists(...)`.
    pub call: bool,
    /// Inside `[ ]`, where a bare name may be a field of the item.
    pub in_filter: bool,
    /// Position in the formula.
    pub span: Span,
}

impl Reference {
    /// The whole name as written: `prerequisites.local`.
    pub fn name(&self) -> String {
        let mut out = self.head.to_string();
        for part in &self.path {
            out.push('.');
            out.push_str(part);
        }
        out
    }
}

/// The references of a formula, in the order written, and the names it makes itself.
pub fn references(expr: &Expr) -> Vec<Reference> {
    let mut own = HashSet::new();
    collect_own(expr, &mut own);
    let mut out = Vec::new();
    walk(expr, false, &mut out);
    out.retain(|r: &Reference| !own.contains(&*r.head) && !(r.in_filter && &*r.head == "item"));
    out
}

/// Names the formula gives itself, anywhere in it: loop variables, parameters, context entries.
/// A formula that reads a key and also declares a local of the same name does not get the key.
fn collect_own(expr: &Expr, own: &mut HashSet<String>) {
    match &expr.kind {
        ExprKind::For(its, _) => {
            own.insert("partial".into());
            for it in its {
                own.insert(it.name.to_string());
            }
        }
        ExprKind::Quantified(_, its, _) => {
            for (name, _) in its {
                own.insert(name.to_string());
            }
        }
        ExprKind::Function(params, _) => {
            for p in params.iter() {
                own.insert(p.to_string());
            }
        }
        ExprKind::Context(entries) => {
            for (key, _) in entries {
                own.insert(key.to_string());
            }
        }
        _ => {}
    }
    for child in expr.children() {
        collect_own(child, own);
    }
}

/// A bare name, the field names after it, and its place.
pub(crate) type PathOf<'a> = (&'a Arc<str>, Vec<Arc<str>>, Span);

/// The base name and the field names of `a.b.c`, when the chain starts at a bare name.
pub(crate) fn path_of(expr: &Expr) -> Option<PathOf<'_>> {
    match &expr.kind {
        ExprKind::Name(n) => Some((n, Vec::new(), expr.span)),
        ExprKind::Path(base, field) => {
            let (head, mut path, span) = path_of(base)?;
            path.push(field.clone());
            Some((head, path, span))
        }
        _ => None,
    }
}

fn walk(expr: &Expr, in_filter: bool, out: &mut Vec<Reference>) {
    match &expr.kind {
        ExprKind::Name(_) | ExprKind::Path(..) => {
            if let Some((head, path, span)) = path_of(expr) {
                out.push(Reference { head: head.clone(), path, call: false, in_filter, span: span.to(expr.span) });
                return;
            }
            if let ExprKind::Path(base, _) = &expr.kind {
                walk(base, in_filter, out);
            }
        }
        ExprKind::Call(callee, args) => {
            match &callee.kind {
                ExprKind::Name(n) => out.push(Reference { head: n.clone(), path: Vec::new(), call: true, in_filter, span: callee.span }),
                _ => walk(callee, in_filter, out),
            }
            match args {
                Args::Positional(list) => list.iter().for_each(|a| walk(a, in_filter, out)),
                Args::Named(list) => list.iter().for_each(|(_, a)| walk(a, in_filter, out)),
            }
        }
        ExprKind::Filter(list, cond) => {
            walk(list, in_filter, out);
            walk(cond, true, out);
        }
        _ => {
            for child in expr.children() {
                walk(child, in_filter, out);
            }
        }
    }
}
