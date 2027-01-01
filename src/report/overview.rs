use super::{
    Config, Detail, Report, Violation,
    review::{Finding, ReviewJson},
    single_line,
};
use crate::{
    cli::{GUIDE, Options, label},
    parser::Declarations,
};
use serde::Serialize;
use std::{
    io::{self, IsTerminal, Write},
    path::Path,
    process::ExitCode,
    time::Instant,
};

#[derive(Serialize)]
struct Overview<'a> {
    schema_version: u32,
    kind: &'static str,
    status: &'static str,
    advisory: bool,
    configuration: &'static str,
    settings: Option<&'a Config>,
    start_here: Option<usize>,
    priorities: Vec<Group>,
    findings: &'a [Violation],
    exceptions: &'a [super::exceptions::Review],
    review: ReviewJson<'a>,
    parsed: usize,
    ignored: usize,
    callables: usize,
    lines: usize,
    errors: &'a [super::Problem],
}

mod rank;
use rank::{Group, location, note, rank};

impl Report {
    pub fn overview(root: &Path, options: &Options, out: &mut impl Write) -> io::Result<ExitCode> {
        let start = Instant::now();
        let (report, settings, source) = match Config::scan_settings(root) {
            Ok((mut config, suggested)) => {
                let mut counts = Declarations::default();
                let mut report = Self::scan_project(
                    root,
                    super::Format::Review {
                        with_vendor: false,
                        json: false,
                    },
                    Some((&config, &mut counts)),
                );
                report.apply_exceptions(std::mem::take(&mut config.exceptions), &counts);
                (
                    report,
                    Some(config),
                    if suggested {
                        "suggested"
                    } else {
                        "briarpatch.toml"
                    },
                )
            }
            Err(error) => (Self::config_error(error), None, "invalid"),
        };
        let complete = report.errors.is_empty();
        let review = report.review_json(false)?;
        let priorities = if complete {
            rank(&report.findings, &review, options)
        } else {
            Vec::new()
        };
        let overview = Overview {
            schema_version: 1,
            kind: "overview",
            advisory: true,
            status: if complete { "complete" } else { "incomplete" },
            configuration: source,
            settings: settings.as_ref(),
            parsed: report.parsed,
            ignored: report.ignored,
            errors: &report.errors,
            callables: report.checked,
            lines: report.lines,
            start_here: priorities.iter().find_map(|g| match g {
                Group::Findings(ids) => ids.first().copied(),
                _ => None,
            }),
            priorities,
            findings: &report.findings,
            exceptions: &report.exceptions,
            review,
        };
        if options.json {
            serde_json::to_writer(&mut *out, &overview)?;
            writeln!(out)?;
        } else if !complete {
            eprintln!(
                "Incomplete scan · {} errors · advisory findings withheld",
                report.errors.len()
            );
            for e in report
                .errors
                .iter()
                .take(if options.top == Some(usize::MAX) {
                    usize::MAX
                } else {
                    5
                })
            {
                eprintln!(
                    "  {}{}  {}",
                    single_line(&e.path),
                    match (e.line, e.column) {
                        (Some(l), Some(c)) => format!(":{l}:{c}"),
                        _ => String::new(),
                    },
                    single_line(&e.message)
                );
            }
            if report.errors.len() > 5 && options.top != Some(usize::MAX) {
                eprintln!(
                    "  … {} more errors. Use --all to see every error.",
                    report.errors.len() - 5
                );
            }
            eprintln!(
                "{}\n{GUIDE}",
                if settings.is_none() {
                    "Check your limits with config validate."
                } else {
                    "Check the project directory and run parse . --list to inspect discovery and errors."
                }
            );
        } else if !options.quiet {
            overview.print(root, options, start, out)?;
        }
        Ok(if complete {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        })
    }
}

struct Palette {
    mint: &'static str,
    bold: &'static str,
    dim: &'static str,
    reset: &'static str,
}
impl Palette {
    fn terminal() -> Self {
        if io::stdout().is_terminal()
            && std::env::var_os("NO_COLOR").is_none()
            && std::env::var("TERM").as_deref() != Ok("dumb")
        {
            Self {
                mint: "\x1b[1;36m",
                bold: "\x1b[1m",
                dim: "\x1b[90m",
                reset: "\x1b[0m",
            }
        } else {
            Self {
                mint: "",
                bold: "",
                dim: "",
                reset: "",
            }
        }
    }
}

impl Overview<'_> {
    fn print(
        &self,
        root: &Path,
        options: &Options,
        start: Instant,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let colors = Palette::terminal();
        let Palette {
            mint,
            bold,
            dim,
            reset,
        } = colors;
        let command = crate::command_hint(root);
        let config = self.settings.unwrap();
        let duplicates = self
            .findings
            .iter()
            .filter(|f| f.rule == "duplication")
            .count();
        let count = |enabled: bool, n: usize| if enabled { n.to_string() } else { "off".into() };
        let u = self.review.uncertain.as_ref().unwrap();
        let missing = self
            .review
            .findings
            .iter()
            .filter(|f| {
                matches!(
                    f,
                    Finding::MissingMethod { .. } | Finding::LaravelAction { .. }
                )
            })
            .count();
        let uncertain = u.functions + u.private_methods;
        writeln!(
            out,
            "\n  {mint}briarpatch{reset}  v{}   {dim}{} ms · {} limits · advisory{reset}",
            env!("CARGO_PKG_VERSION"),
            start.elapsed().as_millis(),
            self.configuration
        )?;
        writeln!(
            out,
            "  {} PHP files · {} callables · {} lines · {} ignored\n",
            self.parsed, self.callables, self.lines, self.ignored
        )?;
        writeln!(
            out,
            "  Function findings: {}   Duplicate groups: {}",
            count(
                config.limits().iter().any(|(_, v)| v.is_some()),
                self.findings.len() - duplicates
            ),
            count(config.max_duplicate_tokens.is_some(), duplicates)
        )?;
        writeln!(
            out,
            "  Calls to review: {}     Possibly unused: {}   Uncertain: {}",
            missing,
            self.review.findings.len() - missing,
            uncertain
        )?;
        if !self.exceptions.is_empty() {
            writeln!(
                out,
                "  {} exception records · see check --report-only for status",
                self.exceptions.len()
            )?;
        }
        let total = self.priorities.len();
        let shown = total.min(options.top.unwrap_or(5));
        if options.path.is_some() || options.rule.is_some() {
            writeln!(
                out,
                "\n  Filtered view · totals above cover the whole project"
            )?;
        }
        if total == 0 {
            if self.findings.is_empty() && self.review.findings.is_empty() {
                writeln!(out, "\n  {mint}✓ No findings from enabled checks.{reset}")?;
            } else {
                writeln!(
                    out,
                    "\n  No groups match these filters. Try {command} --all."
                )?;
            }
        } else {
            writeln!(
                out,
                "\n  {bold}Start here{reset}   {dim}{shown} of {total} groups · score/limit{reset}\n"
            )?;
            for (i, g) in self.priorities.iter().take(shown).enumerate() {
                write!(out, "  {mint}{:02}{reset}  ", i + 1)?;
                match g {
                    Group::Findings(ids) => {
                        let f = &self.findings[ids[0]];
                        let (path, line) = location(f, options).unwrap();
                        let name = if f.rule == "duplication" {
                            format!("{} copies", f.evidence.len())
                        } else {
                            single_line(&f.symbol)
                        };
                        writeln!(out, "{bold}{name}{reset}  {}:{line}", single_line(path))?;
                        let scores = ids
                            .iter()
                            .map(|&j| {
                                let f = &self.findings[j];
                                format!(
                                    "{} {bold}{}{reset}/{limit}",
                                    label(f.rule),
                                    f.score,
                                    limit = f.limit
                                )
                            })
                            .collect::<Vec<_>>();
                        writeln!(out, "      {}", scores.join(" · "))?;
                        if f.rule == "duplication"
                            && !options.verbose
                            && let Some((other, at)) = f.evidence.iter().find_map(|e| match e {
                                Detail::Copy {
                                    path: p, line: l, ..
                                } if p != path || *l != line => Some((p, l)),
                                _ => None,
                            })
                        {
                            writeln!(out, "      ↳ {}:{at}", single_line(other))?;
                        }
                        if options.verbose {
                            for &j in ids {
                                self.findings[j].write_text(out)?;
                            }
                        }
                    }
                    Group::Review(j) => {
                        let item = &self.review.findings[*j];
                        let n = note(item);
                        let owner = n
                            .class
                            .map(|name| format!("{}::", single_line(name)))
                            .unwrap_or_default();
                        writeln!(
                            out,
                            "{bold}{owner}{}{reset}  {}:{}",
                            single_line(n.name),
                            single_line(n.path),
                            n.line
                        )?;
                        writeln!(out, "      {} · {}", label(n.rule), n.reason)?;
                        if options.verbose {
                            item.write_context(out)?;
                        }
                    }
                }
            }
            if total > shown {
                writeln!(
                    out,
                    "\n  {} more groups · {command} --all · narrow with --path or --rule",
                    total - shown
                )?;
            }
        }
        if self.review.findings.len() > missing {
            writeln!(
                out,
                "\n  Verify dynamic calls and framework hooks before removing code."
            )?;
        }
        if self.configuration == "suggested" {
            writeln!(
                out,
                "\n  Next  {mint}{command} init{reset}  ·  save suggested limits"
            )?;
        } else {
            let flag = if root.join("briarpatch.baseline.json").is_file() {
                " --baseline"
            } else {
                " --report-only"
            };
            writeln!(out, "\n  Next  {mint}{command} check{flag}{reset}")?;
        }
        writeln!(out, "  {dim}{GUIDE}#first-run{reset}\n")
    }
}
