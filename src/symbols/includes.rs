//! Include expressions are possible file dependencies, even inside a conditional.
//! Match against discovery only. Never open a path supplied by PHP.
use super::Site;
use crate::project::{Entry, Outcome, relative_path};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Copy)]
pub enum Context {
    File,
    Method((u32, u32)),
    Detached,
}

pub struct Include {
    pub context: Context,
    pub kind: &'static str,
    pub line: u32,
    pub column: u32,
    pub operand: Operand,
}

pub enum Operand {
    FromDirectory(String),
    Literal,
    Dynamic,
}

#[derive(Serialize)]
pub struct Link {
    #[serde(skip)]
    pub(super) context: Context,
    pub(crate) kind: &'static str,
    pub(crate) line: u32,
    pub(crate) column: u32,
    #[serde(flatten)]
    resolution: Resolution,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Resolution {
    Matched {
        target: String,
    },
    NotIndexed {
        #[serde(skip)]
        path: String,
    },
    Ignored,
    UnsupportedPath,
    Unanchored,
    Dynamic,
    Incomplete,
}

impl Link {
    pub(crate) fn unindexed_requirement(&self) -> Option<(&str, &str)> {
        let (Resolution::NotIndexed { path }, Context::File, "require" | "require_once") =
            (&self.resolution, self.context, self.kind)
        else {
            return None;
        };
        let (stem, extension) = path.rsplit('/').next()?.rsplit_once('.')?;
        extension
            .eq_ignore_ascii_case("php")
            .then_some((stem, path))
    }

    pub(crate) fn target(&self) -> Option<&str> {
        match &self.resolution {
            Resolution::Matched { target } => Some(target),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Snapshot<'a> {
    parsed: HashSet<&'a Path>,
    ignored: HashSet<&'a Path>,
    incomplete: bool,
}

impl Snapshot<'_> {
    fn resolve(&self, source: &Path, operand: &Operand) -> Resolution {
        if self.incomplete {
            return Resolution::Incomplete;
        }
        let suffix = match operand {
            Operand::Literal => return Resolution::Unanchored,
            Operand::Dynamic => return Resolution::Dynamic,
            Operand::FromDirectory(suffix) => suffix,
        };
        let Some(path) = target(source, suffix) else {
            return Resolution::UnsupportedPath;
        };
        if self.parsed.contains(Path::new(&path)) {
            Resolution::Matched { target: path }
        } else if Path::new(&path)
            .ancestors()
            .any(|p| self.ignored.contains(p))
        {
            Resolution::Ignored
        } else {
            Resolution::NotIndexed { path }
        }
    }
}

pub fn collect(entries: &[Entry]) -> Vec<Site<Link>> {
    let mut snapshot = Snapshot::default();
    let mut sources = Vec::new();
    for entry in entries {
        let path = entry.path.as_path();
        match &entry.outcome {
            Outcome::Parsed(file) => {
                snapshot.parsed.insert(path);
                if !file.includes.is_empty() {
                    sources.push((path, &file.includes));
                }
            }
            Outcome::Ignored(_) => {
                snapshot.ignored.insert(path);
            }
            Outcome::Failed(_) | Outcome::Diagnostic(_) => snapshot.incomplete = true,
        }
    }
    let mut links = Vec::new();
    for (path, sites) in sources {
        for site in sites {
            links.push(Site {
                path: relative_path(path),
                item: Link {
                    context: site.context,
                    kind: site.kind,
                    line: site.line,
                    column: site.column,
                    resolution: snapshot.resolve(path, &site.operand),
                },
            });
        }
    }
    links
}

pub(super) fn target(source: &Path, suffix: &str) -> Option<String> {
    // Bound the ancestor checks on generated paths. A lossy source name
    // could join two different files when tracing includes through the graph.
    if suffix.len() > 4096
        || source.to_str().is_none()
        || !suffix.starts_with('/')
        || suffix.contains(['\\', ':', '\0'])
        || matches!(suffix.rsplit('/').next(), Some("" | "." | ".."))
    {
        return None;
    }
    let mut path = source.parent()?.to_path_buf();
    let mut descended = false;
    for segment in suffix.split('/') {
        match segment {
            "" | "." => {}
            // Only ascend through known source parents. A new component
            // followed by .. might cross a symlink or a missing directory.
            ".." => {
                if descended || !path.pop() {
                    return None;
                }
            }
            name => {
                descended = true;
                path.push(name);
            }
        }
    }
    Some(relative_path(&path))
}

pub fn from_autoload<'a>(links: &'a [Site<Link>], roots: &HashSet<&'a str>) -> HashSet<&'a str> {
    if roots.is_empty() {
        return HashSet::new();
    }
    let mut outgoing = HashMap::<&str, Vec<&str>>::new();
    for link in links {
        if let Resolution::Matched { target } = &link.item.resolution {
            outgoing.entry(&link.path).or_default().push(target);
        }
    }
    let mut pending: Vec<_> = roots.iter().copied().collect();
    let mut included = HashSet::new();
    while let Some(path) = pending.pop() {
        for target in outgoing.remove(path).unwrap_or_default() {
            if !roots.contains(target) && included.insert(target) {
                pending.push(target);
            }
        }
    }
    included
}
