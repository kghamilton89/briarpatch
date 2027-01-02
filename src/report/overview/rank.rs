use super::{Config, Detail, Finding, Options, Report, ReviewJson, Violation};
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

#[derive(Serialize)]
pub(super) struct SharedBlock<'a> {
    #[serde(flatten)]
    pub block: &'a Violation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_copy: Option<usize>,
}

// Evidence stays in source order. A mixed duplicate group may point at
// a more useful copy for display without moving the original evidence.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Group<'a> {
    Findings {
        findings: Vec<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        shared_block: Option<SharedBlock<'a>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cognitive_priority: Option<Priority>,
        #[serde(skip_serializing_if = "Option::is_none")]
        loop_guard: Option<&'a crate::engine::LoopGuard>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cognitive_hotspot: Option<&'a crate::engine::Hotspot>,
        #[serde(skip_serializing_if = "Option::is_none")]
        enclosing_symbol: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        related_duplication: Option<super::related::Link>,
        #[serde(skip_serializing_if = "Option::is_none")]
        parameter_usage: Option<Box<super::usage::Usage<'a>>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        primary_copy: Option<usize>,
        #[serde(skip_serializing_if = "Source::is_project")]
        source: Source,
    },
    Review {
        review: usize,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Source {
    Project,
    RouteRegistration,
    Migration,
    Test,
    Generated,
    Composer,
}

impl Source {
    fn is_project(&self) -> bool {
        *self == Self::Project
    }

    fn level(self) -> u8 {
        match self {
            Self::Project => 1,
            Self::Test | Self::RouteRegistration | Self::Migration => 2,
            Self::Generated | Self::Composer => 3,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Project => "",
            Self::Test => " · tests/fixtures",
            Self::Migration => " · migration",
            Self::RouteRegistration => " · route registration",
            Self::Generated => " · generated",
            Self::Composer => " · Composer",
        }
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Priority {
    High,
    Review,
    Critical,
}

impl Priority {
    fn for_finding(f: &Violation, config: &Config) -> Option<Self> {
        let bands = &config.cognitive_priority;
        if f.rule != "cognitive-complexity" {
            None
        } else if f.score >= u64::from(bands.critical) {
            Some(Self::Critical)
        } else if f.score >= u64::from(bands.review) {
            Some(Self::Review)
        } else if f.score >= u64::from(bands.high) {
            Some(Self::High)
        } else {
            None
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::High => " · high",
            Self::Review => " · review for refactoring",
            Self::Critical => " · critical",
        }
    }
}

struct Sources<'a> {
    test_files: HashSet<&'a str>,
    generated: &'a HashSet<String>,
    composer: HashSet<&'a str>,
}

impl<'a> Sources<'a> {
    fn new(report: &'a Report) -> Self {
        let mut composer = HashSet::new();
        let mut test_files = HashSet::new();
        for symbol in report.symbols.iter().flatten() {
            if symbol.declaration.kind != crate::symbols::Kind::Class {
                continue;
            }
            if symbol.path.ends_with("Test.php")
                && symbol.declaration.relations.iter().any(|r| {
                    matches!(r.kind, crate::symbols::Link::Extends)
                        && matches!(
                            r.name.as_deref(),
                            Some("Tests\\TestCase" | "PHPUnit\\Framework\\TestCase")
                        )
                })
            {
                test_files.insert(symbol.path.as_str());
            }
            let file = match symbol.declaration.name.as_deref() {
                Some(r"Composer\Autoload\ClassLoader") => "composer/ClassLoader.php",
                Some(r"Composer\InstalledVersions") => "composer/InstalledVersions.php",
                _ => continue,
            };
            if std::path::Path::new(&symbol.path).ends_with(file) {
                composer.insert(symbol.path.as_str());
            }
        }
        Self {
            generated: &report.generated,
            test_files,
            composer,
        }
    }

    fn classify(&self, path: &str) -> Source {
        if self.composer.contains(path) {
            return Source::Composer;
        }
        if self.generated.contains(path) {
            return Source::Generated;
        }
        if self.test_files.contains(path)
            || path
                .split('/')
                .any(|p| p.eq_ignore_ascii_case("tests") || p.eq_ignore_ascii_case("fixtures"))
        {
            return Source::Test;
        }
        if path
            .split('/')
            .any(|p| p.eq_ignore_ascii_case("migrations"))
        {
            return Source::Migration;
        }
        Source::Project
    }

    fn select(&self, item: &Violation, options: &Options) -> Option<(Source, Option<usize>)> {
        if item.rule != "duplication" {
            return matches(&item.path, options).then(|| {
                let source = match self.classify(&item.path) {
                    Source::Project if item.route_registration => Source::RouteRegistration,
                    other => other,
                };
                (source, None)
            });
        }
        item.evidence
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e {
                Detail::Copy { path, .. } if matches(path, options) => {
                    Some((self.classify(path), (i != 0).then_some(i)))
                }
                _ => None,
            })
            .min_by_key(|(source, _)| source.level())
    }
}

pub(super) struct Note<'a> {
    pub(super) path: &'a str,
    pub(super) line: u32,
    pub(super) rule: &'static str,
    pub(super) class: Option<&'a str>,
    pub(super) name: &'a str,
    pub(super) reason: &'static str,
}

pub(super) fn note<'a>(item: &Finding<'a>) -> Note<'a> {
    match item {
        Finding::MissingMethod {
            path,
            line,
            class,
            name,
            ..
        } => Note {
            path,
            line: *line,
            rule: "missing-method",
            class: Some(class),
            name,
            reason: "No declaration found",
        },
        Finding::LaravelAction {
            path,
            line,
            class,
            name,
            reason,
            ..
        } => Note {
            path,
            line: *line,
            rule: "laravel-action",
            class: Some(class),
            name,
            reason: if *reason == "missing" {
                "No declaration found"
            } else {
                "Unresolved inheritance"
            },
        },
        Finding::Class {
            path, line, name, ..
        } => Note {
            path,
            line: *line,
            rule: "class",
            class: None,
            name,
            reason: "No recognised reference",
        },
        Finding::Function {
            path, line, name, ..
        } => Note {
            path,
            line: *line,
            rule: "function",
            class: None,
            name,
            reason: "No recognised caller",
        },
        Finding::PrivateMethod {
            path,
            line,
            name,
            class,
            ..
        } => Note {
            path,
            line: *line,
            rule: "private-method",
            class: Some(class),
            name,
            reason: "Check indirect callers",
        },
    }
}

fn matches(path: &str, options: &Options) -> bool {
    options.path.is_none_or(|prefix| {
        path == prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|tail| tail.starts_with('/'))
    })
}

pub(super) fn location(item: &Violation, primary_copy: Option<usize>) -> (&str, u32) {
    if let Some(i) = primary_copy
        && let Detail::Copy { path, line, .. } = &item.evidence[i]
    {
        return (path, *line);
    }
    (&item.path, item.line)
}

// Keep integer thousandths for deterministic comparisons across rule units.
fn excess(f: &Violation) -> u64 {
    let limit = u64::from(f.limit);
    (f.score - limit) * 1000 / limit.max(1)
}

pub(super) fn paths_break_ties(config: &Config, options: &Options) -> bool {
    config.max_cognitive_complexity.is_some() && options.rule.is_none()
}

pub(super) fn rank<'a>(
    report: &'a Report,
    review: &ReviewJson,
    options: &Options,
    config: &Config,
) -> Vec<Group<'a>> {
    let findings = &report.findings;
    let sources = Sources::new(report);
    let mut groups = Vec::new();
    let mut positions = HashMap::new();
    let mut hidden = HashSet::new();
    for (index, f) in findings.iter().enumerate() {
        if options.rule.is_some_and(|r| r != f.rule) {
            continue;
        }
        let shared = f.shared.as_deref();
        let item = shared.unwrap_or(f);
        // Select the display copy once, including when a filter hides the
        // entire group. A shared block can represent many underlying pairs.
        let key = (&item.path, item.line, item.column, &item.symbol);
        if shared.is_some() && hidden.contains(&key) {
            continue;
        }
        if let Some(&pos) = positions.get(&key) {
            if let Group::Findings { findings, .. } = &mut groups[pos] {
                findings.push(index);
            }
            continue;
        }
        let Some((source, selected)) = sources.select(item, options) else {
            if shared.is_some() {
                hidden.insert(key);
            }
            continue;
        };
        positions.insert(key, groups.len());
        let shared_block = shared.map(|block| SharedBlock {
            block,
            primary_copy: selected,
        });
        let primary_copy = if shared.is_none() { selected } else { None };
        groups.push(Group::Findings {
            findings: vec![index],
            shared_block,
            cognitive_priority: None,
            loop_guard: None,
            cognitive_hotspot: None,
            enclosing_symbol: f.enclosing_symbol.clone(),
            related_duplication: None,
            parameter_usage: None,
            source,
            primary_copy,
        });
    }
    for (index, item) in review.findings.iter().enumerate() {
        let n = note(item);
        if matches(n.path, options) && options.rule.is_none_or(|rule| rule == n.rule) {
            groups.push(Group::Review { review: index });
        }
    }
    // A flat guard can have many independent execution paths. When the
    // user has a cognitive limit, reserve path count for breaking ties.
    // A dedicated cyclomatic view still orders by the requested metric.
    let links = super::related::links(findings);
    let break_ties = paths_break_ties(config, options);
    let secondary = |f: &Violation| break_ties && f.rule == "cyclomatic-complexity";
    let signal = |f: &Violation| {
        (!secondary(f)).then(|| {
            let flow = matches!(f.rule, "cognitive-complexity" | "nesting");
            let boost = matches!(
                Priority::for_finding(f, config),
                Some(Priority::Review | Priority::Critical)
            );
            (boost, excess(f), flow)
        })
    };
    // Put the reason first for terminal, JSON and start_here. Only indices
    // move. The report's findings and their evidence stay in source order.
    for group in &mut groups {
        if let Group::Findings {
            findings: ids,
            cognitive_priority,
            cognitive_hotspot,
            loop_guard,
            related_duplication,
            ..
        } = group
        {
            *loop_guard = ids.iter().find_map(|&i| findings[i].loop_guard.as_deref());
            *cognitive_hotspot = ids.iter().find_map(|&i| findings[i].hotspot.as_deref());
            *cognitive_priority = ids
                .iter()
                .find_map(|&i| Priority::for_finding(&findings[i], config));
            *related_duplication = ids
                .iter()
                .map(|&i| &findings[i])
                .find(|f| !f.body_ranges.is_empty())
                .and_then(|f| links.get(&super::related::key(f)).copied());
            ids.sort_by_key(|&i| Reverse(signal(&findings[i])));
        }
    }
    super::usage::attach(report, &mut groups, |path| {
        sources.classify(path).is_project()
    });
    let tier = |group: &Group| match group {
        Group::Findings { source, .. } => source.level(),
        Group::Review { review: i } => match review.findings[*i] {
            Finding::MissingMethod { .. }
            | Finding::LaravelAction {
                reason: "missing", ..
            } => 0,
            Finding::LaravelAction { .. } => 4,
            _ => 5,
        },
    };
    groups.sort_by_cached_key(|group| {
        let priority = match group {
            Group::Review { .. } => Default::default(),
            Group::Findings { findings: ids, .. } => {
                let paths = ids.iter().map(|&i| &findings[i]).find(|f| secondary(f));
                let independent = ids.len() - usize::from(paths.is_some());
                (
                    signal(&findings[ids[0]]),
                    independent,
                    paths.map_or(0, excess),
                )
            }
        };
        (tier(group), Reverse(priority))
    });
    // Surface distinct files in the first five. Keep every other group
    // in the same relative order for --all and longer shortlists.
    let mut paths = HashSet::new();
    let mut first = Vec::new();
    let mut rest = Vec::new();
    let mut current = 0;
    for group in groups {
        if current != tier(&group) {
            first.append(&mut rest);
            paths.clear();
            current = tier(&group);
        }
        let path = match &group {
            Group::Findings {
                findings: ids,
                primary_copy,
                shared_block,
                ..
            } => match shared_block {
                Some(shared) => location(shared.block, shared.primary_copy).0,
                None => location(&findings[ids[0]], *primary_copy).0,
            },
            Group::Review { review: i } => note(&review.findings[*i]).path,
        };
        if first.len() < 5 && paths.insert(path) {
            first.push(group);
        } else {
            rest.push(group);
        }
    }
    first.extend(rest);
    first
}
