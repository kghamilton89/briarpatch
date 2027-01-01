//! A requested service can be rebound. Keep the possible declaration
//! separate from ordinary dispatch, reachability and missing-method review.
use super::{Call, Candidate, Kind, Lookup, Search, Symbol, TypeIndex, Visibility};
use crate::symbols::{Site, callables::Function};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Clone, Serialize)]
pub struct ContainerRequest {
    helper: &'static str,
    requested: String,
    #[serde(skip)]
    local: Option<String>,
    #[serde(flatten)]
    candidate: Option<Candidate>,
}

impl ContainerRequest {
    pub(crate) fn new(helper: &'static str, local: Option<String>, requested: String) -> Self {
        Self {
            helper,
            local,
            requested,
            candidate: None,
        }
    }

    pub(super) fn unlinked(value: &Option<Box<Self>>) -> bool {
        value
            .as_ref()
            .is_none_or(|request| request.candidate.is_none())
    }
}

pub fn link_container_calls(
    calls: &mut [Site<Call>],
    symbols: &[Symbol],
    types: &TypeIndex,
    functions: &[Site<Function>],
) {
    let helpers: HashSet<_> = functions
        .iter()
        .map(|f| &f.item.name)
        .filter(|name| {
            name.rsplit('\\').next().is_some_and(|short| {
                short.eq_ignore_ascii_case("app") || short.eq_ignore_ascii_case("resolve")
            })
        })
        .map(|name| name.to_ascii_lowercase())
        .collect();
    // Laravel's global resolve helper also delegates to app.
    if helpers.contains("app") {
        return;
    }
    for site in calls {
        let call = &mut site.item;
        let (Some(request), Some(name)) = (&mut call.container_candidate, &call.name) else {
            continue;
        };
        if helpers.contains(request.helper)
            || request
                .local
                .as_ref()
                .is_some_and(|local| helpers.contains(local))
        {
            continue;
        }
        let Some([(class, Kind::Class)]) = types
            .get(&request.requested.to_ascii_lowercase())
            .map(Vec::as_slice)
        else {
            continue;
        };
        let Lookup::Candidate(candidate) = Search::new(symbols).find(*class, name) else {
            continue;
        };
        let method = &symbols[candidate.target].declaration.methods[candidate.method];
        if !method.is_static
            && candidate.visibility_override.unwrap_or(method.visibility) == Visibility::Public
        {
            request.candidate = Some(candidate);
        }
    }
}
