//! Laravel registrations provide possible file and method references.
mod commands;
mod policies;
pub use policies::PolicyOverride;

use super::{
    ClassUse, Kind, Link, Relation, Resolution, Site, Symbol, TypeIndex, includes,
    methods::{Call, Lookup, Operator, Receiver},
};
use crate::project::{Entry, Outcome, relative_path};
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

pub struct Registration {
    pub line: u32,
    pub column: u32,
    pub kind: &'static str,
    pub source: Source,
}

pub enum Source {
    BasePath { local: Option<String>, path: String },
    WithRouting { suffix: String },
}

#[derive(Serialize)]
pub struct Route {
    pub(super) line: u32,
    pub(super) column: u32,
    pub(super) target: String,
    kind: &'static str,
}

#[derive(Serialize)]
pub struct Action {
    pub line: u32,
    pub column: u32,
    pub receiver: Receiver,
    pub name: Option<String>,
    #[serde(flatten)]
    pub lookup: Lookup,
    #[serde(skip)]
    pub(crate) review: Option<ActionReview>,
}

pub(crate) enum ActionReview {
    Missing,
    Unresolved,
}

impl Action {
    fn review_reason(&self, symbols: &[Symbol], types: &TypeIndex) -> Option<ActionReview> {
        let reason = match self.lookup {
            Lookup::NotFound => ActionReview::Missing,
            Lookup::UnresolvedRelation { .. } => ActionReview::Unresolved,
            _ => return None,
        };
        let Receiver::Named { name } = &self.receiver else {
            return None;
        };
        let [(target, Kind::Class)] = types.get(&name.to_ascii_lowercase())?.as_slice() else {
            return None;
        };
        if symbols[*target].declaration.is_abstract {
            return None;
        }
        // A controller can dispatch an action without declaring that method.
        // Partial lookup can only support a request to verify the route.
        for hook in ["__call", "__callStatic", "callAction"] {
            match self.receiver.lookup(Some(hook), symbols, types) {
                Lookup::NotFound => {}
                Lookup::UnresolvedRelation { .. } if matches!(reason, ActionReview::Unresolved) => {
                }
                _ => return None,
            }
        }
        Some(reason)
    }
}

impl Registration {
    fn resolve(&self, file: &Path, helpers: &HashSet<String>) -> Option<Route> {
        let target = match &self.source {
            Source::BasePath { local, path } => {
                if helpers.contains("base_path")
                    || local.as_ref().is_some_and(|key| helpers.contains(key))
                {
                    return None;
                }
                path.clone()
            }
            Source::WithRouting { suffix } => {
                if file != Path::new("bootstrap/app.php") {
                    return None;
                }
                includes::target(file, suffix)?
            }
        };
        if !target.starts_with("routes/")
            || !target.ends_with(".php")
            || target.len() > 4096
            || target.contains(['\\', ':', '\0'])
            || target
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
        {
            return None;
        }
        Some(Route {
            line: self.line,
            column: self.column,
            target,
            kind: self.kind,
        })
    }
}

#[derive(Default)]
pub enum ConfigPath {
    #[default]
    Standard,
    Custom(String),
    Unknown,
}

pub enum ProviderList {
    Bootstrap,
    Config,
}

#[derive(Default)]
pub struct Evidence {
    pub routes: Vec<Site<Route>>,
    pub actions: Vec<Site<Action>>,
    pub(super) commands: Vec<Site<commands::Command>>,
    pub(super) policies: Vec<policies::Pair>,
    pub(super) policy_overrides: Vec<Site<PolicyOverride>>,
    configs: HashSet<String>,
    bootstrap_providers: bool,
}

const BOOTSTRAP: &str = "bootstrap/app.php";
const APPLICATION: &str = r"Illuminate\Foundation\Application";
const CONFIG: &str = "config/app.php";
pub(super) const PROVIDERS: &str = "bootstrap/providers.php";

impl Evidence {
    pub fn resolve_actions(&mut self, symbols: &[Symbol], types: &TypeIndex, review: bool) {
        for site in &mut self.actions {
            let action = &mut site.item;
            action.lookup = action
                .receiver
                .lookup(action.name.as_deref(), symbols, types);
            if review {
                action.review = action.review_reason(symbols, types);
            }
        }
    }

    // Only configure() opts into the bootstrap list. A traditional
    // constructor can still load the providers key from app configuration.
    pub(super) fn builder(site: &Site<Call>) -> bool {
        site.path == BOOTSTRAP
            && matches!(site.item.operator, Operator::Scoped)
            && matches!(&site.item.receiver, Receiver::Named { name } if name.eq_ignore_ascii_case(APPLICATION))
            && site
                .item
                .name
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("configure"))
    }

    pub(super) fn config_for_new(
        &self,
        site: &Site<Relation<ClassUse>>,
        symbols: &[Symbol],
    ) -> Option<&str> {
        if self.configs.is_empty()
            || site.path != BOOTSTRAP
            || !matches!(site.item.kind, ClassUse::New)
        {
            return None;
        }
        let name = site.item.name.as_deref()?;
        if name.eq_ignore_ascii_case(APPLICATION) {
            return self.default_config();
        }
        let Resolution::Unique { target } = site.item.resolution else {
            return None;
        };
        let class = &symbols[target].declaration;
        if !class.relations.iter().any(|r| {
            matches!(r.kind, Link::Extends)
                && r.name
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(APPLICATION))
        }) {
            return None;
        }
        match &class.config_path {
            ConfigPath::Standard => self.default_config(),
            ConfigPath::Custom(path) => self.configs.get(path).map(String::as_str),
            ConfigPath::Unknown => None,
        }
    }

    pub(super) fn default_config(&self) -> Option<&str> {
        self.configs.get(CONFIG).map(String::as_str)
    }

    pub(super) fn has_bootstrap_providers(&self) -> bool {
        self.bootstrap_providers
    }
}

pub fn collect(entries: &[Entry]) -> Evidence {
    let mut evidence = Evidence::default();
    let mut parsed = HashSet::new();
    let mut helpers = HashSet::new();
    let mut registrations = Vec::new();
    for entry in entries {
        let Outcome::Parsed(file) = &entry.outcome else {
            continue;
        };
        parsed.insert(entry.path.as_path());
        for item in &file.policy_overrides {
            evidence.policy_overrides.push(Site {
                path: relative_path(&entry.path),
                item: item.clone(),
            });
        }
        match file.provider_list {
            Some(ProviderList::Bootstrap) if entry.path == Path::new(PROVIDERS) => {
                evidence.bootstrap_providers = true;
            }
            Some(ProviderList::Config) if entry.path.ends_with("app.php") => {
                evidence.configs.insert(relative_path(&entry.path));
            }
            _ => {}
        }
        for function in &file.functions {
            if function
                .name
                .rsplit('\\')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case("base_path"))
            {
                helpers.insert(function.name.to_ascii_lowercase());
            }
        }
        for site in &file.routes {
            registrations.push((entry.path.as_path(), site));
        }
    }
    for (file, site) in registrations {
        if let Some(route) = site.resolve(file, &helpers)
            && parsed.contains(Path::new(&route.target))
        {
            evidence.routes.push(Site {
                path: relative_path(file),
                item: route,
            });
        }
    }
    evidence
}
