use super::{
    Config, Detail, Report, Violation,
    review::{Finding, ReviewJson},
    single_line,
};
use crate::{
    cli::{GUIDE, Options, label},
    engine::Guidance,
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
    priorities: Vec<Group<'a>>,
    findings: Vec<&'a Violation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<selection::Selection<'a>>,
    exceptions: &'a [super::exceptions::Review],
    review: ReviewJson<'a>,
    parsed: usize,
    ignored: usize,
    callables: usize,
    lines: usize,
    errors: &'a [super::Problem],
}

mod rank;
mod related;
mod selection;
mod usage;
use rank::{Group, location, note, rank};

fn display_name(f: &Violation) -> String {
    if f.rule == "duplication" {
        format!("{} copies", f.evidence.len())
    } else if let Some(owner) = &f.enclosing_symbol {
        format!("{} in {}", single_line(&f.symbol), single_line(owner))
    } else {
        single_line(&f.symbol)
    }
}

fn cognitive_breakdown(finding: &Violation, out: &mut impl Write) -> io::Result<()> {
    // Every recorded decision costs one point plus its nesting surcharge.
    // Keep only the three largest entries, preserving source order for ties.
    let mut largest: Vec<(u64, u32, u32, &str)> = Vec::with_capacity(3);
    let mut nesting = 0u64;
    for detail in &finding.evidence {
        let Detail::Decision {
            line,
            column,
            kind,
            points,
            nesting: depth,
        } = *detail
        else {
            continue;
        };
        nesting += u64::from(depth);
        let at = largest.partition_point(|&(cost, ..)| cost >= points);
        if at < 3 {
            if largest.len() == 3 {
                largest.pop();
            }
            largest.insert(at, (points, line, column, kind));
        }
    }
    let score = finding.score;
    // A finding always exceeds a nonnegative limit.
    let percentage = |points: u64| (100 * points + score / 2) / score;
    let percent = percentage(nesting);
    let decisions = finding.evidence.len();
    let plural = |n: u64| if n == 1 { "" } else { "s" };
    writeln!(
        out,
        "      Cognitive score  {score} = {decisions} decision point{} + {nesting} nesting point{} ({percent}%)",
        plural(decisions as u64),
        plural(nesting)
    )?;
    if let Some(h) = &finding.hotspot {
        let range = if h.line == h.end_line {
            format!("line {}", h.line)
        } else {
            format!("lines {}–{}", h.line, h.end_line)
        };
        writeln!(
            out,
            "      Hotspot  {range} · {} · {}/{score} points ({}%)",
            h.kind,
            h.points,
            percentage(h.points)
        )?;
    }
    match finding.guidance.as_deref() {
        Some(Guidance::EarlyReturn {
            line,
            column,
            nested_decisions,
        }) => writeln!(
            out,
            "      Try  {line}:{column} · Invert the if and return early to move {nested_decisions} decision{} up one level.",
            plural(*nested_decisions as u64)
        )?,
        Some(Guidance::LoopGuard {
            line,
            column,
            nested_decisions,
        }) => writeln!(
            out,
            "      Try  {line}:{column} · Invert the if and continue early to move {nested_decisions} decision{} up one level.",
            plural(*nested_decisions as u64)
        )?,
        Some(Guidance::RedundantElse {
            line, column, exit, ..
        }) => writeln!(
            out,
            "      Try  {line}:{column} · Drop the else after {exit} and move its body up one level."
        )?,
        None => {}
    }
    if decisions > 3 && nesting > 0 {
        writeln!(out, "      Largest contributions")?;
        for (points, line, column, kind) in largest {
            writeln!(out, "        {line}:{column} {kind} +{points}")?;
        }
    }
    Ok(())
}

impl Report {
    pub fn overview(root: &Path, options: &Options, out: &mut impl Write) -> io::Result<ExitCode> {
        if options.similar {
            return super::similar::run(root, options, out);
        }
        let start = Instant::now();
        let settings = Config::scan_settings(root).and_then(|(mut config, suggested)| {
            for path in &options.exclude {
                if !config.exclude.iter().any(|item| item == path) {
                    config.exclude.push((*path).to_owned());
                }
            }
            if !options.exclude.is_empty() {
                config.validate_paths()?;
            }
            Ok((config, suggested))
        });
        let focused = options.verbose || options.path.is_some() || options.rule.is_some();
        let mut counts = match &settings {
            Ok((config, _)) if focused && !options.json && config.exceptions.is_empty() => {
                Declarations::for_hints()
            }
            _ => Declarations::default(),
        };
        let (report, settings, source) = match settings {
            Ok((mut config, suggested)) => {
                let mut report = Self::scan_project(
                    root,
                    super::Format::Review {
                        with_vendor: false,
                        json: false,
                    },
                    Some(&config),
                    Some(&mut counts),
                    None,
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
        let mut review = report.review_json(false)?;
        let mut priorities = if let Some(config) = settings.as_ref().filter(|_| complete) {
            rank(&report, &review, options, config)
        } else {
            Vec::new()
        };
        let mut findings = report.findings.iter().collect();
        let selection = (options.json
            && (options.top.is_some() || options.path.is_some() || options.rule.is_some()))
        .then(|| {
            selection::focus(
                options,
                &mut priorities,
                &mut findings,
                &mut review.findings,
            )
        });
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
                Group::Findings { findings, .. } => findings.first().copied(),
                _ => None,
            }),
            priorities,
            findings,
            selection,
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
            let command = crate::command_hint(root);
            if settings.is_none() {
                eprintln!(
                    "Check your settings with {command} config validate.\n{GUIDE}#adopt-limits"
                );
            } else if let Some(dir) = report.errors.iter().find_map(|e| {
                let (dir, _) = e.path.rsplit_once('/')?;
                (dir.rsplit('/').next() == Some("stubs") && simple_path(dir)).then_some(dir)
            }) {
                eprintln!(
                    "If {dir} contains only tooling stubs, try {command} --exclude {dir}\n{GUIDE}#exclude-files"
                );
            } else {
                eprintln!(
                    "Inspect discovery and errors with {command} parse . --list.\n{GUIDE}#exclude-files"
                );
            }
        } else if !options.quiet {
            overview.print(root, options, &counts, start, out)?;
        }
        Ok(if complete {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        })
    }
}

// Keep example commands copyable without shell-dependent quoting.
fn simple_path(path: &str) -> bool {
    !path.starts_with('-')
        && crate::engine::exact_path(path)
        && path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/_-.".contains(&c))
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
    fn hints(
        &self,
        root: &Path,
        options: &Options,
        counts: &Declarations,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let command = crate::command_hint(root);
        let f = match &self.priorities[0] {
            Group::Findings { findings, .. } => self.findings[findings[0]],
            Group::Review { review } => {
                let rule = note(&self.review.findings[*review]).rule;
                return writeln!(out, "      Explain  {command} explain {rule}");
            }
        };
        writeln!(out, "      Explain  {command} explain {}", f.rule)?;
        if f.rule == "duplication"
            || !options.exclude.is_empty()
            || !simple_path(&f.path)
            || !crate::engine::named_symbol(&f.symbol)
            || counts.count(&f.symbol) != 1
            || self.exceptions.iter().any(|e| e.matches(f))
            || root
                .join("briarpatch.baseline.json")
                .symlink_metadata()
                .is_ok()
        {
            return Ok(());
        }
        // Filters hide other matches that defer will still see on a fresh scan.
        let mut needs_rule = !self.exceptions.is_empty();
        for other in self
            .findings
            .iter()
            .filter(|other| other.path == f.path && other.line == f.line)
        {
            if other.rule != f.rule {
                needs_rule = true;
            } else if other.column != f.column || other.symbol != f.symbol {
                return Ok(());
            }
        }
        let selector = if needs_rule {
            format!(" --rule {}", f.rule)
        } else {
            String::new()
        };
        writeln!(
            out,
            "      Defer    {command} defer {}:{} \"reason\"{selector}",
            f.path, f.line
        )
    }

    fn print(
        &self,
        root: &Path,
        options: &Options,
        counts: &Declarations,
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
        if let Some(coverage) = &self.review.coverage {
            coverage.write(out)?;
        }
        if !self.exceptions.is_empty() {
            writeln!(
                out,
                "  {} exception records · see check --report-only for status",
                self.exceptions.len()
            )?;
            for review in self.exceptions.iter().filter(|r| r.expired()) {
                review.write(out)?;
            }
        }
        if !config.exclude.is_empty() {
            writeln!(
                out,
                "  Exclusions: {} matched · {}",
                self.review.excluded.len(),
                config.exclude.join(", ")
            )?;
            writeln!(
                out,
                "  Check excluded paths for callers before removing code."
            )?;
        }
        for (rule, paths) in config.rule_exclusions() {
            if !paths.is_empty() {
                writeln!(out, "  Skip {rule} in {}", single_line(&paths.join(", ")))?;
            }
        }
        let total = self.priorities.len();
        let shown = total.min(options.top.unwrap_or(5));
        if options.path.is_some() || options.rule.is_some() {
            writeln!(
                out,
                "\n  Filtered view · totals above cover the full scan before filtering"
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
            let focused = options.verbose
                || (shown == 1 && (options.path.is_some() || options.rule.is_some()));
            for (i, g) in self.priorities.iter().take(shown).enumerate() {
                write!(out, "  {mint}{:02}{reset}  ", i + 1)?;
                match g {
                    Group::Findings {
                        findings: ids,
                        shared_block,
                        cognitive_priority,
                        guidance,
                        primary_copy,
                        related_duplication,
                        parameter_usage,
                        source,
                        ..
                    } => 'group: {
                        let (f, selected) = match shared_block {
                            Some(shared) => (shared.block, shared.primary_copy),
                            None => (self.findings[ids[0]], *primary_copy),
                        };
                        let (path, line) = location(f, selected);
                        let name = display_name(f);
                        writeln!(out, "{bold}{name}{reset}  {}:{line}", single_line(path))?;
                        if shared_block.is_some() {
                            writeln!(
                                out,
                                "      {} shared tokens · {} longer match{}{}",
                                f.score,
                                ids.len(),
                                if ids.len() == 1 { "" } else { "es" },
                                source.label()
                            )?;
                            if options.verbose {
                                f.write_text(out)?;
                                for &j in ids {
                                    self.findings[j].write_text(out)?;
                                }
                            } else {
                                writeln!(out, "      ↳ Use --verbose for all locations")?;
                            }
                            break 'group;
                        }
                        let scores = ids
                            .iter()
                            .map(|&j| {
                                let f = self.findings[j];
                                let hint = if f.rule == "cognitive-complexity" {
                                    cognitive_priority.map_or("", rank::Priority::label)
                                } else {
                                    ""
                                };
                                format!(
                                    "{} {bold}{}{reset}/{limit}{hint}",
                                    label(f.rule),
                                    f.score,
                                    limit = f.limit
                                )
                            })
                            .collect::<Vec<_>>();
                        writeln!(
                            out,
                            "      {}{dim}{}{reset}",
                            scores.join(" · "),
                            source.label()
                        )?;
                        if let Some(usage) = parameter_usage {
                            usage.write(out, options.verbose)?;
                        }
                        if let Some(link) = related_duplication
                            && let Detail::Copy { path, line, .. } =
                                &self.findings[link.finding].evidence[link.other_copy]
                        {
                            let other = self.findings[link.other_finding];
                            writeln!(
                                out,
                                "      ↳ Shared code with {}  {}:{line}",
                                display_name(other),
                                single_line(path)
                            )?;
                        }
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
                            if let Some(cognitive) = ids
                                .iter()
                                .map(|&i| self.findings[i])
                                .find(|f| f.rule == "cognitive-complexity")
                            {
                                cognitive_breakdown(cognitive, out)?;
                            }
                            if matches!(
                                cognitive_priority,
                                Some(rank::Priority::Review | rank::Priority::Critical)
                            ) {
                                writeln!(
                                    out,
                                    "      Cognitive complexity reached the review threshold of {}.{}",
                                    config.cognitive_priority.review,
                                    if guidance.is_some() {
                                        ""
                                    } else {
                                        " Check whether a split would simplify the logic."
                                    }
                                )?;
                            } else if ids.len() > 1 {
                                writeln!(
                                    out,
                                    "      Ranked by {} relative to its limit",
                                    label(f.rule)
                                )?;
                            }
                            if rank::paths_break_ties(config, options)
                                && ids
                                    .iter()
                                    .any(|&j| self.findings[j].rule == "cyclomatic-complexity")
                            {
                                writeln!(
                                    out,
                                    "      Cyclomatic complexity is a tiebreaker in this view."
                                )?;
                            }
                            for &j in ids {
                                self.findings[j].write_text(out)?;
                            }
                        }
                    }
                    Group::Review { review: j } => {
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
                if focused && i == 0 {
                    self.hints(root, options, counts, out)?;
                }
            }
            if total > shown {
                writeln!(
                    out,
                    "\n  {} more groups · add --all · narrow with --path or --rule",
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
        if !options.exclude.is_empty() {
            if self.configuration == "suggested" && options.exclude.iter().all(|v| simple_path(v)) {
                writeln!(
                    out,
                    "\n  Next  {mint}{command} init --exclude {}{reset}  ·  save limits and scope",
                    options.exclude.join(" --exclude ")
                )?;
            } else {
                writeln!(
                    out,
                    "\n  To keep this scope, set exclude = {} in briarpatch.toml",
                    serde_json::to_string(&config.exclude)?
                )?;
            }
            return writeln!(out, "  {dim}{GUIDE}#exclude-files{reset}\n");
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
