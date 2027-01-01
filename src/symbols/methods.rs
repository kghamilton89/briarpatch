//! Declaration lookup for scoped and instance calls. A candidate does not prove that the
//! caller can invoke it, that a call succeeds or that the file is loaded.
mod container;
pub use container::{ContainerRequest, link_container_calls};
mod parents;
mod traits;
pub use parents::UnindexedParent;
pub use traits::{Adaptation, Rule};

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_review: Option<super::private::Review>,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    Protected,
    Private,
}

#[derive(Serialize)]
pub enum Operator {
    Scoped,
    DynamicScoped,
    #[serde(rename = "->")]
    Instance,
    #[serde(rename = "?->")]
    Nullsafe,
}

impl Operator {
    pub fn is_scoped(&self) -> bool {
        matches!(self, Self::Scoped | Self::DynamicScoped)
    }
}

// Evidence about the one required callable parameter of a private method.
// Only used after resolving the call against the full project.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CallbackInput {
    Unknown,
    Literal,
    Forwarded,
}

// Even an explicit Class::method() can dispatch to __call when the
// current object is an instance of Class. An include can inherit $this.
pub(crate) enum ThisContext {
    Unknown,
    Absent,
    Instance(Box<str>),
}

#[derive(Serialize)]
pub struct Call {
    /// Explicit positional and named arguments, when both counts are known.
    #[serde(skip)]
    pub(crate) arguments: Option<(u32, u32)>,
    #[serde(skip_serializing_if = "ContainerRequest::unlinked")]
    pub(crate) container_candidate: Option<Box<ContainerRequest>>,
    #[serde(skip)]
    pub(crate) this_context: ThisContext,
    #[serde(skip)]
    pub(crate) direct_method: bool,
    #[serde(skip)]
    pub(crate) missing_on: Option<usize>,
    #[serde(skip)]
    pub(crate) callback_input: CallbackInput,
    #[serde(skip)]
    pub file_scope: bool,
    #[serde(skip)]
    pub caller: Option<(u32, u32)>,
    #[serde(skip_serializing_if = "Operator::is_scoped")]
    pub operator: Operator,
    pub receiver: Receiver,
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub possible_names: Option<Box<[String]>>,
    pub line: u32,
    pub column: u32,
    #[serde(flatten)]
    pub lookup: Lookup,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Receiver {
    Named { name: String },
    Parameter { name: String },
    Local { name: String },
    Property { name: String },
    StaticInstance { name: String, property: String },
    Current { scope: Option<String> },
    This { scope: Option<String> },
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
    UnresolvedRelation {
        // Keep the edge where lookup stopped, even through multiple ancestors.
        #[serde(skip)]
        parent: Option<UnindexedParent>,
    },
    TraitAdaptation,
    NoBody,
    PrivateParent,
    LimitReached,
    NotFound,
    Candidate(Candidate),
}

#[derive(Clone, Copy, PartialEq, Serialize)]
pub struct Candidate {
    pub(super) target: usize,
    pub(super) method: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    visibility_override: Option<Visibility>,
}

impl Lookup {
    // Built-ins have no source index. Preserve unresolved_relation in the
    // symbol report even when we can rule out a method for advisory review.
    pub(super) fn missing_for_review(self, name: Option<&str>) -> bool {
        let Some(name) = name else { return false };
        match self {
            Self::NotFound => true,
            Self::UnresolvedRelation {
                parent: Some(parent),
            } => parent.rules_out(name),
            _ => false,
        }
    }
}

impl Call {
    pub(crate) fn candidate_location<'a>(
        &self,
        symbols: &'a [Symbol],
    ) -> Option<(&'a str, u32, u32)> {
        let Lookup::Candidate(candidate) = self.lookup else {
            return None;
        };
        let symbol = &symbols[candidate.target];
        let method = &symbol.declaration.methods[candidate.method];
        Some((&symbol.path, method.line, method.column))
    }

    pub(super) fn resolve(&mut self, symbols: &[Symbol], index: &TypeIndex) {
        let name = self.name.as_deref();
        self.lookup = self.receiver.lookup(name, symbols, index);
        self.missing_on = if !self.direct_method || !self.lookup.missing_for_review(name) {
            None
        } else {
            match (&self.receiver, &self.operator) {
                (Receiver::Local { name: scope }, Operator::Instance | Operator::Nullsafe) => {
                    type_without_magic(scope, name, symbols, index, &ThisContext::Unknown).filter(
                        |&target| {
                            let class = &symbols[target].declaration;
                            class.kind == Kind::Class && !class.is_abstract
                        },
                    )
                }
                (Receiver::Named { name: scope }, Operator::Scoped) => {
                    type_without_magic(scope, name, symbols, index, &self.this_context)
                }
                (Receiver::Current { .. } | Receiver::Parent { .. }, Operator::Scoped)
                | (Receiver::This { .. }, Operator::Instance | Operator::Nullsafe) => self
                    .receiver
                    .scope_without_magic(name, symbols, index, self.caller),
                _ => None,
            }
        };
    }
}

impl Receiver {
    pub(super) fn scope_without_magic(
        &self,
        method: Option<&str>,
        symbols: &[Symbol],
        index: &TypeIndex,
        direct_caller: Option<(u32, u32)>,
    ) -> Option<usize> {
        let scope = match self {
            Self::Current { scope: Some(name) }
            | Self::Parent { scope: Some(name) }
            | Self::This { scope: Some(name) }
            | Self::StaticInstance { name, .. } => name,
            _ => return None,
        };
        let target = type_without_magic(scope, method, symbols, index, &ThisContext::Unknown)?;
        let class = &symbols[target].declaration;
        // A base class may rely on hooks provided only by its consumers.
        if matches!(
            self,
            Receiver::This { .. } | Receiver::StaticInstance { .. }
        ) && (class.has_subclass || !(class.is_final || class.constructed))
        {
            return None;
        }
        // In a static method, self:: and parent:: have fixed scopes. A
        // subclass cannot supply the missing method, even on an abstract base.
        if class.is_abstract
            && !(matches!(self, Receiver::Current { .. } | Receiver::Parent { .. })
                && class.methods.iter().any(|method| {
                    method.is_static && direct_caller == Some((method.line, method.column))
                }))
        {
            return None;
        }
        if matches!(self, Self::Parent { .. }) {
            parent_index(symbols, target).ok()
        } else {
            Some(target)
        }
    }

    pub(super) fn lookup(
        &self,
        name: Option<&str>,
        symbols: &[Symbol],
        index: &TypeIndex,
    ) -> Lookup {
        let Some(name) = name else {
            return Lookup::Dynamic;
        };
        let scope = match self {
            Receiver::Named { name }
            | Receiver::Local { name }
            | Receiver::Parameter { name }
            | Receiver::Property { name }
            | Receiver::StaticInstance { name, .. } => name,
            Receiver::Current { scope } | Receiver::This { scope } | Receiver::Parent { scope } => {
                let Some(scope) = scope else {
                    return Lookup::UnknownScope;
                };
                scope
            }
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
        let mut search = Search::new(symbols);
        if matches!(self, Receiver::Parent { .. }) {
            search.parent(*target, name)
        } else {
            search.find(*target, name)
        }
    }
}

// Check both hooks from the calling class for parent:: and from the
// named class for explicit calls. Each lookup has its own visit budget.
fn type_without_magic(
    scope: &str,
    method: Option<&str>,
    symbols: &[Symbol],
    index: &TypeIndex,
    context: &ThisContext,
) -> Option<usize> {
    let method = method?;
    let [(target, Kind::Class | Kind::Enum)] = index.get(&scope.to_ascii_lowercase())?.as_slice()
    else {
        return None;
    };
    // PHP supplies these methods without a source declaration.
    let ty = &symbols[*target].declaration;
    if (ty.kind == Kind::Enum && method.eq_ignore_ascii_case("cases"))
        || (ty.is_backed_enum
            && (method.eq_ignore_ascii_case("from") || method.eq_ignore_ascii_case("tryFrom")))
    {
        return None;
    }
    if !Search::new(symbols)
        .find(*target, "__callStatic")
        .missing_for_review(Some("__callStatic"))
    {
        return None;
    }
    let instance = Search::new(symbols).find(*target, "__call");
    if instance.missing_for_review(Some("__call")) {
        return Some(*target);
    }
    if !matches!(instance, Lookup::Candidate(_)) {
        return None;
    }
    match context {
        ThisContext::Unknown => None,
        ThisContext::Absent => Some(*target),
        ThisContext::Instance(owner) => {
            let [(caller, Kind::Class | Kind::Enum)] = index.get(owner.as_ref())?.as_slice() else {
                return None;
            };
            // A method on a base can run on a child. In either direction
            // an incomplete parent chain leaves the binding uncertain.
            (excludes_ancestor(symbols, *caller, *target)
                && excludes_ancestor(symbols, *target, *caller))
            .then_some(*target)
        }
    }
}

fn excludes_ancestor(symbols: &[Symbol], mut child: usize, ancestor: usize) -> bool {
    for _ in 0..VISIT_LIMIT {
        if child == ancestor {
            return false;
        }
        match parent_index(symbols, child) {
            Ok(parent) => child = parent,
            Err(Lookup::NotFound) => return true,
            // A native parent cannot itself inherit a project class.
            Err(Lookup::UnresolvedRelation {
                parent: Some(parent),
            }) => {
                return !matches!(parent, UnindexedParent::Project(_));
            }
            Err(_) => return false,
        }
    }
    false
}

const VISIT_LIMIT: usize = 128;

// Bound total visits per call, including diamonds, cycles and deep hierarchies.
// Never materialise a copy of every ancestor's methods for every descendant.
struct Search<'a> {
    symbols: &'a [Symbol],
    remaining: usize,
}

impl<'a> Search<'a> {
    fn new(symbols: &'a [Symbol]) -> Self {
        Self {
            symbols,
            remaining: VISIT_LIMIT,
        }
    }

    fn find(&mut self, target: usize, name: &str) -> Lookup {
        if self.remaining == 0 {
            return Lookup::LimitReached;
        }
        self.remaining -= 1;
        let ty = &self.symbols[target].declaration;
        let mut local = ty
            .methods
            .iter()
            .enumerate()
            .filter(|(_, method)| method.name.eq_ignore_ascii_case(name));
        if let Some((method, declaration)) = local.next() {
            if local.next().is_some() {
                return Lookup::Ambiguous;
            }
            return if declaration.has_body {
                Lookup::Candidate(Candidate {
                    target,
                    method,
                    visibility_override: None,
                })
            } else {
                Lookup::NoBody
            };
        }
        match self.imported(ty, name) {
            Ok(Some(candidate)) => Lookup::Candidate(candidate),
            Ok(None) => self.parent(target, name),
            Err(uncertain) => uncertain,
        }
    }

    fn parent(&mut self, child: usize, name: &str) -> Lookup {
        let target = match parent_index(self.symbols, child) {
            Ok(target) => target,
            Err(reason) => return reason,
        };
        let result = self.find(target, name);
        if let Lookup::Candidate(candidate) = result {
            let method = &self.symbols[candidate.target].declaration.methods[candidate.method];
            if candidate.visibility_override.unwrap_or(method.visibility) == Visibility::Private {
                return Lookup::PrivateParent;
            }
        }
        result
    }
}

fn parent_index(symbols: &[Symbol], child: usize) -> Result<usize, Lookup> {
    let ty = &symbols[child].declaration;
    let Some(parent) = ty
        .relations
        .iter()
        .find(|r| matches!(r.kind, Link::Extends))
    else {
        return Err(Lookup::NotFound);
    };
    let Resolution::Unique { target } = parent.resolution else {
        return Err(Lookup::UnresolvedRelation {
            parent: match (&parent.resolution, parent.name.as_deref()) {
                (Resolution::NotIndexed, Some(name)) => {
                    Some(UnindexedParent::classify(child, name))
                }
                _ => None,
            },
        });
    };
    Ok(target)
}
