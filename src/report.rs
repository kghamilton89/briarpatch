mod baseline;
mod exceptions;

use crate::{
    engine::{Evidence, Finding, Location},
    project::{Entry, Outcome},
};
use serde::Serialize;
use std::{
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

#[derive(PartialEq)]
pub enum Mode {
    Enforce,
    ReportOnly,
}

pub enum Format {
    Text,
    Json,
    Parse,
}

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    status: Status,
    parsed: usize,
    ignored: usize,
    findings: Vec<Violation>,
    errors: Vec<Problem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    baseline: Option<baseline::Summary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    exceptions: Vec<exceptions::Review>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Passed,
    Violations,
    Incomplete,
}

#[derive(Serialize)]
struct Problem {
    path: String,
    line: Option<u32>,
    column: Option<u32>,
    message: String,
}

impl Problem {
    fn new(path: String, location: Option<Location>, message: String) -> Self {
        let (line, column) = location.unzip();
        Self {
            path,
            line,
            column,
            message,
        }
    }
}

impl Report {
    pub fn config_error(message: String) -> Self {
        Self::from_entries(vec![Entry {
            path: "briarpatch.toml".into(),
            outcome: Outcome::Failed(message),
        }])
    }

    pub fn from_entries(entries: Vec<Entry>) -> Self {
        let mut parsed = 0;
        let mut ignored = 0;
        let mut findings = Vec::new();
        let mut errors = Vec::new();
        for entry in entries {
            match entry.outcome {
                Outcome::Parsed(items) => {
                    parsed += 1;
                    if !items.is_empty() {
                        let path = relative_path(&entry.path);
                        findings.extend(items.into_iter().map(|f| Violation::new(&path, f)));
                    }
                }
                Outcome::Ignored(_) => ignored += 1,
                Outcome::Diagnostic(error) => errors.push(Problem::new(
                    relative_path(&entry.path),
                    error.location,
                    error.message,
                )),
                Outcome::Failed(message) => {
                    errors.push(Problem::new(relative_path(&entry.path), None, message))
                }
            }
        }
        if parsed == 0 && errors.is_empty() {
            errors.push(Problem::new(
                ".".into(),
                None,
                "No PHP files selected.".into(),
            ));
        }
        let status = if !errors.is_empty() {
            Status::Incomplete
        } else if !findings.is_empty() {
            Status::Violations
        } else {
            Status::Passed
        };
        Self {
            schema_version: 1,
            status,
            parsed,
            ignored,
            findings,
            errors,
            baseline: None,
            exceptions: Vec::new(),
        }
    }

    pub fn exit_code(&self, mode: Mode) -> ExitCode {
        match self.status {
            Status::Passed => ExitCode::SUCCESS,
            Status::Violations if mode == Mode::ReportOnly => ExitCode::SUCCESS,
            Status::Violations => ExitCode::from(1),
            Status::Incomplete => ExitCode::from(2),
        }
    }

    pub fn write(&self, out: &mut impl Write, format: Format) -> io::Result<()> {
        if let Format::Json = format {
            serde_json::to_writer(&mut *out, self)?;
            return writeln!(out);
        }

        for finding in &self.findings {
            finding.write_text(out)?;
        }
        for error in &self.errors {
            let path = single_line(&error.path);
            let message = single_line(&error.message);
            match (error.line, error.column) {
                (Some(line), Some(column)) => eprintln!("{path}:{line}:{column}: {message}"),
                _ => eprintln!("{path}: {message}"),
            }
        }
        writeln!(
            out,
            "PHP files parsed: {}, ignored entries: {}, errors: {}",
            self.parsed,
            self.ignored,
            self.errors.len()
        )?;
        if let Some(summary) = &self.baseline {
            summary.write(out)?;
        }
        for review in &self.exceptions {
            review.write(out)?;
        }
        if let Format::Text = format {
            writeln!(out, "Violations: {}", self.findings.len())?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Violation {
    path: String,
    line: u32,
    column: u32,
    rule: &'static str,
    symbol: String,
    score: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_score: Option<u64>,
    limit: u32,
    evidence: Vec<Detail>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Detail {
    Decision {
        line: u32,
        column: u32,
        kind: &'static str,
        points: u64,
        nesting: u32,
    },
    Lines {
        first: u32,
        last: u32,
    },
    Deepest {
        line: u32,
        column: u32,
    },
    Path {
        line: u32,
        column: u32,
        kind: &'static str,
        points: u64,
    },
}

impl Violation {
    fn new(path: &str, finding: Finding) -> Self {
        let (line, column) = finding.location;
        let evidence = match finding.evidence {
            Evidence::Cognitive(decisions) => decisions
                .into_iter()
                .map(|d| Detail::Decision {
                    line: d.location.0,
                    column: d.location.1,
                    kind: d.kind,
                    points: d.points(),
                    nesting: d.nesting,
                })
                .collect(),
            Evidence::Lines { last } => vec![Detail::Lines { first: line, last }],
            Evidence::Parameters => Vec::new(),
            Evidence::Nesting {
                deepest: (line, column),
            } => vec![Detail::Deepest { line, column }],
            Evidence::Paths(branches) => {
                let mut paths = vec![Detail::Path {
                    line,
                    column,
                    kind: "entry",
                    points: 1,
                }];
                paths.extend(branches.into_iter().map(|b| Detail::Path {
                    line: b.location.0,
                    column: b.location.1,
                    kind: b.kind,
                    points: 1,
                }));
                paths
            }
        };
        Self {
            path: path.into(),
            line,
            column,
            rule: finding.rule,
            symbol: finding.symbol,
            score: finding.score,
            previous_score: None,
            limit: finding.limit,
            evidence,
        }
    }

    fn write_text(&self, out: &mut impl Write) -> io::Result<()> {
        writeln!(
            out,
            "{}:{}:{}: {} in {} scored {} (limit {})",
            single_line(&self.path),
            self.line,
            self.column,
            self.rule,
            single_line(&self.symbol),
            self.score,
            self.limit
        )?;
        if let Some(previous) = self.previous_score {
            writeln!(out, "  baseline score: {previous}")?;
        }
        for detail in &self.evidence {
            match detail {
                Detail::Decision {
                    line,
                    column,
                    kind,
                    points,
                    nesting,
                } => writeln!(
                    out,
                    "  {line}:{column} {kind} +{points} (1 decision, {nesting} nesting)"
                )?,
                Detail::Lines { first, last } => {
                    writeln!(out, "  lines {first} through {last} inclusive")?
                }
                Detail::Deepest { line, column } => {
                    writeln!(out, "  {line}:{column} deepest control flow")?
                }
                Detail::Path {
                    line,
                    column,
                    kind,
                    points,
                } => writeln!(out, "  {line}:{column} {kind} +{points}")?,
            }
        }
        Ok(())
    }
}

pub fn list_files(entries: &[Entry]) {
    for entry in entries {
        let path = single_line(&relative_path(&entry.path));
        match entry.outcome {
            Outcome::Parsed(_) => println!("parsed {path}"),
            Outcome::Ignored(reason) => println!("ignored {path} ({reason})"),
            _ => {}
        }
    }
}

fn relative_path(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return ".".into();
    }
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

// A filename or parser message may contain newlines or terminal controls.
fn single_line(text: &str) -> String {
    let mut line = String::new();
    for ch in text.chars() {
        if ch.is_control() {
            line.extend(ch.escape_default());
        } else {
            line.push(ch);
        }
    }
    line
}
