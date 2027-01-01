//! Optional Composer 2 evidence for method review. Only read an exact,
//! unambiguous PSR-4 match for a missing parent or trait. Never load PHP.
use super::{Directory, mappings};
use crate::{
    parser::{Analysis, Parser, original_utf8},
    symbols::{Kind, Link, Relation, Resolution, Symbol, TypeIndex, callables::ProjectHints},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn directory(manifest: Option<&Value>) -> Result<String, String> {
    let Some(value) = manifest.and_then(|m| m["config"].get("vendor-dir")) else {
        return Ok("vendor".into());
    };
    match Directory::parse(value) {
        Ok(Directory::Local(path)) if !path.is_empty() => Ok(path.trim_end_matches('/').into()),
        _ => Err("expected a project-relative directory for config.vendor-dir".into()),
    }
}

// Match components against directory entries, even on case-insensitive
// filesystems. Manifest strings never supply a path to open directly.
#[derive(Default)]
struct Snapshot {
    dirs: HashMap<PathBuf, HashMap<OsString, fs::FileType>>,
}

impl Snapshot {
    fn directory(&mut self, path: &Path) -> std::io::Result<&HashMap<OsString, fs::FileType>> {
        match self.dirs.entry(path.to_owned()) {
            Entry::Occupied(e) => Ok(e.into_mut()),
            Entry::Vacant(e) => {
                let mut entries = HashMap::new();
                for item in fs::read_dir(path)? {
                    let item = item?;
                    entries.insert(item.file_name(), item.file_type()?);
                }
                Ok(e.insert(entries))
            }
        }
    }

    fn file(&mut self, root: &Path, relative: &str) -> Result<Option<PathBuf>, String> {
        let mut path = root.to_owned();
        let mut parts = relative.split('/').peekable();
        while let Some(part) = parts.next() {
            if matches!(part, "" | "." | ".." | ".git" | "node_modules")
                || part.contains(['\\', ':', '\0'])
            {
                return Ok(None);
            }
            let entries = self
                .directory(&path)
                .map_err(|err| format!("{relative}: {err}"))?;
            let Some((actual, kind)) = entries.get_key_value(OsStr::new(part)) else {
                return Ok(None);
            };
            let valid = if parts.peek().is_some() {
                kind.is_dir()
            } else {
                kind.is_file()
            };
            if !valid {
                return Ok(None);
            }
            path.push(actual);
        }
        Ok(Some(path))
    }
}

type Prefixes = HashMap<String, Option<String>>;

fn prefixes(path: &Path, vendor: &str) -> Result<Prefixes, String> {
    let bytes = fs::read(path).map_err(|err| err.to_string())?;
    let installed: Value = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
    let packages = installed["packages"]
        .as_array()
        .ok_or("expected Composer 2 packages")?;
    let mut prefixes = Prefixes::new();
    for package in packages {
        let name = package["name"].as_str().ok_or("expected a package name")?;
        let ordinary = name.split('/').count() == 2
            && package["install-path"].as_str() == Some(&format!("../{name}"));
        for (prefix, dirs) in mappings(package, "autoload")? {
            // A shared prefix, multiple directories or a custom install
            // location leaves no unique conventional package to inspect.
            let dir = match dirs.as_slice() {
                [Directory::Local(dir)] if ordinary => Some(format!("{vendor}/{name}/{dir}")),
                _ => None,
            };
            prefixes
                .entry(prefix)
                .and_modify(|p| *p = None)
                .or_insert(dir);
        }
    }
    Ok(prefixes)
}

fn candidate(name: &str, prefixes: &Prefixes) -> Option<String> {
    let name = original_utf8(name)?;
    for (i, _) in name.rmatch_indices('\\') {
        let (prefix, suffix) = name.split_at(i + 1);
        if let Some(dir) = prefixes.get(prefix) {
            return Some(format!(
                "{}{}.php",
                dir.as_ref()?,
                suffix.replace('\\', "/")
            ));
        }
    }
    None
}

// An unresolved edge on a project declaration is NotIndexed. A newly
// parsed dependency has not been through the project index yet.
fn required(edge: &Relation<Link>, owner: Kind) -> Option<Kind> {
    if !matches!(
        edge.resolution,
        Resolution::NotIndexed | Resolution::Incomplete
    ) {
        return None;
    }
    match edge.kind {
        Link::Extends if owner == Kind::Class => Some(Kind::Class),
        Link::Uses => Some(Kind::Trait),
        _ => None,
    }
}

pub(crate) fn link(
    root: &Path,
    vendor: &str,
    symbols: &mut Vec<Symbol>,
    project: &TypeIndex,
) -> Result<usize, String> {
    let mut snapshot = Snapshot::default();
    let metadata = format!("{vendor}/composer/installed.json");
    let installed = snapshot
        .file(root, &metadata)?
        .ok_or_else(|| format!("expected a regular Composer 2 {metadata}"))?;
    let prefixes = prefixes(&installed, vendor).map_err(|err| format!("{metadata}: {err}"))?;
    let mut hints = ProjectHints::default();
    let mut parser = Parser::new(Analysis::Symbols(&mut hints, None));
    let mut seen = HashSet::new();
    let start = symbols.len();

    // Each batch only discovers the next layer. Deduplicate misses as well
    // as hits so cycles terminate without recursion or repeated file reads.
    let mut first = 0;
    while first < symbols.len() {
        let next = symbols.len();
        let mut additions = Vec::new();
        for symbol in &symbols[first..] {
            let ty = &symbol.declaration;
            for edge in &ty.relations {
                let Some(name) = edge.name.as_deref() else {
                    continue;
                };
                if required(edge, ty.kind).is_none()
                    || !seen.insert(name.to_owned())
                    || project.contains_key(&name.to_ascii_lowercase())
                {
                    continue;
                }
                if let Some(parent) = load(root, name, &prefixes, &mut snapshot, &mut parser)? {
                    additions.push(parent);
                }
            }
        }
        symbols.extend(additions);
        first = next;
    }
    link_selected(symbols, start);
    Ok(symbols.len() - start)
}

fn link_selected(symbols: &mut [Symbol], start: usize) {
    // PHP names are case-insensitive, but a PSR-4 path must match exactly.
    // Withhold both spellings when distinct files declare the same type.
    let mut loaded = HashMap::new();
    for (target, symbol) in symbols.iter().enumerate().skip(start) {
        let ty = &symbol.declaration;
        if let Some(name) = &ty.name {
            loaded
                .entry(name.to_ascii_lowercase())
                .and_modify(|candidate| *candidate = None)
                .or_insert(Some((name.clone(), ty.kind, target)));
        }
    }
    for symbol in symbols {
        let ty = &mut symbol.declaration;
        for edge in &mut ty.relations {
            let (Some(expected), Some(name)) = (required(edge, ty.kind), &edge.name) else {
                continue;
            };
            edge.resolution = match loaded.get(&name.to_ascii_lowercase()) {
                Some(Some((exact, kind, target))) if *kind == expected && exact == name => {
                    Resolution::Unique { target: *target }
                }
                _ => Resolution::NotIndexed,
            };
        }
    }
}

fn load(
    root: &Path,
    name: &str,
    prefixes: &Prefixes,
    snapshot: &mut Snapshot,
    parser: &mut Parser<'_>,
) -> Result<Option<Symbol>, String> {
    let Some(path) = candidate(name, prefixes) else {
        return Ok(None);
    };
    let Some(file) = snapshot.file(root, &path)? else {
        return Ok(None);
    };
    let bytes = fs::read(file).map_err(|err| format!("{path}: {err}"))?;
    let parsed = parser
        .parse(&bytes)
        .map_err(|err| format!("{path}: {}", err.message))?;
    let mut matches = parsed.types.into_iter().filter(|ty| {
        ty.name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    });
    let Some(declaration) = matches.next() else {
        return Ok(None);
    };
    if declaration.name.as_deref() != Some(name) || matches.next().is_some() {
        return Ok(None);
    }
    Ok(Some(Symbol { path, declaration }))
}
