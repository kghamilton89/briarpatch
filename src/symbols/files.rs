//! Possible file dependencies, never evidence that a specific body executes.
//! Retain one shortest path per file so callers can inspect the supporting sites.
use super::{
    ClassUse, Relation, Resolution, Site, Symbol,
    callables::{CallbackValue, Evidence, Reference},
    includes,
    methods::{Call, Lookup},
};
use crate::{
    composer,
    project::{Entry, Outcome, relative_path},
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::Path;

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ComposerAutoload,
    ComposerAutoloadDev,
    ComposerBin,
    PhpCommand,
    WebConvention,
}

pub type Roots = BTreeMap<String, BTreeSet<Reason>>;

pub fn roots(
    entries: &[Entry],
    composer: &composer::Evidence,
    eager: &HashSet<&str>,
) -> Option<Roots> {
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
        let Outcome::Parsed(file) = &entry.outcome else {
            continue;
        };
        // Lossy report paths could join two distinct files into one node.
        entry.path.to_str()?;
        let web =
            entry.path == Path::new("index.php") || entry.path == Path::new("public/index.php");
        if web {
            roots
                .entry(relative_path(&entry.path))
                .or_default()
                .insert(Reason::WebConvention);
        }
        if file.php_command {
            roots
                .entry(relative_path(&entry.path))
                .or_default()
                .insert(Reason::PhpCommand);
        }
    }
    Some(roots)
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
    for site in classes {
        let reference = &site.item;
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
