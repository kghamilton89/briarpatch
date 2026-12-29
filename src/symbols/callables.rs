//! First-class callable creation records a reference, even if the resulting
//! closure is never invoked. Keep the two possible function names separate.
use super::{Resolution, Site, Symbol, TypeIndex, methods::Call};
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

pub(super) fn resolve(
    references: &mut [Site<Reference>],
    functions: &[Site<Function>],
    symbols: &[Symbol],
    types: &TypeIndex,
) {
    if references.is_empty() {
        return;
    }
    let mut index: HashMap<String, Vec<usize>> = HashMap::new();
    for (position, function) in functions.iter().enumerate() {
        index
            .entry(function.item.name.to_ascii_lowercase())
            .or_default()
            .push(position);
    }
    for site in references {
        match &mut site.item {
            Reference::ScopedMethod(call) | Reference::InstanceMethod(call) => {
                call.lookup = call.resolve(symbols, types);
            }
            Reference::Function { names, .. } => {
                for name in names {
                    name.resolution = match index
                        .get(&name.name.to_ascii_lowercase())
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
            Reference::Dynamic { .. } => {}
        }
    }
}
