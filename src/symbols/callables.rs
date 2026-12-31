//! References to callable declarations do not establish that their bodies run.
use super::{
    Resolution, Site, Symbol, TypeIndex,
    methods::{Call, Lookup, Receiver},
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use xxhash_rust::xxh3::xxh3_64;

#[derive(Serialize)]
pub struct Function {
    #[serde(skip)]
    pub hint: Option<FunctionReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function_review: Option<FunctionReview>,
    pub name: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FunctionReview {
    Referenced,
    Uncertain { reason: FunctionReason },
    NoReferenceFound,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FunctionReason {
    AutoloadFile,
    AutoloadInclude,
    AmbiguousDeclaration,
    Attribute,
    DrupalExample,
    DrupalHook,
    PossibleName,
}

// Keep plausible literal names across files without retaining arbitrary strings.
// A fingerprint collision only withholds a candidate.
#[derive(Default)]
pub struct FunctionHints(HashSet<u64>);

impl FunctionHints {
    pub fn record(&mut self, name: &str) {
        self.0.insert(xxh3_64(name.to_ascii_lowercase().as_bytes()));
    }

    fn contains(&self, lowercase_name: &str) -> bool {
        self.0.contains(&xxh3_64(lowercase_name.as_bytes()))
    }
}

#[derive(Serialize)]
pub struct FunctionName {
    pub name: String,
    #[serde(flatten)]
    pub resolution: Resolution,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reference {
    ScopedMethod(Call),
    InstanceMethod(Call),
    Function {
        names: Vec<FunctionName>,
        line: u32,
        column: u32,
    },
    Dynamic {
        line: u32,
        column: u32,
    },
}

impl Reference {
    pub fn location(&self) -> (u32, u32) {
        match self {
            Self::ScopedMethod(call) | Self::InstanceMethod(call) => (call.line, call.column),
            Self::Function { line, column, .. } | Self::Dynamic { line, column } => {
                (*line, *column)
            }
        }
    }
}

// These are review clues only. A factory can return another object,
// and a proxy can choose which methods to forward at runtime.
#[derive(Default)]
pub struct WrapperHints {
    pub constructs_reflector: bool,
    pub invokes_in_call: bool,
}

#[derive(Serialize)]
pub struct WrapperCall {
    pub wrapper: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub argument_class: Option<String>,
    pub name: String,
    pub line: u32,
    pub column: u32,
    #[serde(skip)]
    pub factory: Option<String>,
}

impl WrapperCall {
    pub fn plausible(&self, symbols: &[Symbol], types: &TypeIndex) -> bool {
        let Some([(index, super::Kind::Class)]) = types
            .get(&self.wrapper.to_ascii_lowercase())
            .map(Vec::as_slice)
        else {
            return false;
        };
        let class = &symbols[*index].declaration;
        if !class.wrapper.constructs_reflector || !class.wrapper.invokes_in_call {
            return false;
        }
        if let Some(factory) = &self.factory
            && !class.methods.iter().any(|m| {
                m.is_static
                    && m.has_body
                    && m.visibility == super::methods::Visibility::Public
                    && m.name.eq_ignore_ascii_case(factory)
            })
        {
            return false;
        }
        // A declared method can handle the call without dispatching to __call.
        let receiver = Receiver::Named {
            name: self.wrapper.clone(),
        };
        receiver.lookup(Some(&self.name), symbols, types) == Lookup::NotFound
    }
}

#[derive(Serialize)]
pub struct Reflection {
    pub class: String,
    pub name: Option<String>,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Copy, Serialize)]
pub struct TableEntry {
    pub line: u32,
    pub column: u32,
}

#[derive(Serialize)]
pub struct Callback {
    // A stored callback can move between scopes before it runs.
    #[serde(skip)]
    pub(crate) direct_array: bool,
    #[serde(skip)]
    pub(crate) missing_method: bool,
    #[serde(skip)]
    pub caller: Option<(u32, u32)>,
    #[serde(skip)]
    pub owner: Option<(u32, u32)>,
    pub builtin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace_candidate: Option<String>,
    pub form: Form,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table_entry: Option<TableEntry>,
    #[serde(skip)]
    pub bounded_table: bool,
    pub line: u32,
    pub column: u32,
    #[serde(flatten)]
    pub value: CallbackValue,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    String,
    Array,
    Expression,
    Unpack,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CallbackValue {
    Dynamic,
    Function(FunctionName),
    Method {
        receiver: Receiver,
        name: Option<String>,
        #[serde(flatten)]
        lookup: Lookup,
    },
}

type FunctionIndex = HashMap<String, Vec<usize>>;

impl FunctionName {
    fn resolve(&mut self, index: &FunctionIndex, functions: &mut [Site<Function>]) {
        self.resolution = match index
            .get(&self.name.to_ascii_lowercase())
            .map(Vec::as_slice)
        {
            None => Resolution::NotIndexed,
            Some([target]) => {
                functions[*target].item.function_review = Some(FunctionReview::Referenced);
                Resolution::Unique { target: *target }
            }
            Some(matches) => Resolution::Ambiguous {
                candidates: matches.len(),
            },
        };
    }
}

#[derive(Default)]
pub struct ProjectHints {
    pub functions: FunctionHints,
    pub bound_scopes: HashMap<String, super::private::Hints>,
}

#[derive(Default, Serialize)]
pub struct Evidence {
    #[serde(skip)]
    pub hints: ProjectHints,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<Site<Function>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub function_calls: Vec<Site<Reference>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub callable_references: Vec<Site<Reference>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub callback_arguments: Vec<Site<Callback>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reflected_methods: Vec<Site<Reflection>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub possible_wrapper_calls: Vec<Site<WrapperCall>>,
}

impl Evidence {
    pub(super) fn resolve_functions(&mut self, symbols: &mut [Symbol]) {
        if self.functions.is_empty()
            && self.function_calls.is_empty()
            && self.callable_references.is_empty()
            && self.callback_arguments.is_empty()
        {
            return;
        }
        let mut index = FunctionIndex::new();
        for (position, function) in self.functions.iter().enumerate() {
            index
                .entry(function.item.name.to_ascii_lowercase())
                .or_default()
                .push(position);
        }
        for site in self
            .function_calls
            .iter_mut()
            .chain(&mut self.callable_references)
        {
            if let Reference::Function { names, .. } = &mut site.item {
                // Conditional declarations can make either fallback path relevant.
                for name in names {
                    name.resolve(&index, &mut self.functions);
                }
            }
        }
        // A namespaced function can replace PHP's builtin with an unrelated API.
        // A project method_exists can take its second argument by reference.
        for symbol in symbols.iter_mut() {
            let hints = &mut symbol.declaration.hints;
            if hints
                .method_exists_fallback
                .take()
                .is_some_and(|name| index.contains_key(&name))
            {
                hints.possible_use(None);
            }
        }
        self.callback_arguments.retain(|site| {
            site.item
                .namespace_candidate
                .as_ref()
                .is_none_or(|name| !index.contains_key(&name.to_ascii_lowercase()))
        });
        for site in &mut self.callback_arguments {
            if let CallbackValue::Function(name) = &mut site.item.value {
                name.resolve(&index, &mut self.functions);
            }
        }
        self.review_functions(index);
    }

    pub(super) fn resolve_methods(&mut self, symbols: &[Symbol], types: &TypeIndex) {
        for site in self
            .function_calls
            .iter_mut()
            .chain(&mut self.callable_references)
        {
            if let Reference::ScopedMethod(call) | Reference::InstanceMethod(call) = &mut site.item
            {
                call.resolve(symbols, types);
            }
        }
        for site in &mut self.callback_arguments {
            match &mut site.item.value {
                CallbackValue::Function(_) | CallbackValue::Dynamic => {}
                CallbackValue::Method {
                    receiver,
                    name,
                    lookup,
                } => {
                    *lookup = receiver.lookup(name.as_deref(), symbols, types);
                    site.item.missing_method = site.item.direct_array
                        && lookup.missing_for_review(name.as_deref())
                        && receiver
                            .scope_without_magic(name.as_deref(), symbols, types, None)
                            .is_some();
                }
            }
        }
    }

    fn review_functions(&mut self, index: FunctionIndex) {
        let hints = std::mem::take(&mut self.hints.functions);
        for (name, positions) in index {
            let ambiguous = positions.len() > 1;
            for position in positions {
                let function = &mut self.functions[position].item;
                if function.function_review.is_some() {
                    continue;
                }
                let reason = if ambiguous {
                    Some(FunctionReason::AmbiguousDeclaration)
                } else if let Some(hint) = function.hint.take() {
                    Some(hint)
                } else if hints.contains(&name) {
                    Some(FunctionReason::PossibleName)
                } else {
                    None
                };
                function.function_review = Some(match reason {
                    Some(reason) => FunctionReview::Uncertain { reason },
                    None => FunctionReview::NoReferenceFound,
                });
            }
        }
    }
}
