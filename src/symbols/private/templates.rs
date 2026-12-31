//! A matched include runs in the caller's class scope. Keep possible uses
//! separate from the file's own call lookup since several classes can load it.
use super::{Call, CallbackInput, Edge, Site, Symbol, eligible, includes};
use crate::symbols::methods::Receiver;
use std::collections::{HashMap, HashSet};

type Position = (u32, u32);

#[derive(Default)]
pub(super) struct Templates<'a> {
    roots: HashMap<(&'a str, Position), Vec<&'a str>>,
    nested: HashMap<&'a str, Vec<&'a str>>,
    names: HashMap<&'a str, HashSet<String>>,
}

impl<'a> Templates<'a> {
    pub(super) fn new(links: &'a [Site<includes::Link>]) -> Self {
        let mut result = Self::default();
        for site in links {
            let Some(target) = site.item.target() else {
                continue;
            };
            let path = site.path.as_str();
            match site.item.context {
                includes::Context::Method(pos) => {
                    result.roots.entry((path, pos)).or_default().push(target)
                }
                includes::Context::File => result.nested.entry(path).or_default().push(target),
                includes::Context::Detached => continue,
            }
        }
        result
    }

    pub(super) fn observe(&mut self, path: &'a str, call: &Call) {
        if call.file_scope
            && call.operator.is_scoped()
            && matches!(call.receiver, Receiver::Current { scope: None })
            && let Some(name) = &call.name
        {
            self.names
                .entry(path)
                .or_default()
                .insert(name.to_ascii_lowercase());
        }
    }

    pub(super) fn add_edges(&self, symbol: &Symbol, edges: &mut Vec<Edge>) {
        if self.names.is_empty() || self.roots.is_empty() {
            return;
        }
        let methods = &symbol.declaration.methods;
        for method in methods {
            let pos = (method.line, method.column);
            let Some(roots) = self.roots.get(&(symbol.path.as_str(), pos)) else {
                continue;
            };
            let names = self.names_from(roots);
            for (target, callee) in methods.iter().enumerate() {
                if eligible(callee) && names.contains(callee.name.to_ascii_lowercase().as_str()) {
                    edges.push(Edge {
                        reference: None,
                        input: CallbackInput::Unknown,
                        caller: Some(pos),
                        target,
                    });
                }
            }
        }
    }

    // Visit each file once per caller. Two methods sharing a template
    // can have different entry paths, even in the same class.
    fn names_from(&self, roots: &[&'a str]) -> HashSet<&str> {
        let mut names = HashSet::new();
        let mut pending = roots.to_vec();
        let mut seen = HashSet::new();
        while let Some(file) = pending.pop() {
            if !seen.insert(file) {
                continue;
            }
            if let Some(children) = self.nested.get(file) {
                pending.extend(children);
            }
            if let Some(calls) = self.names.get(file) {
                names.extend(calls.iter().map(String::as_str));
            }
        }
        names
    }
}
