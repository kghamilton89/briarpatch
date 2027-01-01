use super::{Config, Format, Mode, Report, Violation, single_line};
use crate::parser::Declarations;
use serde::Serialize;
use std::{
    io::{self, Write},
    path::Path,
    process::ExitCode,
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
    findings: &'a [Violation],
    exceptions: &'a [super::exceptions::Review],
    review: super::review::ReviewJson<'a>,
    parsed: usize,
    ignored: usize,
    errors: &'a [super::Problem],
}

impl Report {
    pub fn overview(root: &Path, format: Format, out: &mut impl Write) -> io::Result<ExitCode> {
        let review = Format::Review {
            with_vendor: false,
            json: false,
        };
        let (report, settings, source) = match Config::scan_settings(root) {
            Ok((mut config, suggested)) => {
                let mut counts = Declarations::default();
                let mut report = Self::scan_project(root, review, Some((&config, &mut counts)));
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
        // Prefer a concrete decision trail to a raw line count. Keep ties in source order.
        let start = report
            .findings
            .iter()
            .enumerate()
            .filter(|_| complete)
            .min_by_key(|(index, f)| {
                (
                    match f.rule {
                        "cognitive-complexity" => 0,
                        "cyclomatic-complexity" => 1,
                        "nesting" => 2,
                        "duplication" => 3,
                        _ => 4,
                    },
                    std::cmp::Reverse(f.score - u64::from(f.limit)),
                    *index,
                )
            })
            .map(|(index, _)| index);
        if matches!(format, Format::Json) {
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
                start_here: start,
                findings: &report.findings,
                exceptions: &report.exceptions,
                review: report.review_json(false)?,
            };
            serde_json::to_writer(&mut *out, &overview)?;
            writeln!(out)?;
        } else {
            writeln!(
                out,
                "Briarpatch  ·  {} PHP files  ·  {} ignored  ·  {}",
                report.parsed,
                report.ignored,
                if complete { "advisory" } else { "INCOMPLETE" }
            )?;
            let command = crate::command_hint(root);
            if let Some(config) = &settings {
                let mut limits = Vec::new();
                for (name, value) in config
                    .limits()
                    .into_iter()
                    .chain([("duplication", config.max_duplicate_tokens)])
                {
                    limits.push(format!(
                        "{name} {}",
                        value.map_or("off".into(), |n| n.to_string())
                    ));
                }
                writeln!(out, "Limits ({source}): {}", limits.join(", "))?;
            }
            if !complete {
                report.write(out, review)?;
                return Ok(ExitCode::from(2));
            }
            let duplicates = report
                .findings
                .iter()
                .filter(|f| f.rule == "duplication")
                .count();
            let config = settings.as_ref().expect("a complete scan has settings");
            let count =
                |enabled: bool, n: usize| if enabled { n.to_string() } else { "off".into() };
            writeln!(
                out,
                "Function findings: {}   Duplicate groups: {}",
                count(
                    config.limits().iter().any(|(_, v)| v.is_some()),
                    report.findings.len() - duplicates
                ),
                count(config.max_duplicate_tokens.is_some(), duplicates)
            )?;
            if let Some(index) = start {
                writeln!(out, "\nStart here")?;
                brief(out, &report.findings[index])?;
                if report.findings.len() > 1 {
                    writeln!(out, "\nOther findings")?;
                    for (_, finding) in report
                        .findings
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != index)
                        .take(9)
                    {
                        brief(out, finding)?;
                    }
                }
                if report.findings.len() > 10 {
                    writeln!(out, "  … and {} more", report.findings.len() - 10)?;
                }
                writeln!(out, "  Full evidence: {command} --format json")?;
            }
            for exception in &report.exceptions {
                exception.write(out)?;
            }
            writeln!(out, "\nAdvisory review")?;
            report.write_review(out, review)?;
            if source == "suggested" {
                writeln!(
                    out,
                    "\nNext: run {command} init to save these limits for your team."
                )?;
            } else if root.join("briarpatch.baseline.json").is_file() {
                writeln!(
                    out,
                    "\nNext: run {command} check --baseline to compare with the saved baseline."
                )?;
            } else {
                writeln!(
                    out,
                    "\nNext: run {command} check to enforce the configured limits."
                )?;
            }
        }
        Ok(report.exit_code(Mode::ReportOnly))
    }
}

fn brief(out: &mut impl Write, finding: &Violation) -> io::Result<()> {
    write!(out, "  {}:{}  ", single_line(&finding.path), finding.line)?;
    if finding.rule == "duplication" {
        return writeln!(
            out,
            "{} copies of {} tokens (limit {})",
            finding.evidence.len(),
            finding.score,
            finding.limit
        );
    }
    let symbol = &finding.symbol;
    writeln!(
        out,
        "{}  {} {} (limit {})",
        single_line(symbol),
        finding.rule,
        finding.score,
        finding.limit
    )
}
