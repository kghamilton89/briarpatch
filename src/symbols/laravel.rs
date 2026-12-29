//! A Laravel registration is a possible file edge, never a new entry point.
use super::{
    ClassUse, Link, Relation, Resolution, Site, Symbol, includes,
    methods::{Call, Operator, Receiver},
};
use crate::project::{Entry, Outcome, relative_path};
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

pub struct Registration {
    pub line: u32,
    pub column: u32,
    pub source: Source,
}

pub enum Source {
    BasePath { local: Option<String>, path: String },
    WithRouting { kind: &'static str, suffix: String },
}

#[derive(Serialize)]
pub struct Route {
    pub(super) line: u32,
    pub(super) column: u32,
    pub(super) target: String,
    kind: &'static str,
}

impl Registration {
    fn resolve(&self, file: &Path, helpers: &HashSet<String>) -> Option<Route> {
        let (kind, target) = match &self.source {
            Source::BasePath { local, path } => {
                if helpers.contains("base_path")
                    || local.as_ref().is_some_and(|key| helpers.contains(key))
                {
                    return None;
                }
                ("base_path", path.clone())
            }
            Source::WithRouting { kind, suffix } => {
                if file != Path::new("bootstrap/app.php") {
                    return None;
                }
                (*kind, includes::target(file, suffix)?)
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
            kind,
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
    configs: HashSet<String>,
    bootstrap_providers: bool,
}

const BOOTSTRAP: &str = "bootstrap/app.php";
const APPLICATION: &str = r"Illuminate\Foundation\Application";
const CONFIG: &str = "config/app.php";
pub(super) const PROVIDERS: &str = "bootstrap/providers.php";

impl Evidence {
    // Only configure() opts into the bootstrap list. A traditional
    // constructor can still load the providers key from app configuration.
    pub(super) fn builder(&self, site: &Site<Call>) -> bool {
        (self.bootstrap_providers || !self.configs.is_empty())
            && site.path == BOOTSTRAP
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
