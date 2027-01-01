//! Measure spellings, never infer public method reachability.
use super::{Entry, Evidence, Outcome, Roots, TestSite, project};
use crate::symbols::{
    callables::Reference,
    methods::{Method, Receiver, Visibility},
};
use serde::Serialize;
use std::collections::HashMap;
use xxhash_rust::xxh3::xxh3_64;

#[derive(Default, Serialize)]
pub struct Names {
    pub examined: usize,
    pub other_mentions: usize,
    pub uncertain: usize,
    pub locations: Vec<Location>,
    pub test_only_references: Vec<TestReferences>,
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

#[derive(Serialize)]
pub struct TestReferences {
    #[serde(flatten)]
    pub declaration: Location,
    pub references: Vec<TestSite>,
}

pub(super) struct Scope {
    pub alone: bool,
    pub production: bool,
}

#[derive(Default)]
pub(super) struct TestCalls(HashMap<(String, String), Vec<TestSite>>);

impl TestCalls {
    pub(super) fn collect(entries: &[Entry], roots: &Roots, names: &Names) -> Self {
        let mut calls = Self::default();
        if !names.withheld.is_empty() {
            return calls;
        }
        for entry in entries {
            let Outcome::Parsed(file) = &entry.outcome else {
                continue;
            };
            if entry.path.starts_with("tests") {
                let path = project::relative_path(&entry.path);
                if !roots.contains_key(&path) {
                    calls.observe(file, &path);
                    continue;
                }
            }
            // An application include may execute a test helper. An unanchored
            // path cannot be ruled out by looking at the test directory.
            if !file.includes.is_empty() {
                return Self::default();
            }
        }
        calls
    }

    fn observe(&mut self, file: &crate::parser::Parsed, path: &str) {
        if file.generated {
            return;
        }
        for call in &file.calls {
            // Only explicit new expressions and stable local constructions.
            // A parameter, property or unknown object is insufficient.
            let (Receiver::Named { name: class } | Receiver::Local { name: class }, Some(name)) =
                (&call.receiver, &call.name)
            else {
                continue;
            };
            if call.operator.is_scoped() {
                continue;
            }
            self.0
                .entry((class.to_ascii_lowercase(), name.to_ascii_lowercase()))
                .or_default()
                .push(TestSite {
                    path: path.into(),
                    line: call.line,
                    column: call.column,
                });
        }
    }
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
        scope: Scope,
        calls: &mut TestCalls,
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
            let location = || Location {
                class: class.into(),
                name: method.name.clone(),
                path: path.into(),
                line: method.line,
                column: method.column,
            };
            let clear = self.withheld.is_empty() && !method.is_static;
            match evidence.words.get(&key) {
                Some(count) if count.total > 1 => {
                    self.other_mentions += 1;
                    // Every spelling except the declaration must correspond to
                    // a call on this exact class. Saturated counts cannot prove it.
                    if clear
                        && scope.production
                        && count.outside_tests == 1
                        && count.total < u8::MAX
                        && let Some(mut references) = calls
                            .0
                            .remove(&(class.to_ascii_lowercase(), method.name.to_ascii_lowercase()))
                        && references.len() + 1 == usize::from(count.total)
                    {
                        references.sort_by(|a, b| {
                            (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column))
                        });
                        self.test_only_references.push(TestReferences {
                            declaration: location(),
                            references,
                        });
                    }
                }
                Some(count) if count.total == 1 && scope.alone && clear => {
                    self.locations.push(location());
                }
                _ => self.uncertain += 1,
            }
        }
    }
}
