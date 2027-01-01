//! Root-package Composer evidence for the symbol report. All lookups use the
//! project discovery snapshot. Optional dependency review is isolated in vendor.
mod autoload;
pub(crate) mod vendor;

use crate::project::{Entry, Outcome};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs, io,
    path::Path,
};

#[derive(Default, Serialize)]
pub struct Evidence {
    #[serde(skip)]
    pub requires_laravel: bool,
    #[serde(skip)]
    pub requires_filament: bool,
    #[serde(skip)]
    pub project_psr4: bool,
    #[serde(skip)]
    production_psr0: bool,
    #[serde(skip)]
    pub is_drupal: bool,
    #[serde(skip)]
    pub app_namespace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    psr4: Option<Lookups>,
    #[serde(skip_serializing_if = "Option::is_none")]
    autoload: Option<autoload::Report>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    composer_bin: Vec<autoload::Source>,
}

impl Evidence {
    pub fn production_matches(&self, name: &str, file: &str) -> bool {
        matches!(self.psr4.as_ref().and_then(|map| map.get(name)),
            Some(Lookup { production: Selection::Matched { path, .. }, .. }) if path == file)
    }
}

// Laravel derives the application namespace from the production mapping
// for app/. Multiple candidates would make the result order-dependent.
fn app_namespace(mappings: &Mappings) -> Option<String> {
    let mut candidates = mappings.iter().filter(|(_, dirs)| {
        dirs.iter()
            .any(|d| matches!(d, Directory::Local(path) if path == "app/"))
    });
    let (prefix, _) = candidates.next()?;
    (!prefix.is_empty() && candidates.next().is_none()).then(|| prefix.clone())
}

type Lookups = BTreeMap<String, Lookup>;

#[derive(Serialize)]
struct Lookup {
    production: Selection,
    #[serde(skip_serializing_if = "Option::is_none")]
    development: Option<Selection>,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Selection {
    Unmapped,
    NotFound,
    UnsupportedPath { prefix: String },
    Ignored { prefix: String, path: String },
    Mismatch { prefix: String, path: String },
    Matched { prefix: String, path: String },
}

type Mappings = HashMap<String, Vec<Directory>>;

enum Directory {
    Local(String),
    Unsupported,
}

impl Directory {
    fn parse(value: &Value) -> Result<Self, String> {
        let path = value
            .as_str()
            .ok_or("expected a directory string")?
            .replace('\\', "/");
        if path.contains('\0') {
            return Err("invalid directory".into());
        }
        Ok(match local_path(&path) {
            Some(dir) if !dir.is_empty() => Self::Local(format!("{dir}/")),
            Some(dir) => Self::Local(dir),
            None => Self::Unsupported,
        })
    }
}

// Parent components could cross a symlink. Never follow them or emit a
// machine-specific absolute path in the report.
fn local_path(path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains(':') || path.split('/').any(|p| p == "..") {
        return None;
    }
    Some(
        path.split('/')
            .filter(|p| !matches!(*p, "" | "."))
            .collect::<Vec<_>>()
            .join("/"),
    )
}

fn mappings(root: &Value, section: &str) -> Result<Mappings, String> {
    let mut mappings = Mappings::new();
    let Some(autoload) = root.get(section) else {
        return Ok(mappings);
    };
    let autoload = autoload
        .as_object()
        .ok_or_else(|| format!("expected an object for {section}"))?;
    let Some(map) = autoload.get("psr-4") else {
        return Ok(mappings);
    };
    let map = map
        .as_object()
        .ok_or_else(|| format!("expected an object for {section}.psr-4"))?;
    for (name, value) in map {
        let prefix = name.trim_start_matches('\\');
        if !prefix.is_empty() && !prefix.ends_with('\\') {
            return Err(format!(
                "{section}.psr-4 prefix {name:?} must end with a backslash"
            ));
        }
        let paths = match value {
            Value::Array(values) => values.as_slice(),
            one => std::slice::from_ref(one),
        };
        let dirs = paths
            .iter()
            .map(Directory::parse)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("{section}.psr-4 prefix {name:?}: {error}"))?;
        if mappings.insert(prefix.to_owned(), dirs).is_some() {
            return Err(format!("conflicting prefixes in {section}.psr-4"));
        }
    }
    Ok(mappings)
}

#[derive(Default)]
struct Files<'a> {
    parsed: HashSet<&'a Path>,
    ignored: HashSet<&'a Path>,
    declarations: HashSet<(&'a Path, &'a str)>,
}

impl Files<'_> {
    fn select(&self, name: &str, mappings: &Mappings) -> Selection {
        let mut missing = Selection::Unmapped;
        let prefixes = name.rmatch_indices('\\').map(|(i, _)| i + 1).chain([0]);
        for split in prefixes {
            let Some(prefix) = crate::parser::original_utf8(&name[..split]) else {
                continue;
            };
            let prefix = prefix.as_ref();
            let Some(dirs) = mappings.get(prefix) else {
                continue;
            };
            let Some(suffix) = crate::parser::original_utf8(&name[split..]) else {
                return Selection::UnsupportedPath {
                    prefix: prefix.into(),
                };
            };
            let suffix = suffix.replace('\\', "/");
            for dir in dirs {
                let Directory::Local(dir) = dir else {
                    return Selection::UnsupportedPath {
                        prefix: prefix.into(),
                    };
                };
                let path = format!("{dir}{suffix}.php");
                let candidate = Path::new(&path);
                if candidate.ancestors().any(|p| self.ignored.contains(p)) {
                    return Selection::Ignored {
                        prefix: prefix.into(),
                        path,
                    };
                }
                // The first existing file wins, even when it declares
                // something else. Never skip it to find a nicer answer.
                if self.parsed.contains(candidate) {
                    let prefix = prefix.to_owned();
                    return if self.declarations.contains(&(candidate, name)) {
                        Selection::Matched { prefix, path }
                    } else {
                        Selection::Mismatch { prefix, path }
                    };
                }
                missing = Selection::NotFound;
            }
        }
        missing
    }
}

pub fn manifest(root: &Path) -> Result<Option<Value>, String> {
    let path = root.join("composer.json");
    match fs::symlink_metadata(&path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.to_string()),
        Ok(meta) if !meta.is_file() => return Err("expected a regular manifest file".into()),
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(|err| err.to_string())?;
    let manifest: Value = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
    if !manifest.is_object() {
        return Err("expected a Composer manifest object".into());
    }
    Ok(Some(manifest))
}

pub fn inspect(manifest: Option<Value>, entries: &[Entry]) -> Result<Evidence, String> {
    let Some(manifest) = manifest else {
        return Ok(Evidence::default());
    };
    let production = mappings(&manifest, "autoload")?;
    let dev = mappings(&manifest, "autoload-dev")?;
    let rules = autoload::Rules::parse(&manifest, "autoload")?;
    let dev_rules = autoload::Rules::parse(&manifest, "autoload-dev")?;
    let requires = |package: &str| {
        manifest["require"][package]
            .as_str()
            .is_some_and(|version| !version.trim().is_empty())
    };
    let requires_laravel = requires("laravel/framework");
    let is_drupal = matches!(
        manifest["type"].as_str(),
        Some("drupal-core" | "drupal-module" | "drupal-theme" | "drupal-profile")
    ) || requires("drupal/core")
        || requires("drupal/core-recommended");
    let has_psr4 = !production.is_empty() || !dev.is_empty();
    let bins = binaries(&manifest)?;
    if !has_psr4 && rules.is_empty() && dev_rules.is_empty() && bins.is_empty() {
        return Ok(Evidence {
            requires_laravel,
            is_drupal,
            ..Evidence::default()
        });
    }
    let mut files = Files::default();
    let mut names = BTreeSet::new();
    for entry in entries {
        let path = entry.path.as_path();
        match &entry.outcome {
            Outcome::Parsed(file) => {
                files.parsed.insert(path);
                names.extend(
                    file.class_references
                        .iter()
                        .filter_map(|r| r.name.as_deref()),
                );
                for ty in &file.types {
                    if let Some(name) = ty.name.as_deref() {
                        files.declarations.insert((path, name));
                        names.insert(name);
                    }
                    names.extend(ty.relations.iter().filter_map(|r| r.name.as_deref()));
                }
            }
            Outcome::Ignored(_) => {
                files.ignored.insert(path);
            }
            Outcome::Failed(_) | Outcome::Diagnostic(_) => return Ok(Evidence::default()),
        }
    }
    Ok(Evidence {
        requires_laravel,
        is_drupal,
        requires_filament: requires("filament/filament"),
        production_psr0: manifest["autoload"].get("psr-0").is_some(),
        project_psr4: manifest["type"] == "project" && !production.is_empty(),
        app_namespace: app_namespace(&production),
        psr4: has_psr4.then(|| lookups(&files, names, production, dev)),
        autoload: rules.report(dev_rules, &files, entries),
        composer_bin: bins
            .into_iter()
            .map(|path| autoload::include(path, &files))
            .collect(),
    })
}

fn binaries(manifest: &Value) -> Result<Vec<&str>, String> {
    let paths = match manifest.get("bin") {
        None => return Ok(Vec::new()),
        Some(Value::Array(paths)) => paths.as_slice(),
        Some(path) => std::slice::from_ref(path),
    };
    paths
        .iter()
        .map(|value| {
            value
                .as_str()
                .filter(|s| !s.contains('\0'))
                .ok_or_else(|| "expected a path or array of paths for bin".into())
        })
        .collect()
}

fn lookups(files: &Files, names: BTreeSet<&str>, production: Mappings, dev: Mappings) -> Lookups {
    let mut lookups = Lookups::new();
    for name in names {
        lookups.insert(
            name.to_owned(),
            Lookup {
                production: files.select(name, &production),
                development: None,
            },
        );
    }
    if !dev.is_empty() {
        let mut combined = production;
        for (prefix, dirs) in dev {
            combined.entry(prefix).or_default().extend(dirs);
        }
        for (name, lookup) in &mut lookups {
            lookup.development = Some(files.select(name, &combined));
        }
    }
    lookups
}
