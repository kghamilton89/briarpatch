//! Observed argument counts for existing method parameter findings.
use super::{Group, Report, related::key, single_line};
use serde::Serialize;
use std::{
    collections::HashMap,
    fmt,
    io::{self, Write},
};

#[derive(Serialize)]
struct Counts {
    min: u32,
    max: u32,
}

impl Counts {
    fn include(&mut self, n: u32) {
        self.min = self.min.min(n);
        self.max = self.max.max(n);
    }
}

impl fmt::Display for Counts {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}", self.min)?;
        if self.max != self.min {
            write!(out, "–{}", self.max)?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Example<'a> {
    path: &'a str,
    line: u32,
    column: u32,
}

#[derive(Serialize)]
pub(super) struct Usage<'a> {
    calls: usize,
    positional: Counts,
    named: Counts,
    example: Example<'a>,
}

impl Usage<'_> {
    pub(super) fn write(&self, out: &mut impl Write, verbose: bool) -> io::Result<()> {
        writeln!(
            out,
            "      ↳ {} linked call{} · {} positional · {} named",
            self.calls,
            if self.calls == 1 { "" } else { "s" },
            self.positional,
            self.named
        )?;
        if verbose {
            writeln!(
                out,
                "        {} positional at {}:{}:{}",
                self.positional.max,
                single_line(self.example.path),
                self.example.line,
                self.example.column
            )?;
        }
        Ok(())
    }
}

pub(super) fn attach<'a>(
    report: &'a Report,
    groups: &mut [Group<'a>],
    project_file: impl Fn(&str) -> bool,
) {
    // Match on the declaration site, never on a shared method name. Display
    // filters narrow the groups, while callers come from all scanned project files.
    let mut targets = HashMap::new();
    for group in groups {
        if let Group::Findings {
            findings,
            parameter_usage,
            ..
        } = group
            && let Some(f) = findings
                .iter()
                .map(|&i| &report.findings[i])
                .find(|f| f.rule == "parameters")
        {
            targets.insert(key(f), parameter_usage);
        }
    }
    if targets.is_empty() {
        return;
    }
    let Some(symbols) = &report.symbols else {
        return;
    };
    for site in report.instance_calls.iter().chain(&report.static_calls) {
        let Some((positional, named)) = site.item.arguments else {
            continue;
        };
        let Some(target) = site.item.candidate_location(symbols) else {
            continue;
        };
        let Some(slot) = targets.get_mut(&target) else {
            continue;
        };
        if !project_file(&site.path) {
            continue;
        }
        let example = Example {
            path: &site.path,
            line: site.item.line,
            column: site.item.column,
        };
        if let Some(usage) = slot {
            if positional > usage.positional.max {
                usage.example = example;
            }
            usage.calls += 1;
            usage.positional.include(positional);
            usage.named.include(named);
        } else {
            **slot = Some(Box::new(Usage {
                calls: 1,
                positional: Counts {
                    min: positional,
                    max: positional,
                },
                named: Counts {
                    min: named,
                    max: named,
                },
                example,
            }));
        }
    }
}
