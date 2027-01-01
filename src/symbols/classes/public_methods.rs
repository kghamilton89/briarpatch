//! Measure spellings, never infer public method reachability.
use super::Evidence;
use crate::symbols::{
    callables::Reference,
    methods::{Method, Visibility},
};
use serde::Serialize;
use xxhash_rust::xxh3::xxh3_64;

#[derive(Default, Serialize)]
pub struct Names {
    pub examined: usize,
    pub other_mentions: usize,
    pub uncertain: usize,
    pub locations: Vec<Location>,
    pub withheld: Vec<&'static str>,
}

#[derive(Serialize)]
pub struct Location {
    pub class: String,
    pub name: String,
    pub path: String,
    pub line: u32,
    pub column: u32,
}

pub(super) fn indirect(file: &crate::parser::Parsed) -> bool {
    !file.callbacks.is_empty()
        || !file.wrapper_calls.is_empty()
        || !file.reflections.is_empty()
        || file.references.iter().any(|r| match r {
            Reference::Dynamic { .. } => true,
            Reference::InstanceMethod(c) | Reference::ScopedMethod(c) => c.name.is_none(),
            Reference::Function { .. } => false,
        })
}

impl Names {
    pub(super) fn new(evidence: &Evidence, class_blocked: bool) -> Self {
        let mut names = Self::default();
        if class_blocked {
            names.withheld.push("class candidates withheld");
        }
        if evidence.computed_callback
            || [
                "get_class_methods",
                "reflectionobject",
                "__call",
                "__callstatic",
                "fromcallable",
            ]
            .iter()
            .any(|word| evidence.words.contains_key(&xxh3_64(word.as_bytes())))
        {
            names.withheld.push("possible indirect method dispatch");
        }
        names
    }

    pub(super) fn record(
        &mut self,
        evidence: &Evidence,
        methods: &[Method],
        class: &str,
        path: &str,
        direct: bool,
    ) {
        for method in methods {
            if method.visibility != Visibility::Public
                || !method.has_body
                || method.name.starts_with("__")
                || !method.name.is_ascii()
            {
                continue;
            }
            self.examined += 1;
            let key = xxh3_64(method.name.to_ascii_lowercase().as_bytes());
            match evidence.words.get(&key).map(|w| w.total) {
                Some(2..) => self.other_mentions += 1,
                Some(1) if direct && self.withheld.is_empty() && !method.is_static => {
                    self.locations.push(Location {
                        class: class.into(),
                        name: method.name.clone(),
                        path: path.into(),
                        line: method.line,
                        column: method.column,
                    });
                }
                _ => self.uncertain += 1,
            }
        }
    }
}
