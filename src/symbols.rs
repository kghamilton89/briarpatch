//! Project-local type names. A unique declaration in the scan says nothing
//! about whether PHP will load its file or execute its declaration.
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
    pub kind: Kind,
    pub name: Option<String>,
    pub line: u32,
    pub column: u32,
    pub relations: Vec<Relation>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Extends,
    Implements,
    Uses,
}

#[derive(Serialize)]
pub struct Relation {
    pub kind: Link,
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

// Index every declaration before looking up edges, including declarations
// that occur later or inside conditional code. Never pick the first duplicate.
pub fn resolve(symbols: &mut [Symbol]) {
    let mut index: HashMap<String, Vec<(usize, Kind)>> = HashMap::new();
    for (position, symbol) in symbols.iter().enumerate() {
        let declaration = &symbol.declaration;
        if let Some(name) = &declaration.name {
            index
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push((position, declaration.kind));
        }
    }
    for symbol in symbols {
        let declaration = &mut symbol.declaration;
        for relation in &mut declaration.relations {
            let Some(name) = &relation.name else {
                relation.resolution = Resolution::Unresolved;
                continue;
            };
            let expected = match relation.kind {
                Link::Extends => declaration.kind,
                Link::Implements => Kind::Interface,
                Link::Uses => Kind::Trait,
            };
            relation.resolution = match index.get(&name.to_ascii_lowercase()).map(Vec::as_slice) {
                None => Resolution::NotIndexed,
                Some([(target, kind)]) if *kind == expected => {
                    Resolution::Unique { target: *target }
                }
                Some([_]) => Resolution::Incompatible,
                Some(matches) => Resolution::Ambiguous {
                    candidates: matches.len(),
                },
            };
        }
    }
}
