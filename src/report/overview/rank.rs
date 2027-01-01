use super::{Detail, Finding, Options, ReviewJson, Violation};
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

// Keep the evidence in source order. The ranking is only a list of indexes.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Group {
    Findings(Vec<usize>),
    Review(usize),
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

pub(super) fn location<'a>(item: &'a Violation, options: &Options) -> Option<(&'a str, u32)> {
    if matches(&item.path, options) {
        return Some((&item.path, item.line));
    }
    item.evidence.iter().find_map(|e| match e {
        Detail::Copy { path, line, .. } if matches(path, options) => Some((path.as_str(), *line)),
        _ => None,
    })
}

pub(super) fn rank(findings: &[Violation], review: &ReviewJson, options: &Options) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut functions = HashMap::new();
    for (index, f) in findings.iter().enumerate() {
        if options.rule.is_some_and(|r| r != f.rule) || location(f, options).is_none() {
            continue;
        }
        if f.rule == "duplication" {
            groups.push(Group::Findings(vec![index]));
        } else {
            let pos = *functions
                .entry((&f.path, f.line, f.column, &f.symbol))
                .or_insert_with(|| {
                    groups.push(Group::Findings(Vec::new()));
                    groups.len() - 1
                });
            if let Group::Findings(group) = &mut groups[pos] {
                group.push(index);
            }
        }
    }
    for (index, item) in review.findings.iter().enumerate() {
        let n = note(item);
        if matches(n.path, options) && options.rule.is_none_or(|rule| rule == n.rule) {
            groups.push(Group::Review(index));
        }
    }
    // Clear missing references first. Compare relative excess, not raw
    // values in different units. Source order breaks ties deterministically.
    let tier = |group: &Group| match group {
        Group::Findings(_) => 1,
        Group::Review(i) => match review.findings[*i] {
            Finding::MissingMethod { .. }
            | Finding::LaravelAction {
                reason: "missing", ..
            } => 0,
            Finding::LaravelAction { .. } => 2,
            _ => 3,
        },
    };
    groups.sort_by_cached_key(|group| match group {
        Group::Review(_) => (tier(group), Reverse(0), Reverse(0)),
        Group::Findings(ids) => {
            let excess = ids
                .iter()
                .map(|&i| {
                    let f = &findings[i];
                    let limit = u64::from(f.limit);
                    (f.score - limit) * 1000 / limit.max(1)
                })
                .max()
                .unwrap_or_default();
            (1, Reverse(excess), Reverse(ids.len()))
        }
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
            Group::Findings(ids) => location(&findings[ids[0]], options).unwrap().0,
            Group::Review(i) => note(&review.findings[*i]).path,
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
