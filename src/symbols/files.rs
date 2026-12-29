//! Possible file dependencies, never evidence that a specific body executes.
//! Retain one shortest path per file so callers can inspect the supporting sites.
use super::{
    ClassUse, Relation, Resolution, Site, Symbol,
    callables::{CallbackValue, Evidence, Reference},
    includes, laravel,
    methods::{Call, Lookup},
};
use crate::{
    composer,
    project::{Entry, Outcome, relative_path},
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ComposerAutoload,
    ComposerAutoloadDev,
    ComposerBin,
    PhpCommand,
    WebConvention,
    Configured,
}

pub type Roots = BTreeMap<String, BTreeSet<Reason>>;

pub fn roots(
    entries: &[Entry],
    composer: &composer::Evidence,
    eager: &HashSet<&str>,
    configured: &[String],
) -> Result<Option<Roots>, String> {
    let mut unmatched: BTreeSet<_> = configured.iter().map(String::as_str).collect();
    let mut roots = Roots::new();
    let production = composer.eager_files(false);
    for &path in eager {
        let reason = if production.contains(path) {
            Reason::ComposerAutoload
        } else {
            Reason::ComposerAutoloadDev
        };
        roots.entry(path.into()).or_default().insert(reason);
    }
    for path in composer.binaries() {
        roots
            .entry(path.into())
            .or_default()
            .insert(Reason::ComposerBin);
    }
    for entry in entries {
        let file = match &entry.outcome {
            Outcome::Parsed(file) => file,
            Outcome::Ignored(_) => continue,
            Outcome::Diagnostic(_) | Outcome::Failed(_) => return Ok(None),
        };
        // Lossy report paths could join two distinct files into one node.
        if entry.path.to_str().is_none() {
            if configured.is_empty() {
                return Ok(None);
            }
            return Err("entry_points require UTF-8 paths for all parsed files".into());
        }
        let path = relative_path(&entry.path);
        if matches!(path.as_str(), "index.php" | "public/index.php") {
            roots
                .entry(path.clone())
                .or_default()
                .insert(Reason::WebConvention);
        }
        if file.php_command {
            roots
                .entry(path.clone())
                .or_default()
                .insert(Reason::PhpCommand);
        }
        if unmatched.remove(path.as_str()) {
            roots.entry(path).or_default().insert(Reason::Configured);
        }
    }
    if let Some(path) = unmatched.first() {
        return Err(format!(
            "entry_points: no parsed file matches {path:?}. Check the spelling and scan exclusions."
        ));
    }
    Ok(Some(roots))
}

pub type Trace = BTreeMap<String, Step>;

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    EntryPoint {
        reasons: BTreeSet<Reason>,
    },
    Reference {
        from: String,
        via: &'static str,
        line: u32,
        column: u32,
    },
}

pub fn trace(
    roots: Roots,
    includes: &[Site<includes::Link>],
    laravel: &laravel::Evidence,
    symbols: &[Symbol],
    classes: &[Site<Relation<ClassUse>>],
    calls: &[Site<Call>],
    evidence: &Evidence,
) -> Trace {
    if roots.is_empty() {
        return Trace::new();
    }
    let mut graph = Graph::default();
    for site in includes {
        let link = &site.item;
        if let Some(to) = link.target() {
            graph.add(&site.path, to, "include", link.line, link.column);
        }
    }
    for site in &laravel.routes {
        let route = &site.item;
        graph.add(
            &site.path,
            &route.target,
            "laravel_route",
            route.line,
            route.column,
        );
    }
    for site in &laravel.commands {
        let command = &site.item;
        graph.add(
            &site.path,
            &symbols[command.target].path,
            "laravel_command",
            command.line,
            command.column,
        );
    }
    for site in classes {
        let reference = &site.item;
        if let Some(config) = laravel.config_for_new(site, symbols) {
            graph.add(
                &site.path,
                config,
                "laravel_config",
                reference.line,
                reference.column,
            );
        }
        if let Resolution::Unique { target } = reference.resolution {
            graph.add(
                &site.path,
                &symbols[target].path,
                "class_reference",
                reference.line,
                reference.column,
            );
        }
    }
    for symbol in symbols {
        for relation in &symbol.declaration.relations {
            if let Resolution::Unique { target } = relation.resolution {
                graph.add(
                    &symbol.path,
                    &symbols[target].path,
                    "relation",
                    relation.line,
                    relation.column,
                );
            }
        }
    }
    for site in calls {
        let call = &site.item;
        if laravel::Evidence::builder(site) {
            if laravel.has_bootstrap_providers() {
                graph.add(
                    &site.path,
                    laravel::PROVIDERS,
                    "laravel_providers",
                    call.line,
                    call.column,
                );
            }
            if let Some(config) = laravel.default_config() {
                graph.add(&site.path, config, "laravel_config", call.line, call.column);
            }
        }
        if let Lookup::Candidate(method) = call.lookup {
            graph.add(
                &site.path,
                &symbols[method.target].path,
                "method_call",
                call.line,
                call.column,
            );
        }
    }
    graph.callables(symbols, evidence);
    graph.add_policies(&roots, laravel, symbols);
    graph.trace(roots)
}

struct Edge<'a> {
    to: &'a str,
    via: &'static str,
    line: u32,
    column: u32,
}

#[derive(Default)]
struct Graph<'a>(HashMap<&'a str, Vec<Edge<'a>>>);

impl<'a> Graph<'a> {
    fn add(&mut self, from: &'a str, to: &'a str, via: &'static str, line: u32, column: u32) {
        if from != to {
            self.0.entry(from).or_default().push(Edge {
                to,
                via,
                line,
                column,
            });
        }
    }

    fn add_policies(&mut self, roots: &Roots, laravel: &laravel::Evidence, symbols: &'a [Symbol]) {
        if laravel.policies.is_empty() {
            return;
        }
        let mut excluded = HashSet::new();
        if !laravel.policy_overrides.is_empty() {
            // Only explicit choices reachable before guessing count. In
            // particular, ignore disconnected test providers.
            let known = self.reachable(roots);
            for site in &laravel.policy_overrides {
                if !known.contains(site.path.as_str()) {
                    continue;
                }
                let laravel::PolicyOverride::Model(name) = &site.item else {
                    return;
                };
                excluded.insert(name.as_str());
            }
        }
        for pair in &laravel.policies {
            let model = &symbols[pair.model];
            let class = &model.declaration;
            if class
                .name
                .as_deref()
                .is_some_and(|name| excluded.contains(name))
            {
                continue;
            }
            self.add(
                &model.path,
                &symbols[pair.policy].path,
                "laravel_policy",
                class.line,
                class.column,
            );
        }
    }

    // No path copies or predecessor records for the optional prepass.
    fn reachable<'b>(&'b self, roots: &'b Roots) -> HashSet<&'b str> {
        let mut pending: Vec<_> = roots.keys().map(String::as_str).collect();
        let mut seen: HashSet<_> = pending.iter().copied().collect();
        while let Some(path) = pending.pop() {
            let Some(edges) = self.0.get(path) else {
                continue;
            };
            for edge in edges {
                if seen.insert(edge.to) {
                    pending.push(edge.to);
                }
            }
        }
        seen
    }

    fn trace(mut self, roots: Roots) -> Trace {
        // Seed all roots before following any edge. Root order and edge insertion
        // order break ties independently of the hash map's iteration order.
        let mut pending = VecDeque::new();
        let mut trace = Trace::new();
        for (path, reasons) in roots {
            pending.push_back(path.clone());
            trace.insert(path, Step::EntryPoint { reasons });
        }
        while let Some(from) = pending.pop_front() {
            for edge in self.0.remove(from.as_str()).unwrap_or_default() {
                if trace.contains_key(edge.to) {
                    continue;
                }
                pending.push_back(edge.to.into());
                trace.insert(
                    edge.to.into(),
                    Step::Reference {
                        from: from.clone(),
                        via: edge.via,
                        line: edge.line,
                        column: edge.column,
                    },
                );
            }
        }
        trace
    }

    fn callables(&mut self, symbols: &'a [Symbol], evidence: &'a Evidence) {
        for site in evidence
            .function_calls
            .iter()
            .chain(&evidence.callable_references)
        {
            let (line, column) = site.item.location();
            match &site.item {
                Reference::Function { names, .. } => {
                    for name in names {
                        let Resolution::Unique { target } = name.resolution else {
                            continue;
                        };
                        let to = &evidence.functions[target].path;
                        self.add(&site.path, to, "function_reference", line, column);
                    }
                }
                Reference::ScopedMethod(call) | Reference::InstanceMethod(call) => {
                    if let Lookup::Candidate(method) = call.lookup {
                        let to = &symbols[method.target].path;
                        self.add(&site.path, to, "method_reference", line, column);
                    }
                }
                Reference::Dynamic { .. } => {}
            }
        }
        for site in &evidence.callback_arguments {
            let callback = &site.item;
            let to = match &callback.value {
                CallbackValue::Function(name) => {
                    let Resolution::Unique { target } = name.resolution else {
                        continue;
                    };
                    &evidence.functions[target].path
                }
                CallbackValue::Method {
                    lookup: Lookup::Candidate(method),
                    ..
                } => &symbols[method.target].path,
                _ => continue,
            };
            self.add(&site.path, to, "callback", callback.line, callback.column);
        }
    }
}
