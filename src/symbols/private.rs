//! A reference is evidence of a possible use, never proof of reachability.
mod templates;

use super::{
    Declaration, Kind, Link, Site, Symbol, TypeIndex,
    callables::{CallbackValue, Evidence, Reference},
    includes,
    methods::{Call, CallbackInput, Lookup, Method, Visibility},
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use xxhash_rust::xxh3::xxh3_64;

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Review {
    Referenced {
        reachability: Reachability,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        private_callers: Vec<PrivateCaller>,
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
    BoundClosure,
    UncertainCaller,
}

// Keep only the fixed edges of computed class and method names.
// A collision can only withhold a review candidate.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) struct NamePattern {
    prefix_len: usize,
    prefix: u64,
    suffix_len: usize,
    suffix: u64,
}

impl NamePattern {
    pub fn new(prefix: &[u8], suffix: &[u8]) -> Option<Self> {
        if prefix.is_empty() && suffix.is_empty() {
            return None;
        }
        Some(Self {
            prefix_len: prefix.len(),
            prefix: xxh3_64(&prefix.to_ascii_lowercase()),
            suffix_len: suffix.len(),
            suffix: xxh3_64(&suffix.to_ascii_lowercase()),
        })
    }

    pub(super) fn lengths(&self) -> (usize, usize) {
        (self.prefix_len, self.suffix_len)
    }

    fn matches(&self, name: &[u8]) -> bool {
        // An unknown middle can be empty, but the fixed parts cannot overlap.
        name.len() >= self.prefix_len + self.suffix_len
            && xxh3_64(&name[..self.prefix_len]) == self.prefix
            && xxh3_64(&name[name.len() - self.suffix_len..]) == self.suffix
    }
}

#[derive(Eq, PartialEq, Hash)]
struct Dispatcher {
    caller: (u32, u32),
    via_parameter: bool,
}

#[derive(Default)]
pub struct Hints {
    names: HashMap<String, Option<Reason>>,
    indirect_names: Option<HashSet<u64>>,
    patterns: Vec<NamePattern>,
    pub(crate) method_exists_fallback: Option<String>,
    dynamic: bool,
    dynamic_callers: HashSet<Dispatcher>,
    reflected: bool,
    guarded_tables: Vec<u64>,
    trait_properties: HashSet<u64>,
    unknown_property: bool,
}

impl Hints {
    pub fn for_type(kind: Kind) -> Self {
        if kind == Kind::Trait {
            Self::indirect()
        } else {
            Self::default()
        }
    }

    // Traits and bound closures can refer to names declared in another file.
    pub fn indirect() -> Self {
        Self {
            indirect_names: Some(HashSet::new()),
            ..Self::default()
        }
    }

    fn may_use(&self, name: &str) -> bool {
        self.dynamic
            || self
                .indirect_names
                .as_ref()
                .is_none_or(|names| names.contains(&xxh3_64(name.as_bytes())))
            || self.matches_pattern(name)
    }

    pub fn declare(&mut self, name: &str, attributed: bool) {
        let reason = attributed.then_some(Reason::Attribute);
        self.names
            .entry(name.to_ascii_lowercase())
            .and_modify(|r| *r = Some(Reason::AmbiguousDeclaration))
            .or_insert(reason);
    }

    pub fn tracks_names(&self) -> bool {
        !self.names.is_empty() || self.indirect_names.is_some()
    }

    pub fn possible_use(&mut self, name: Option<&str>) {
        if !self.tracks_names() {
            return;
        }
        let Some(name) = name else {
            self.dynamic = true;
            return;
        };
        if let Some(names) = &mut self.indirect_names {
            names.insert(xxh3_64(name.to_ascii_lowercase().as_bytes()));
        } else if let Some(reason) = self.names.get_mut(&name.to_ascii_lowercase()) {
            reason.get_or_insert(Reason::PossibleName);
        }
    }

    pub fn dynamic_call(&mut self, caller: Option<(u32, u32)>, via_parameter: bool) {
        // Trait consumers cannot trace the declaring method in their own graph.
        if self.indirect_names.is_none()
            && let Some(position) = caller
        {
            if !self.names.is_empty() {
                self.dynamic_callers.insert(Dispatcher {
                    caller: position,
                    via_parameter,
                });
            }
        } else {
            self.possible_use(None);
        }
    }

    pub fn computed_use(&mut self, pattern: Option<NamePattern>) {
        if !self.tracks_names() || self.dynamic {
            return;
        }
        // Bound comparisons per method even on generated input.
        if let Some(pattern) = pattern
            && self.patterns.len() < 32
        {
            self.patterns.push(pattern);
        } else {
            self.dynamic = true;
        }
    }

    pub fn guard_table(&mut self, name: &str) {
        self.guarded_tables.push(xxh3_64(name.as_bytes()));
    }

    pub fn trait_property(&mut self, name: Option<&str>) {
        if let Some(name) = name {
            self.trait_properties.insert(xxh3_64(name.as_bytes()));
        } else {
            self.unknown_property = true;
        }
    }

    fn matches_pattern(&self, name: &str) -> bool {
        self.patterns
            .iter()
            .any(|pattern| pattern.matches(name.as_bytes()))
    }

    fn reflect(&mut self, name: Option<&str>) {
        if self.indirect_names.is_some() {
            self.possible_use(name);
            return;
        }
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
            .get(name)
            .copied()
            .flatten()
            .or(self.reflected.then_some(Reason::Reflection))
            .or_else(|| {
                (self.dynamic || self.matches_pattern(name)).then_some(Reason::DynamicDispatch)
            })
    }
}

// Keep parse --symbols compatible with its array of method indices.
#[derive(Serialize)]
#[serde(transparent)]
pub struct PrivateCaller {
    pub method: usize,
    #[serde(skip)]
    pub first_reference: Option<ReferenceSite>,
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReferenceSite {
    pub line: u32,
    pub column: u32,
    pub kind: ReferenceKind,
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceKind {
    Call,
    Callable,
    Callback,
}

// A file-local declaration position survives sorting and nested classes.
// Included templates use the position of the method that loads them.
struct Edge {
    reference: Option<ReferenceSite>,
    input: CallbackInput,
    caller: Option<(u32, u32)>,
    target: usize,
}

const MAX_TRAIT_VISITS: usize = 128;

pub(super) fn review(
    symbols: &mut [Symbol],
    types: &TypeIndex,
    calls: &[Site<Call>],
    evidence: &Evidence,
    includes: &[Site<includes::Link>],
) {
    // A lookup can inspect a method without invoking it. Apply the hint
    // to the inspected class, even if the lookup is in a different file.
    for site in &evidence.reflected_methods {
        let class = site.item.class.to_ascii_lowercase();
        let Some(targets) = types.get(&class) else {
            continue;
        };
        // A larger group already withholds every name in each consumer.
        if targets.len() > MAX_TRAIT_VISITS {
            continue;
        }
        for &(index, kind) in targets {
            if kind == Kind::Trait || (kind == Kind::Class && targets.len() == 1) {
                symbols[index]
                    .declaration
                    .hints
                    .reflect(site.item.name.as_deref());
            }
        }
    }

    let mut templates = templates::Templates::new(includes);
    let mut incoming = HashMap::<usize, Vec<Edge>>::new();
    let mut record = |path: &str,
                      caller: Option<(u32, u32)>,
                      lookup: Lookup,
                      input: CallbackInput,
                      reference: ReferenceSite| {
        let Lookup::Candidate(candidate) = lookup else {
            return;
        };
        let symbol = &symbols[candidate.target];
        if eligible(&symbol.declaration.methods[candidate.method]) {
            incoming.entry(candidate.target).or_default().push(Edge {
                reference: Some(reference),
                caller: caller.filter(|_| symbol.path == path),
                target: candidate.method,
                input,
            });
        }
    };
    for site in calls {
        templates.observe(&site.path, &site.item);
        record(
            &site.path,
            site.item.caller,
            site.item.lookup,
            site.item.callback_input,
            ReferenceSite {
                line: site.item.line,
                column: site.item.column,
                kind: ReferenceKind::Call,
            },
        );
    }
    for site in &evidence.callable_references {
        if let Reference::ScopedMethod(call) | Reference::InstanceMethod(call) = &site.item {
            templates.observe(&site.path, call);
            record(
                &site.path,
                call.caller,
                call.lookup,
                CallbackInput::Unknown,
                ReferenceSite {
                    line: call.line,
                    column: call.column,
                    kind: ReferenceKind::Callable,
                },
            );
        }
    }
    // Only retained builtin callbacks count. A project function can shadow
    // a builtin in another file, after the parser collected the argument.
    let mut dynamic = HashMap::new();
    for site in &evidence.callback_arguments {
        if matches!(
            site.item.value,
            CallbackValue::Dynamic | CallbackValue::Method { name: None, .. }
        ) && !site.item.bounded_table
            && let Some(owner) = site.item.owner
        {
            dynamic
                .entry((site.path.as_str(), owner))
                .or_insert_with(HashSet::new)
                .insert(site.item.caller);
        }
        if let CallbackValue::Method { lookup, .. } = &site.item.value {
            record(
                &site.path,
                site.item.caller,
                *lookup,
                CallbackInput::Unknown,
                ReferenceSite {
                    line: site.item.line,
                    column: site.item.column,
                    kind: ReferenceKind::Callback,
                },
            );
        }
    }

    // A class can precede its traits in the index.
    for symbol in symbols.iter_mut() {
        let ty = &mut symbol.declaration;
        if let Some(callers) = dynamic.remove(&(symbol.path.as_str(), (ty.line, ty.column))) {
            for caller in callers {
                ty.hints.dynamic_call(caller, false);
            }
        }
    }
    for index in 0..symbols.len() {
        let ty = &symbols[index].declaration;
        let (Kind::Class, Some(name)) = (ty.kind, &ty.name) else {
            continue;
        };
        if ty.hints.names.is_empty() {
            continue;
        }
        let key = name.to_ascii_lowercase();
        let ambiguous = types[&key].len() > 1;
        let bound = evidence.hints.bound_scopes.get(&key);
        let mut edges = incoming.remove(&index).unwrap_or_default();
        if !ambiguous {
            templates.add_edges(&symbols[index], &mut edges);
        }
        let imports = imported_hints(ty, symbols, types);
        let (nodes, paths) = private_graph(ty, imports.as_deref(), ambiguous, bound, edges);
        review_class(&mut symbols[index].declaration, nodes, paths);
    }
}

// None means any private name could be used. Bound total visits like method
// lookup so cycles, deep nesting and repeated imports all fail conservatively.
fn imported_hints<'a>(
    ty: &'a Declaration,
    symbols: &'a [Symbol],
    types: &TypeIndex,
) -> Option<Vec<&'a Hints>> {
    let mut imports = Vec::new();
    let mut pending = vec![ty];
    while let Some(owner) = pending.pop() {
        if owner.trait_adaptations {
            return None;
        }
        for relation in &owner.relations {
            if !matches!(relation.kind, Link::Uses) {
                continue;
            }
            // PHP can declare different versions of a trait conditionally.
            // Any variant may use a helper. Never choose one as the call target.
            let name = relation.name.as_ref()?.to_ascii_lowercase();
            let targets = types.get(&name)?;
            if targets.len() > MAX_TRAIT_VISITS - imports.len() {
                return None;
            }
            for &(target, kind) in targets {
                let imported = &symbols[target].declaration;
                if kind != Kind::Trait || imported.hints.dynamic {
                    return None;
                }
                imports.push(&imported.hints);
                pending.push(imported);
            }
        }
    }
    Some(imports)
}

fn eligible(method: &Method) -> bool {
    method.visibility == Visibility::Private && method.has_body && !method.name.starts_with("__")
}

#[derive(Default)]
struct Node {
    reason: Option<Reason>,
    entry: bool,
    callers: Vec<PrivateCaller>,
    callees: Vec<usize>,
}

fn private_graph(
    ty: &Declaration,
    imports: Option<&[&Hints]>,
    ambiguous: bool,
    bound: Option<&Hints>,
    edges: Vec<Edge>,
) -> (Vec<Node>, Vec<Reachability>) {
    // An imported trait shares private storage. A closure bound to the
    // class can also write it outside the methods checked by the parser.
    let tables = &ty.hints.guarded_tables;
    let open_table = !tables.is_empty()
        && (bound.is_some()
            || imports.is_some_and(|traits| {
                traits.iter().any(|t| {
                    t.unknown_property || tables.iter().any(|p| t.trait_properties.contains(p))
                })
            }));
    let possible_trait_use = |name: &str| match imports {
        None => true,
        Some(traits) => traits.iter().any(|hints| hints.may_use(name)),
    };
    let mut positions = HashMap::new();
    let mut nodes: Vec<Node> = ty.methods.iter().map(|_| Node::default()).collect();
    for (i, method) in ty.methods.iter().enumerate() {
        if !eligible(method) {
            continue;
        }
        positions.insert((method.line, method.column), i);
        let name = method.name.to_ascii_lowercase();
        nodes[i].reason = if ambiguous {
            Some(Reason::AmbiguousDeclaration)
        } else if possible_trait_use(&name) {
            Some(Reason::TraitUse)
        } else {
            ty.hints
                .reason(&name)
                .or(open_table.then_some(Reason::DynamicDispatch))
                .or_else(|| {
                    bound
                        .filter(|hints| hints.may_use(&name))
                        .map(|_| Reason::BoundClosure)
                })
        };
    }
    for edge in &edges {
        let target = edge.target;
        if let Some(&source) = edge.caller.as_ref().and_then(|pos| positions.get(pos)) {
            nodes[source].callees.push(target);
            nodes[target].callers.push(PrivateCaller {
                method: source,
                first_reference: edge.reference,
            });
        } else {
            // Public, protected, magic and out-of-scope callers are possible entries.
            nodes[target].entry = true;
        }
    }

    // A dynamic call cannot make its own isolated caller reachable. Once any
    // dispatcher has a possible entry, every remaining private name is in play.
    let mut paths = trace(&nodes);
    let dispatchers = &ty.hints.dynamic_callers;
    let closed = dispatchers
        .iter()
        .any(|site| site.via_parameter)
        .then(|| closure_inputs(&nodes, &edges, &positions));
    if dispatchers.iter().any(|site| {
        let Some(&i) = positions.get(&site.caller) else {
            return true;
        };
        if site.via_parameter && closed.as_ref().is_some_and(|inputs| inputs[i]) {
            return false;
        }
        paths[i] != Reachability::NoEntryPath
    }) {
        for (node, path) in nodes.iter_mut().zip(&mut paths) {
            if *path != Reachability::EntryPath {
                *path = Reachability::Uncertain;
                if matches!(node.reason, None | Some(Reason::BoundClosure)) {
                    node.reason = Some(Reason::DynamicDispatch);
                }
            }
        }
    }
    (nodes, paths)
}

// Require actual callers and no evidence of indirect access. A second
// pass accepts one forwarding hop only from a literal-only source.
// A cycle cannot establish its own input, regardless of iteration order.
fn closure_inputs(
    nodes: &[Node],
    edges: &[Edge],
    positions: &HashMap<(u32, u32), usize>,
) -> Vec<bool> {
    let mut closed: Vec<_> = nodes
        .iter()
        .map(|node| node.reason.is_none() && (node.entry || !node.callers.is_empty()))
        .collect();
    let mut direct = closed.clone();
    for edge in edges {
        direct[edge.target] &= edge.input == CallbackInput::Literal;
    }
    for edge in edges {
        closed[edge.target] &= match edge.input {
            CallbackInput::Unknown => false,
            CallbackInput::Literal => true,
            CallbackInput::Forwarded => edge
                .caller
                .as_ref()
                .and_then(|pos| positions.get(pos))
                .is_some_and(|&i| direct[i]),
        };
    }
    closed
}

fn review_class(ty: &mut Declaration, nodes: Vec<Node>, paths: Vec<Reachability>) {
    for ((method, mut node), reachability) in ty.methods.iter_mut().zip(nodes).zip(paths) {
        if !eligible(method) {
            continue;
        }
        method.private_review = Some(if node.entry || !node.callers.is_empty() {
            // Calls, callables and callbacks arrive in separate passes. Prefer
            // the earliest concrete site over an inferred template edge.
            node.callers.sort_unstable_by_key(|caller| {
                (
                    caller.method,
                    caller.first_reference.is_none(),
                    caller.first_reference,
                )
            });
            node.callers.dedup_by_key(|caller| caller.method);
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
