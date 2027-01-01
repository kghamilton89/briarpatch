//! Root classmap candidates and ordered eager includes. Both are independent
//! of PSR-4 evidence and neither establishes runtime reachability.
use super::{Files, local_path};
use crate::parser::Parsed;
use crate::project::{Entry, Outcome};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

#[derive(Serialize)]
pub(super) struct Report {
    production: View,
    #[serde(skip_serializing_if = "Option::is_none")]
    development: Option<View>,
}

impl super::Evidence {
    pub fn development_only_class(&self, name: &str, file: &str) -> bool {
        // Eager files and binaries are checked separately as project roots.
        !self.production_psr0
            && matches!(self.psr4.as_ref().and_then(|map| map.get(name)),
            Some(super::Lookup {
                production: super::Selection::Unmapped,
                development: Some(super::Selection::Matched { path, .. }),
            }) if path == file)
            && !self.autoload.as_ref().is_some_and(|report| {
                report.production.classmap.contains_key(name)
                    || report
                        .production
                        .sources
                        .iter()
                        .any(|source| !matches!(source.status, Status::Matched | Status::NotFound))
            })
    }

    pub fn binaries(&self) -> impl Iterator<Item = &str> {
        self.composer_bin.iter().filter_map(Source::matched)
    }

    pub fn eager_files(&self, development: bool) -> HashSet<&str> {
        let Some(report) = &self.autoload else {
            return HashSet::new();
        };
        // The development view includes all production files.
        let view = match &report.development {
            Some(dev) if development => dev,
            _ => &report.production,
        };
        view.files.iter().filter_map(Source::matched).collect()
    }
}

#[derive(Serialize)]
struct View {
    sources: Vec<Source>,
    classmap: BTreeMap<String, BTreeSet<String>>,
    files: Vec<Source>,
}

#[derive(Serialize)]
pub(super) struct Source {
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    status: Status,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Matched,
    Partial,
    Ignored,
    NotFound,
    UnsupportedPath,
    UnsupportedExclusion,
}

#[derive(Default)]
pub(super) struct Rules<'a> {
    classmap: Vec<&'a str>,
    files: Vec<&'a str>,
    exclude: Vec<&'a str>,
}

impl<'a> Rules<'a> {
    pub(super) fn parse(manifest: &'a Value, section: &str) -> Result<Self, String> {
        let paths = |key: &str| {
            let Some(list) = manifest[section].get(key) else {
                return Ok(Vec::new());
            };
            let invalid = || format!("expected an array of paths for {section}.{key}");
            list.as_array()
                .ok_or_else(invalid)?
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .filter(|s| !s.contains('\0'))
                        .ok_or_else(invalid)
                })
                .collect::<Result<Vec<_>, String>>()
        };
        Ok(Self {
            classmap: paths("classmap")?,
            files: paths("files")?,
            exclude: paths("exclude-from-classmap")?,
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.classmap.is_empty() && self.files.is_empty()
    }

    pub(super) fn report(mut self, dev: Self, files: &Files, entries: &[Entry]) -> Option<Report> {
        if self.is_empty() && dev.is_empty() {
            return None;
        }
        let production = self.view(files, entries);
        let development = (!dev.is_empty()
            || (!self.classmap.is_empty() && !dev.exclude.is_empty()))
        .then(|| {
            self.classmap.extend(dev.classmap);
            self.files.extend(dev.files);
            self.exclude.extend(dev.exclude);
            self.view(files, entries)
        });
        Some(Report {
            production,
            development,
        })
    }

    fn view(&self, snapshot: &Files, entries: &[Entry]) -> View {
        // Composer keys each root include by its original manifest spelling.
        let mut seen = HashSet::new();
        let files = self
            .files
            .iter()
            .filter(|path| seen.insert(**path))
            .map(|path| include(path, snapshot))
            .collect();
        let candidates = if self.classmap.is_empty() {
            Some(Vec::new())
        } else {
            candidates(entries, &self.exclude)
        };
        let mut classmap = BTreeMap::new();
        let sources = self
            .classmap
            .iter()
            .map(|raw| {
                let path = source_path(raw);
                let status = match (&path, &candidates) {
                    (None, _) => Status::UnsupportedPath,
                    (Some(p), _) if p.contains(['?', '[', ']']) => Status::UnsupportedPath,
                    (_, None) => Status::UnsupportedExclusion,
                    (Some(p), Some(paths)) => collect(p, paths, &mut classmap),
                };
                Source { path, status }
            })
            .collect();
        View {
            sources,
            classmap,
            files,
        }
    }
}

// A trailing slash requires a directory, even if a file has the same name.
fn source_path(raw: &str) -> Option<String> {
    let raw = raw.replace('\\', "/");
    let mut path = local_path(&raw)?;
    if !path.is_empty() && (raw.ends_with('/') || raw.ends_with("/.")) {
        path.push('/');
    }
    Some(path)
}

impl Source {
    fn matched(&self) -> Option<&str> {
        self.path
            .as_deref()
            .filter(|_| matches!(self.status, Status::Matched))
    }
}

pub(super) fn include(raw: &str, snapshot: &Files) -> Source {
    let path = source_path(raw);
    let status = match path.as_deref().filter(|s| !s.ends_with('/')).map(Path::new) {
        None => Status::UnsupportedPath,
        Some(p) if p.ancestors().any(|a| snapshot.ignored.contains(a)) => Status::Ignored,
        Some(p) if snapshot.parsed.contains(p) => Status::Matched,
        Some(p)
            if p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("php")) =>
        {
            Status::NotFound
        }
        Some(_) => Status::UnsupportedPath,
    };
    Source { path, status }
}

// Filter the snapshot once per mode, including when many sources overlap.
// A skipped directory may conceal files, so retain it alongside parsed PHP.
struct Candidate<'a> {
    path: String,
    file: Option<&'a Parsed>,
}

fn candidates<'a>(entries: &'a [Entry], exclude: &[&str]) -> Option<Vec<Candidate<'a>>> {
    let exclusions = exclude
        .iter()
        .map(|s| local_path(s.replace('\\', "/").trim_start_matches('/')))
        .collect::<Option<Vec<_>>>()?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .path
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        if exclusions.iter().any(|p| matches_path(p, &path, true)) {
            continue;
        }
        let file = match &entry.outcome {
            Outcome::Parsed(file) if path.ends_with(".php") => Some(file.as_ref()),
            Outcome::Ignored(_) => None,
            _ => continue,
        };
        paths.push(Candidate { path, file });
    }
    Some(paths)
}

fn collect(
    pattern: &str,
    paths: &[Candidate],
    map: &mut BTreeMap<String, BTreeSet<String>>,
) -> Status {
    let mut matched = false;
    let mut ignored = false;
    for Candidate { path, file } in paths {
        if !matches_source(pattern, path, file.is_none()) {
            continue;
        }
        let Some(file) = file else {
            ignored = true;
            continue;
        };
        matched = true;
        for name in file.types.iter().filter_map(|ty| ty.name.as_ref()) {
            map.entry(name.clone()).or_default().insert(path.clone());
        }
    }
    match (matched, ignored) {
        (true, false) => Status::Matched,
        (true, true) => Status::Partial,
        (false, true) => Status::Ignored,
        (false, false) => Status::NotFound,
    }
}

// Source globs expand directories, never individual files. A skipped
// directory may conceal the remaining components of the source pattern.
fn matches_source(pattern: &str, path: &str, ignored: bool) -> bool {
    let mut parts = path.split('/').peekable();
    if !pattern.is_empty() {
        for component in pattern.split_terminator('/') {
            let Some(part) = parts.next() else {
                return ignored;
            };
            if part.starts_with('.') && !component.starts_with('.') {
                return false;
            }
            if !matches_path(component, part, false) {
                return false;
            }
        }
    }
    if parts.peek().is_none() {
        return ignored || (!pattern.ends_with('/') && !pattern.contains('*'));
    }
    // Finder skips hidden descendants of a directory, but explicitly
    // naming a hidden file or directory as a source is allowed.
    !parts.any(|part| part.starts_with('.'))
}

// Match a file or one of its parent directories. Track reachable byte
// offsets instead of backtracking through multiple wildcards.
fn matches_path(pattern: &str, path: &str, exclusion: bool) -> bool {
    if !pattern.contains('*') {
        return path == pattern
            || (exclusion
                && path
                    .strip_prefix(pattern)
                    .is_some_and(|s| s.starts_with('/')));
    }
    let bytes = path.as_bytes();
    let mut reachable = vec![false; bytes.len() + 1];
    reachable[0] = true;
    let mut chars = pattern.bytes().peekable();
    while let Some(c) = chars.next() {
        if c == b'*' {
            let recursive = exclusion && chars.next_if_eq(&b'*').is_some();
            // Composer exclusions require at least one character. A source
            // glob can also consume zero characters within a path component.
            let accepts = |byte| recursive || byte != b'/';
            if exclusion {
                for i in (0..bytes.len()).rev() {
                    reachable[i + 1] = reachable[i] && accepts(bytes[i]);
                }
                reachable[0] = false;
            }
            for (i, &byte) in bytes.iter().enumerate() {
                reachable[i + 1] |= reachable[i] && accepts(byte);
            }
        } else {
            for i in (0..bytes.len()).rev() {
                reachable[i + 1] = reachable[i] && bytes[i] == c;
            }
            reachable[0] = false;
        }
    }
    reachable[bytes.len()] || (exclusion && path.match_indices('/').any(|(i, _)| reachable[i]))
}
