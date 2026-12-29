//! A reference is evidence of a possible use, never proof of reachability.
use super::{
    Kind, Link, Site, Symbol, TypeIndex,
    callables::{CallbackValue, Evidence, Reference},
    methods::{Call, Lookup, Visibility},
};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Review {
    Referenced,
    Uncertain { reason: Reason },
    NoReferenceFound,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    AmbiguousDeclaration,
    Attribute,
    TraitUse,
    DynamicDispatch,
    PossibleName,
}

// Collect only the names under review. Never copy arbitrary string literals
// into the report or keep a project-wide dictionary of their contents.
#[derive(Default)]
pub struct Hints {
    names: HashMap<String, Option<Reason>>,
    dynamic: bool,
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

    fn reason(&self, name: &str) -> Option<Reason> {
        self.names
            .get(&name.to_ascii_lowercase())
            .copied()
            .flatten()
            .or(self.dynamic.then_some(Reason::DynamicDispatch))
    }
}

pub(super) fn review(
    symbols: &mut [Symbol],
    types: &TypeIndex,
    calls: &[Site<Call>],
    evidence: &Evidence,
) {
    for symbol in symbols.iter_mut() {
        let ty = &mut symbol.declaration;
        let (Kind::Class, Some(name)) = (ty.kind, &ty.name) else {
            continue;
        };
        if ty.hints.names.is_empty() {
            continue;
        }
        let class_reason = if types[&name.to_ascii_lowercase()].len() > 1 {
            Some(Reason::AmbiguousDeclaration)
        } else if ty.relations.iter().any(|r| matches!(r.kind, Link::Uses)) {
            Some(Reason::TraitUse)
        } else {
            None
        };
        for method in &mut ty.methods {
            if method.visibility != Visibility::Private
                || !method.has_body
                || method.name.starts_with("__")
            {
                continue;
            }
            method.private_review = Some(
                match class_reason.or_else(|| ty.hints.reason(&method.name)) {
                    Some(reason) => Review::Uncertain { reason },
                    None => Review::NoReferenceFound,
                },
            );
        }
    }

    // Only the resolver's actual target can count as a reference. A same-name
    // method on an unrelated class must not mask a missing reference.
    let mut mark = |lookup: Lookup| {
        if let Lookup::Candidate(candidate) = lookup {
            let method = &mut symbols[candidate.target].declaration.methods[candidate.method];
            if method.private_review.is_some() {
                method.private_review = Some(Review::Referenced);
            }
        }
    };
    for call in calls {
        mark(call.item.lookup);
    }
    for site in &evidence.callable_references {
        if let Reference::ScopedMethod(call) | Reference::InstanceMethod(call) = &site.item {
            mark(call.lookup);
        }
    }
    for site in &evidence.callback_arguments {
        if let CallbackValue::Method { lookup, .. } = &site.item.value {
            mark(*lookup);
        }
    }
}
