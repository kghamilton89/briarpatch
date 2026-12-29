//! A reference is evidence of a possible use, never proof of reachability.
use super::{
    Declaration, Kind, Link, Site, Symbol, TypeIndex,
    callables::{CallbackValue, Evidence, Reference},
    methods::{Call, Lookup, Method, Visibility},
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Review {
    Referenced {
        reachability: Reachability,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        private_callers: Vec<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<Reason>,
    },
    Uncertain {
        reason: Reason,
    },
    NoReferenceFound,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reachability {
    EntryPath,
    Uncertain,
    NoEntryPath,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    AmbiguousDeclaration,
    Attribute,
    TraitUse,
    DynamicDispatch,
    PossibleName,
    Reflection,
    UncertainCaller,
}

// Collect only the names under review. Never copy arbitrary string literals
// into the report or keep a project-wide dictionary of their contents.
#[derive(Default)]
pub struct Hints {
    names: HashMap<String, Option<Reason>>,
    dynamic: bool,
    reflected: bool,
}

impl Hints {
    pub fn declare(&mut self, name: &str, attributed: bool) {
        let reason = attributed.then_some(Reason::Attribute);
        self.names
            .entry(name.to_ascii_lowercase())
            .and_modify(|r| *r = Some(Reason::AmbiguousDeclaration))
            .or_insert(reason);
    }

    pub fn possible_use(&mut self, name: Option<&str>) {
        if self.names.is_empty() {
            return;
        }
        let Some(name) = name else {
            self.dynamic = true;
            return;
        };
        if let Some(reason) = self.names.get_mut(&name.to_ascii_lowercase()) {
            reason.get_or_insert(Reason::PossibleName);
        }
    }

    fn reflect(&mut self, name: Option<&str>) {
        let Some(name) = name else {
            self.reflected = true;
            return;
        };
        if let Some(reason) = self.names.get_mut(&name.to_ascii_lowercase())
            && matches!(reason, None | Some(Reason::PossibleName))
        {
            *reason = Some(Reason::Reflection);
        }
    }

    fn reason(&self, name: &str) -> Option<Reason> {
        self.names
            .get(&name.to_ascii_lowercase())
            .copied()
            .flatten()
            .or(self.reflected.then_some(Reason::Reflection))
            .or(self.dynamic.then_some(Reason::DynamicDispatch))
    }
}

// A file-local declaration position survives sorting and nested classes.
// A reference from another file always crosses the class boundary.
struct Edge {
    caller: Option<(u32, u32)>,
    target: usize,
}

pub(super) fn review(
    symbols: &mut [Symbol],
    types: &TypeIndex,
    calls: &[Site<Call>],
    evidence: &Evidence,
) {
    // A lookup can inspect a method without invoking it. Apply the hint
    // to the inspected class, even if the lookup is in a different file.
    for site in &evidence.reflected_methods {
        let class = site.item.class.to_ascii_lowercase();
        let Some([(index, Kind::Class)]) = types.get(&class).map(Vec::as_slice) else {
            continue;
        };
        symbols[*index]
            .declaration
            .hints
            .reflect(site.item.name.as_deref());
    }

    let mut incoming = HashMap::<usize, Vec<Edge>>::new();
    let mut record = |path: &str, caller: Option<(u32, u32)>, lookup: Lookup| {
        let Lookup::Candidate(candidate) = lookup else {
            return;
        };
        let symbol = &symbols[candidate.target];
        if eligible(&symbol.declaration.methods[candidate.method]) {
            incoming.entry(candidate.target).or_default().push(Edge {
                caller: caller.filter(|_| symbol.path == path),
                target: candidate.method,
            });
        }
    };
    for site in calls {
        record(&site.path, site.item.caller, site.item.lookup);
    }
    for site in &evidence.callable_references {
        if let Reference::ScopedMethod(call) | Reference::InstanceMethod(call) = &site.item {
            record(&site.path, call.caller, call.lookup);
        }
    }
    // Only retained builtin callbacks count. A project function can shadow
    // a builtin in another file, after the parser collected the argument.
    let mut dynamic = HashSet::new();
    for site in &evidence.callback_arguments {
        if matches!(
            site.item.value,
            CallbackValue::Dynamic | CallbackValue::Method { name: None, .. }
        ) && let Some(owner) = site.item.owner
        {
            dynamic.insert((site.path.as_str(), owner));
        }
        if let CallbackValue::Method { lookup, .. } = &site.item.value {
            record(&site.path, site.item.caller, *lookup);
        }
    }

    for (index, symbol) in symbols.iter_mut().enumerate() {
        let ty = &mut symbol.declaration;
        let (Kind::Class, Some(name)) = (ty.kind, &ty.name) else {
            continue;
        };
        if ty.hints.names.is_empty() {
            continue;
        }
        if dynamic.contains(&(symbol.path.as_str(), (ty.line, ty.column))) {
            ty.hints.dynamic = true;
        }
        let class_reason = if types[&name.to_ascii_lowercase()].len() > 1 {
            Some(Reason::AmbiguousDeclaration)
        } else if ty.relations.iter().any(|r| matches!(r.kind, Link::Uses)) {
            Some(Reason::TraitUse)
        } else {
            None
        };
        review_class(
            ty,
            class_reason,
            incoming.remove(&index).unwrap_or_default(),
        );
    }
}

fn eligible(method: &Method) -> bool {
    method.visibility == Visibility::Private && method.has_body && !method.name.starts_with("__")
}

#[derive(Default)]
struct Node {
    reason: Option<Reason>,
    entry: bool,
    callers: Vec<usize>,
    callees: Vec<usize>,
}

fn review_class(ty: &mut Declaration, class_reason: Option<Reason>, edges: Vec<Edge>) {
    let mut positions = HashMap::new();
    let mut nodes: Vec<Node> = ty.methods.iter().map(|_| Node::default()).collect();
    for (i, method) in ty.methods.iter().enumerate() {
        if eligible(method) {
            positions.insert((method.line, method.column), i);
            nodes[i].reason = class_reason.or_else(|| ty.hints.reason(&method.name));
        }
    }
    for Edge { caller, target } in edges {
        if let Some(&source) = caller.as_ref().and_then(|pos| positions.get(pos)) {
            nodes[source].callees.push(target);
            nodes[target].callers.push(source);
        } else {
            // Public, protected, magic and out-of-scope callers are possible entries.
            nodes[target].entry = true;
        }
    }

    let paths = trace(&nodes);
    for ((method, mut node), reachability) in ty.methods.iter_mut().zip(nodes).zip(paths) {
        if !eligible(method) {
            continue;
        }
        method.private_review = Some(if node.entry || !node.callers.is_empty() {
            node.callers.sort_unstable();
            node.callers.dedup();
            Review::Referenced {
                reachability,
                private_callers: node.callers,
                reason: (reachability == Reachability::Uncertain)
                    .then_some(node.reason.unwrap_or(Reason::UncertainCaller)),
            }
        } else if let Some(reason) = node.reason {
            Review::Uncertain { reason }
        } else {
            Review::NoReferenceFound
        });
    }
}

// Walk real entry edges first. Uncertain roots can only reach the remaining
// methods. Each node enters the worklist at most once, even in a cycle.
fn trace(nodes: &[Node]) -> Vec<Reachability> {
    use Reachability::*;
    let mut paths = vec![NoEntryPath; nodes.len()];
    let mut pending = Vec::new();
    for path in [EntryPath, Uncertain] {
        for (i, node) in nodes.iter().enumerate() {
            let root = if path == EntryPath {
                node.entry
            } else {
                node.reason.is_some()
            };
            if root && paths[i] == NoEntryPath {
                paths[i] = path;
                pending.push(i);
            }
        }
        while let Some(i) = pending.pop() {
            for &next in &nodes[i].callees {
                if paths[next] == NoEntryPath {
                    paths[next] = path;
                    pending.push(next);
                }
            }
        }
    }
    paths
}
