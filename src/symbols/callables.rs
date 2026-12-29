//! References to callable declarations do not establish that their bodies run.
use super::{
    Resolution, Site, Symbol, TypeIndex,
    methods::{Call, Lookup, Receiver},
};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
pub struct Function {
    pub name: String,
    pub line: u32,
    pub column: u32,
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

#[derive(Serialize)]
pub struct Reflection {
    pub class: String,
    pub name: Option<String>,
    pub line: u32,
    pub column: u32,
}

#[derive(Serialize)]
pub struct Callback {
    #[serde(skip)]
    pub caller: Option<(u32, u32)>,
    #[serde(skip)]
    pub owner: Option<(u32, u32)>,
    pub builtin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace_candidate: Option<String>,
    pub form: Form,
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
    fn resolve(&mut self, index: &FunctionIndex) {
        self.resolution = match index
            .get(&self.name.to_ascii_lowercase())
            .map(Vec::as_slice)
        {
            None => Resolution::NotIndexed,
            Some([target]) => Resolution::Unique { target: *target },
            Some(matches) => Resolution::Ambiguous {
                candidates: matches.len(),
            },
        };
    }
}

#[derive(Default, Serialize)]
pub struct Evidence {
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
}

impl Evidence {
    pub(super) fn resolve(&mut self, symbols: &[Symbol], types: &TypeIndex) {
        if self.function_calls.is_empty()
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
            match &mut site.item {
                Reference::ScopedMethod(call) | Reference::InstanceMethod(call) => {
                    call.lookup = call.resolve(symbols, types);
                }
                Reference::Function { names, .. } => {
                    for name in names {
                        name.resolve(&index);
                    }
                }
                Reference::Dynamic { .. } => {}
            }
        }
        // A namespaced function can replace PHP's builtin with an unrelated API.
        self.callback_arguments.retain(|site| {
            site.item
                .namespace_candidate
                .as_ref()
                .is_none_or(|name| !index.contains_key(&name.to_ascii_lowercase()))
        });
        for site in &mut self.callback_arguments {
            match &mut site.item.value {
                CallbackValue::Dynamic => {}
                CallbackValue::Function(name) => name.resolve(&index),
                CallbackValue::Method {
                    receiver,
                    name,
                    lookup,
                } => {
                    *lookup = receiver.lookup(name.as_deref(), symbols, types);
                }
            }
        }
    }
}
