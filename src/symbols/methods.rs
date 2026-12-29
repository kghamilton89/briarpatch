//! Declaration lookup for :: calls. A candidate does not prove that the
//! caller can invoke it, that a call succeeds or that the file is loaded.
use super::{Kind, Link, Resolution, Symbol, TypeIndex};
use serde::Serialize;

#[derive(Serialize)]
pub struct Method {
    pub name: String,
    pub line: u32,
    pub column: u32,
    pub visibility: Visibility,
    pub is_static: bool,
    pub has_body: bool,
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    Protected,
    Private,
}

#[derive(Serialize)]
pub struct CallSite {
    pub path: String,
    #[serde(flatten)]
    pub call: Call,
}

#[derive(Serialize)]
pub struct Call {
    pub receiver: Receiver,
    pub name: Option<String>,
    pub line: u32,
    pub column: u32,
    #[serde(flatten)]
    pub lookup: Lookup,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Receiver {
    Named { name: String },
    Current { scope: Option<String> },
    Parent { scope: Option<String> },
    LateStatic,
    Dynamic,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Lookup {
    Incomplete,
    Dynamic,
    UnknownScope,
    NotIndexed,
    Ambiguous,
    UnresolvedRelation,
    TraitAdaptation,
    NoBody,
    PrivateParent,
    LimitReached,
    NotFound,
    Candidate { target: usize, method: usize },
}

impl Call {
    pub(super) fn resolve(&self, symbols: &[Symbol], index: &TypeIndex) -> Lookup {
        let Some(name) = &self.name else {
            return Lookup::Dynamic;
        };
        let scope = match &self.receiver {
            Receiver::Named { name } => name,
            Receiver::Current { scope: Some(scope) } | Receiver::Parent { scope: Some(scope) } => {
                scope
            }
            Receiver::Current { .. } | Receiver::Parent { .. } => return Lookup::UnknownScope,
            Receiver::LateStatic | Receiver::Dynamic => return Lookup::Dynamic,
        };
        let Some(matches) = index.get(&scope.to_ascii_lowercase()) else {
            return Lookup::NotIndexed;
        };
        let [(target, kind)] = matches.as_slice() else {
            return Lookup::Ambiguous;
        };
        if !matches!(kind, Kind::Class | Kind::Enum) {
            return Lookup::UnknownScope;
        }
        let mut search = Search {
            symbols,
            name,
            remaining: 128,
        };
        if matches!(self.receiver, Receiver::Parent { .. }) {
            search.parent(*target)
        } else {
            search.find(*target)
        }
    }
}

// Bound total visits per call, including diamonds, cycles and deep hierarchies.
// Never materialise a copy of every ancestor's methods for every descendant.
struct Search<'a> {
    symbols: &'a [Symbol],
    name: &'a str,
    remaining: usize,
}

impl Search<'_> {
    fn find(&mut self, target: usize) -> Lookup {
        if self.remaining == 0 {
            return Lookup::LimitReached;
        }
        self.remaining -= 1;
        let ty = &self.symbols[target].declaration;
        let mut local = ty
            .methods
            .iter()
            .enumerate()
            .filter(|(_, method)| method.name.eq_ignore_ascii_case(self.name));
        if let Some((method, declaration)) = local.next() {
            if local.next().is_some() {
                return Lookup::Ambiguous;
            }
            return if declaration.has_body {
                Lookup::Candidate { target, method }
            } else {
                Lookup::NoBody
            };
        }
        if ty.trait_adaptations {
            return Lookup::TraitAdaptation;
        }
        let mut selected = Lookup::NotFound;
        for link in &ty.relations {
            if !matches!(link.kind, Link::Uses) {
                continue;
            }
            let Resolution::Unique { target } = link.resolution else {
                return Lookup::UnresolvedRelation;
            };
            match self.find(target) {
                Lookup::NotFound => {}
                found @ Lookup::Candidate { .. } => {
                    if selected != Lookup::NotFound && selected != found {
                        return Lookup::Ambiguous;
                    }
                    selected = found;
                }
                uncertain => return uncertain,
            }
        }
        if selected == Lookup::NotFound {
            self.parent(target)
        } else {
            selected
        }
    }

    fn parent(&mut self, child: usize) -> Lookup {
        let ty = &self.symbols[child].declaration;
        let Some(parent) = ty
            .relations
            .iter()
            .find(|r| matches!(r.kind, Link::Extends))
        else {
            return Lookup::NotFound;
        };
        let Resolution::Unique { target } = parent.resolution else {
            return Lookup::UnresolvedRelation;
        };
        let result = self.find(target);
        if let Lookup::Candidate { target, method } = result
            && self.symbols[target].declaration.methods[method].visibility == Visibility::Private
        {
            return Lookup::PrivateParent;
        }
        result
    }
}
