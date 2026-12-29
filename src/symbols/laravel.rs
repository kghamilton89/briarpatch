//! A Laravel registration is a possible file edge, never a new entry point.
use super::{Site, includes};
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

pub fn collect(entries: &[Entry]) -> Vec<Site<Route>> {
    let mut parsed = HashSet::new();
    let mut helpers = HashSet::new();
    let mut registrations = Vec::new();
    for entry in entries {
        let Outcome::Parsed(file) = &entry.outcome else {
            continue;
        };
        parsed.insert(entry.path.as_path());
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
    let mut routes = Vec::new();
    for (file, site) in registrations {
        if let Some(route) = site.resolve(file, &helpers)
            && parsed.contains(Path::new(&route.target))
        {
            routes.push(Site {
                path: relative_path(file),
                item: route,
            });
        }
    }
    routes
}
