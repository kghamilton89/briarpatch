//! Root-package PSR-4 evidence for the symbol report. All lookups use the
//! discovery snapshot. A manifest can never cause another PHP file to be read.
use crate::project::{Entry, Outcome};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs, io,
    path::Path,
};

pub type Lookups = BTreeMap<String, Lookup>;

#[derive(Serialize)]
pub struct Lookup {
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
        // Parent components could cross a symlink. Preserve their position
        // in search order without attempting to follow them.
        if path.starts_with('/') || path.contains(':') || path.split('/').any(|p| p == "..") {
            return Ok(Self::Unsupported);
        }
        let mut dir = String::new();
        for part in path.split('/').filter(|p| !matches!(*p, "" | ".")) {
            dir.push_str(part);
            dir.push('/');
        }
        Ok(Self::Local(dir))
    }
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
            let prefix = &name[..split];
            let Some(dirs) = mappings.get(prefix) else {
                continue;
            };
            let suffix = name[split..].replace('\\', "/");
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

pub fn inspect(root: &Path, entries: &[Entry]) -> Result<Option<Lookups>, String> {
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
    let production = mappings(&manifest, "autoload")?;
    let dev = mappings(&manifest, "autoload-dev")?;
    if production.is_empty() && dev.is_empty() {
        return Ok(None);
    }
    let mut files = Files::default();
    let mut names = BTreeSet::new();
    for entry in entries {
        let path = entry.path.as_path();
        match &entry.outcome {
            Outcome::Parsed(file) => {
                files.parsed.insert(path);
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
            Outcome::Failed(_) | Outcome::Diagnostic(_) => return Ok(None),
        }
    }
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
    Ok(Some(lookups))
}
