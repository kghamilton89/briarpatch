//! Advisory comparison only. Reuse the exact detector for overlap and scope.
use super::{Analysis, Config, Detail, Problem, Report, project, single_line};
use crate::{
    cli::Options,
    parser::similar::{Body, Index, Site},
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

#[derive(Serialize)]
struct Output<'a> {
    schema_version: u32,
    kind: &'static str,
    advisory: bool,
    status: &'static str,
    parsed: usize,
    comparisons: Vec<Pair<'a>>,
    errors: &'a [Problem],
}
#[derive(Serialize)]
struct Pair<'a> {
    left: &'a Site,
    right: &'a Site,
    changes: Vec<Change<'a>>,
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Change<'a> {
    Substitution {
        from: &'a str,
        to: &'a str,
        left_line: u32,
        right_line: u32,
    },
    Literal {
        left_line: u32,
        right_line: u32,
    },
    Insertion {
        line: u32,
        end_line: u32,
        tokens: usize,
    },
}

pub(super) fn run(root: &Path, options: &Options, out: &mut impl Write) -> io::Result<ExitCode> {
    let mut index = Index::default();
    let report = match Config::scan_settings(root) {
        Ok((mut config, _)) => {
            for path in &options.exclude {
                if !config.exclude.iter().any(|p| p == path) {
                    config.exclude.push((*path).to_owned());
                }
            }
            let limit = *config.max_duplicate_tokens.get_or_insert(99);
            let entries = project::scan(
                root,
                Analysis::Similar(&config, &mut index),
                &config.exclude,
                None,
            );
            Report::assemble(entries, Some(limit), true)
        }
        Err(e) => Report::config_error(e),
    };
    let complete = report.errors.is_empty();
    let comparisons = if complete {
        mark_exact(&mut index.bodies, &report);
        compare(&index, options.path)
    } else {
        Vec::new()
    };
    let result = Output {
        schema_version: 1,
        kind: "similar",
        advisory: true,
        status: if complete { "complete" } else { "incomplete" },
        parsed: report.parsed,
        comparisons,
        errors: &report.errors,
    };
    if options.json {
        serde_json::to_writer(&mut *out, &result)?;
        writeln!(out)?;
    } else if !complete {
        eprintln!("Incomplete scan · comparisons withheld");
        for e in result.errors.iter().take(5) {
            let at = e.line.map(|line| format!(":{line}")).unwrap_or_default();
            eprintln!("{}{at}  {}", single_line(&e.path), single_line(&e.message));
        }
    } else if !options.quiet {
        result.write(out, options)?;
    }
    Ok(if complete {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

// Top-level named bodies are disjoint. Locate overlaps without a scan of
// every body for every copy. Include copies that cross method boundaries.
fn mark_exact(bodies: &mut [Body], report: &Report) {
    bodies.sort_by(|a, b| a.site.key().cmp(&b.site.key()));
    let mut families = HashSet::new();
    let shared = report
        .findings
        .iter()
        .filter_map(|f| f.shared.as_deref())
        .filter(|f| families.insert(std::ptr::from_ref(*f)));
    let exact = report.findings.iter().filter(|f| f.rule == "duplication");
    for (group, f) in exact.chain(shared).enumerate() {
        for detail in &f.evidence {
            let Detail::Copy {
                path,
                line,
                column,
                end_line,
                end_column,
            } = detail
            else {
                continue;
            };
            let first =
                bodies.partition_point(|b| (&b.site.path, b.end) <= (path, (*line, *column)));
            for b in &mut bodies[first..] {
                if b.site.path != *path || (b.site.line, b.site.column) >= (*end_line, *end_column)
                {
                    break;
                }
                b.exact.insert(group);
            }
        }
    }
}

fn compare<'a>(index: &'a Index, path: Option<&str>) -> Vec<Pair<'a>> {
    let matches = |b: &Body| {
        path.is_none_or(|p| {
            b.site.path == p
                || b.site
                    .path
                    .strip_prefix(p)
                    .is_some_and(|s| s.starts_with('/'))
        })
    };
    let mut candidates: Vec<_> = index.bodies.iter().collect();
    candidates.sort_by_key(|b| !matches(b));
    let mut seen = HashSet::new();
    let mut shapes = HashMap::new();
    let mut edges = HashMap::new();
    let mut pairs = Vec::new();
    for body in candidates {
        let raw: Vec<_> = body.tokens.iter().map(|t| t.0).collect();
        let edge = [raw[..8].to_vec(), raw[raw.len() - 8..].to_vec()];
        if !seen.insert(raw) {
            continue;
        }
        edges.entry(edge).or_insert_with(Vec::new).push(body);
        let mut slots = HashMap::new();
        let shape: Vec<_> = body
            .tokens
            .iter()
            .map(|&(id, _)| {
                if let Some((kind, _)) = index.words.get(&id) {
                    let next = slots.len();
                    (Some(*kind), *slots.entry(id).or_insert(next))
                } else {
                    (None, id)
                }
            })
            .collect();
        // One representative per shape avoids an all-pairs expansion.
        let first = *shapes.entry(shape).or_insert(body);
        if std::ptr::eq(first, body) || !matches(first) || !first.exact.is_disjoint(&body.exact) {
            continue;
        }
        let mut changed = HashSet::new();
        let changes = first
            .tokens
            .iter()
            .zip(&body.tokens)
            .filter_map(|(&(a, l), &(b, r))| {
                if a == b || !changed.insert(a) {
                    return None;
                }
                Some(match (&index.words[&a].1, &index.words[&b].1) {
                    (Some(from), Some(to)) => Change::Substitution {
                        from,
                        to,
                        left_line: l.0,
                        right_line: r.0,
                    },
                    _ => Change::Literal {
                        left_line: l.0,
                        right_line: r.0,
                    },
                })
            })
            .collect();
        pairs.push(Pair {
            left: &first.site,
            right: &body.site,
            changes,
        });
    }
    // Only try one interior insertion in an unambiguous boundary bucket.
    for bucket in edges.values() {
        let [a, b] = bucket.as_slice() else { continue };
        if !matches(a) || !a.exact.is_disjoint(&b.exact) {
            continue;
        }
        let (short, long) = if a.site.tokens < b.site.tokens {
            (*a, *b)
        } else {
            (*b, *a)
        };
        let gap = long.site.tokens - short.site.tokens;
        if gap == 0 || gap > short.site.tokens / 5 {
            continue;
        }
        let pos = short
            .tokens
            .iter()
            .zip(&long.tokens)
            .take_while(|(x, y)| x.0 == y.0)
            .count()
            .min(short.site.tokens - 8);
        if short.tokens[pos..]
            .iter()
            .zip(&long.tokens[pos + gap..])
            .all(|(x, y)| x.0 == y.0)
        {
            let change = Change::Insertion {
                line: long.tokens[pos].1.0,
                end_line: long.tokens[pos + gap - 1].1.0,
                tokens: gap,
            };
            pairs.push(Pair {
                left: &short.site,
                right: &long.site,
                changes: vec![change],
            });
        }
    }
    pairs.sort_by(|a, b| {
        b.left
            .tokens
            .cmp(&a.left.tokens)
            .then_with(|| a.left.key().cmp(&b.left.key()))
            .then_with(|| a.right.key().cmp(&b.right.key()))
    });
    pairs
}

impl Output<'_> {
    fn write(&self, out: &mut impl Write, options: &Options) -> io::Result<()> {
        let total = self.comparisons.len();
        let shown = total.min(options.top.unwrap_or(5));
        writeln!(
            out,
            "Similar bodies · experimental · {shown} of {total} comparisons · {} PHP files",
            self.parsed
        )?;
        for pair in self.comparisons.iter().take(shown) {
            writeln!(out)?;
            for site in [pair.left, pair.right] {
                writeln!(
                    out,
                    "  {}  {}:{} · {} tokens",
                    single_line(&site.name),
                    single_line(&site.path),
                    site.line,
                    site.tokens
                )?;
            }
            let limit = if options.verbose { usize::MAX } else { 4 };
            for change in pair.changes.iter().take(limit) {
                match change {
                    Change::Literal {
                        left_line,
                        right_line,
                    } => writeln!(
                        out,
                        "    changed literal · lines {left_line} → {right_line}"
                    )?,
                    Change::Substitution {
                        from,
                        to,
                        left_line,
                        right_line,
                    } => writeln!(
                        out,
                        "    {} → {} · lines {left_line} → {right_line}",
                        single_line(from),
                        single_line(to)
                    )?,
                    Change::Insertion {
                        line,
                        end_line,
                        tokens,
                    } => writeln!(
                        out,
                        "    {tokens} extra tokens in the second body · lines {line}–{end_line}"
                    )?,
                }
            }
            if pair.changes.len() > limit {
                writeln!(
                    out,
                    "    {} more changes · use --verbose",
                    pair.changes.len() - limit
                )?;
            }
        }
        if shown < total {
            writeln!(out, "\nUse --all to see all comparisons.")?;
        }
        writeln!(
            out,
            "\nCompare intent before sharing code. Exact duplicates are reported separately."
        )
    }
}
