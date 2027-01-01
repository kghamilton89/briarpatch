//! Project-local type names. A unique declaration in the scan says nothing
//! about whether PHP will load its file or execute its declaration.
pub mod callables;
pub mod classes;
pub mod drupal;
pub mod files;
pub mod includes;
pub mod laravel;
pub mod methods;
pub mod private;

use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Class,
    Interface,
    Trait,
    Enum,
}

#[derive(Serialize)]
pub struct Declaration {
    #[serde(skip)]
    pub hints: private::Hints,
    #[serde(skip)]
    pub wrapper: callables::WrapperHints,
    #[serde(skip)]
    pub config_path: laravel::ConfigPath,
    #[serde(skip)]
    pub is_abstract: bool,
    #[serde(skip)]
    pub(crate) is_final: bool,
    #[serde(skip)]
    pub(crate) is_backed_enum: bool,
    #[serde(skip)]
    pub(crate) constructed: bool,
    #[serde(skip)]
    pub(crate) has_subclass: bool,
    #[serde(skip)]
    pub has_policy_attribute: bool,
    #[serde(skip)]
    pub command_load: Option<(u32, u32)>,
    pub kind: Kind,
    pub name: Option<String>,
    pub line: u32,
    pub column: u32,
    pub relations: Vec<Relation<Link>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<methods::Method>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub trait_adaptations: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub adaptations: Vec<methods::Adaptation>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Extends,
    Implements,
    Uses,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassUse {
    New,
    Instanceof,
    StaticCall,
    StaticCallable,
    StaticProperty,
    ClassName,
    ClassConstant,
    TypeHint,
    Attribute,
    Catch,
}

#[derive(Serialize)]
pub struct Relation<K> {
    pub kind: K,
    pub name: Option<String>,
    pub line: u32,
    pub column: u32,
    #[serde(flatten)]
    pub resolution: Resolution,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Resolution {
    Incomplete,
    Unresolved,
    NotIndexed,
    Ambiguous { candidates: usize },
    Incompatible,
    Unique { target: usize },
}

#[derive(Serialize)]
pub struct Symbol {
    pub path: String,
    #[serde(flatten)]
    pub declaration: Declaration,
}

#[derive(Serialize)]
pub struct Site<T> {
    pub path: String,
    #[serde(flatten)]
    pub item: T,
}

pub(crate) type TypeIndex = HashMap<String, Vec<(usize, Kind)>>;

fn lookup(index: &TypeIndex, name: Option<&str>, expected: Option<Kind>) -> Resolution {
    let Some(name) = name else {
        return Resolution::Unresolved;
    };
    match index.get(&name.to_ascii_lowercase()).map(Vec::as_slice) {
        None => Resolution::NotIndexed,
        Some([(target, kind)]) if expected.is_none_or(|required| *kind == required) => {
            Resolution::Unique { target: *target }
        }
        Some([_]) => Resolution::Incompatible,
        Some(matches) => Resolution::Ambiguous {
            candidates: matches.len(),
        },
    }
}

// Index every declaration before looking up edges, including declarations
// that occur later or inside conditional code. Never pick the first duplicate.
pub fn resolve(
    symbols: &mut [Symbol],
    references: &mut [Site<Relation<ClassUse>>],
    calls: &mut [Site<methods::Call>],
    callables: &mut callables::Evidence,
    includes: &[Site<includes::Link>],
) -> TypeIndex {
    let mut index = TypeIndex::new();
    for (position, symbol) in symbols.iter().enumerate() {
        let declaration = &symbol.declaration;
        if let Some(name) = &declaration.name {
            index
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push((position, declaration.kind));
        }
    }
    let mut parents = Vec::new();
    for symbol in symbols.iter_mut() {
        let declaration = &mut symbol.declaration;
        for relation in &mut declaration.relations {
            let expected = match relation.kind {
                Link::Extends => declaration.kind,
                Link::Implements => Kind::Interface,
                Link::Uses => Kind::Trait,
            };
            relation.resolution = lookup(&index, relation.name.as_deref(), Some(expected));
            if let (Kind::Class, Link::Extends, Resolution::Unique { target }) =
                (declaration.kind, &relation.kind, &relation.resolution)
            {
                parents.push(*target);
            }
        }
    }
    for parent in parents {
        symbols[parent].declaration.has_subclass = true;
    }
    for site in references {
        let reference = &mut site.item;
        let expected = match reference.kind {
            ClassUse::New | ClassUse::Attribute => Some(Kind::Class),
            _ => None,
        };
        reference.resolution = lookup(&index, reference.name.as_deref(), expected);
        if matches!(reference.kind, ClassUse::New)
            && let Resolution::Unique { target } = reference.resolution
        {
            symbols[target].declaration.constructed = true;
        }
    }
    callables.resolve_functions(symbols);
    resolve_methods(symbols, &index, calls, callables);
    private::review(symbols, &index, calls, callables, includes);
    index
}

// Dependency review repeats only method lookup. Keep the receiver index,
// private reachability and all reported call sites local to the project.
pub fn resolve_methods(
    symbols: &[Symbol],
    index: &TypeIndex,
    calls: &mut [Site<methods::Call>],
    callables: &mut callables::Evidence,
) {
    for site in calls {
        site.item.resolve(symbols, index);
    }
    callables.resolve_methods(symbols, index);
}
