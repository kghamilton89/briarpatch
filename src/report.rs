mod baseline;
pub mod defer;
mod exceptions;
mod overview;
mod review;
mod similar;

use crate::{
    composer,
    duplication::{self, Token},
    engine::{Config, Evidence, Finding, Location},
    parser::Analysis,
    project::{self, Entry, Outcome, relative_path},
    symbols::{
        self, ClassUse, Relation, Site, Symbol, callables, files, includes, laravel, methods::Call,
    },
};
use serde::Serialize;
use std::{
    collections::HashSet,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

#[derive(PartialEq)]
pub enum Mode {
    Enforce,
    ReportOnly,
}

#[derive(Clone, Copy)]
pub enum Format {
    Text,
    Json,
    Parse,
    PrivateMethods,
    Review { with_vendor: bool, json: bool },
}

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    status: Status,
    #[serde(skip)]
    dependency_types: usize,
    #[serde(skip)]
    classes: Option<symbols::classes::Review>,
    #[serde(skip)]
    checked: usize,
    #[serde(skip)]
    generated: HashSet<String>,
    #[serde(skip)]
    lines: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    audit: Option<baseline::Audit>,
    parsed: usize,
    ignored: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    excluded: Vec<String>,
    findings: Vec<Violation>,
    errors: Vec<Problem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    symbols: Option<Vec<Symbol>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    class_references: Vec<Site<Relation<ClassUse>>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    file_includes: Vec<Site<includes::Link>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    laravel_routes: Vec<Site<laravel::Route>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    laravel_actions: Vec<Site<laravel::Action>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file_reachability: Option<files::Trace>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    static_calls: Vec<Site<Call>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    instance_calls: Vec<Site<Call>>,
    #[serde(flatten)]
    callables: callables::Evidence,
    #[serde(flatten)]
    composer: composer::Evidence,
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
        Self::from_scan(entries, None)
    }

    // Internal class review also checks for roots but does not trace file reachability.
    pub fn scan_symbols(root: &Path, format: Format, internal: Option<&str>) -> Self {
        match Config::read(root) {
            Ok(config) => Self::scan_project(root, format, config.as_ref(), None, internal),
            Err(message) => Self::config_error(message),
        }
    }

    fn scan_project(
        root: &Path,
        format: Format,
        config: Option<&Config>,
        counts: Option<&mut crate::parser::Declarations>,
        internal: Option<&str>,
    ) -> Self {
        let entry_points = (matches!(format, Format::Json) || internal.is_some())
            .then(|| config.map_or(&[][..], |c| c.entry_points.as_slice()));
        let exclude = config.map_or(&[][..], |c| c.exclude.as_slice());
        // Discovery and lookup must agree on which tree belongs to Composer.
        let mut vendor = None;
        let manifest = composer::manifest(root).and_then(|value| {
            if internal.is_some()
                || matches!(
                    format,
                    Format::Review {
                        with_vendor: true,
                        ..
                    }
                )
            {
                vendor = Some(composer::vendor::directory(value.as_ref())?);
            }
            Ok(value)
        });
        let mut callables = callables::Evidence::default();
        let checks = config.zip(counts);
        let limit = checks
            .as_ref()
            .and_then(|(config, _)| config.max_duplicate_tokens);
        let combined = checks.is_some();
        let mut evidence = internal.map(|_| symbols::classes::Evidence::default());
        if let (Some(index), Ok(Some(value))) = (&mut evidence, &manifest) {
            // Composer scripts and extra metadata can mention callbacks.
            index.observe(&value.to_string());
        }
        let analysis = match checks {
            Some((config, counts)) => Analysis::Combined(&mut callables.hints, config, counts),
            None => Analysis::Symbols(&mut callables.hints, evidence.as_mut()),
        };
        let mut entries = project::scan(root, analysis, exclude, vendor.as_deref().map(Path::new));
        let composer = match manifest.and_then(|value| composer::inspect(value, &entries)) {
            Ok(evidence) => evidence,
            Err(error) => {
                entries.push(Entry {
                    path: "composer.json".into(),
                    outcome: Outcome::Failed(error),
                });
                composer::Evidence::default()
            }
        };
        if composer.requires_laravel
            && let Some(index) = &mut evidence
        {
            for entry in &mut entries {
                if matches!(entry.outcome, Outcome::Ignored(project::BLADE))
                    && let Err(error) = index.read_blade(&root.join(&entry.path))
                {
                    entry.outcome = Outcome::Failed(error.to_string());
                }
            }
        }
        let eager_files = composer.eager_files(true);
        let roots = entry_points.and_then(|paths| {
            match files::roots(&entries, &composer, &eager_files, paths) {
                Ok(roots) => roots,
                Err(message) => {
                    entries.push(Entry {
                        path: "briarpatch.toml".into(),
                        outcome: Outcome::Failed(message),
                    });
                    None
                }
            }
        });
        let classes = internal.zip(evidence).and_then(|(dir, evidence)| {
            let Some(roots) = roots.as_ref() else {
                if entries
                    .iter()
                    .all(|e| matches!(e.outcome, Outcome::Parsed(_) | Outcome::Ignored(_)))
                {
                    entries.push(Entry {
                        path: dir.into(),
                        outcome: Outcome::Failed(
                            "Internal class review requires UTF-8 paths for all parsed files."
                                .into(),
                        ),
                    });
                }
                return None;
            };
            match evidence.review(dir, &entries, &composer, roots) {
                Ok(review) => Some(review),
                Err(message) => {
                    entries.push(Entry {
                        path: dir.into(),
                        outcome: Outcome::Failed(message),
                    });
                    None
                }
            }
        });
        let roots = roots.filter(|_| internal.is_none());
        let review_routes = composer.requires_laravel && matches!(format, Format::Review { .. });
        let inspect_laravel = composer.requires_laravel && roots.is_some();
        let mut laravel = if inspect_laravel {
            laravel::collect(&entries)
        } else {
            laravel::Evidence::default()
        };
        let file_includes = includes::collect(&entries);
        let included = includes::from_autoload(&file_includes, &eager_files);
        let mut symbols = Vec::new();
        let mut class_references = Vec::new();
        let call_count = entries
            .iter()
            .map(|entry| match &entry.outcome {
                Outcome::Parsed(file) => file.calls.len(),
                _ => 0,
            })
            .sum();
        let mut calls = Vec::with_capacity(call_count);
        let mut wrapper_calls = Vec::new();
        for entry in &mut entries {
            if let Outcome::Parsed(file) = &mut entry.outcome {
                let path = relative_path(&entry.path);
                for function in &mut file.functions {
                    if eager_files.contains(path.as_str()) {
                        function
                            .hint
                            .get_or_insert(callables::FunctionReason::AutoloadFile);
                    } else if included.contains(path.as_str()) {
                        function
                            .hint
                            .get_or_insert(callables::FunctionReason::AutoloadInclude);
                    }
                }
                class_references.extend(sites(&path, &mut file.class_references));
                calls.extend(sites(&path, &mut file.calls));
                wrapper_calls.extend(sites(&path, &mut file.wrapper_calls));
                // Custom loaders can build route paths dynamically. Review explicit
                // registrations under routes/ even without a traced entry path.
                if inspect_laravel || (review_routes && path.starts_with("routes/")) {
                    laravel
                        .actions
                        .extend(sites(&path, &mut file.route_actions));
                }
                callables
                    .functions
                    .extend(sites(&path, &mut file.functions));
                callables
                    .function_calls
                    .extend(sites(&path, &mut file.function_calls));
                callables
                    .callable_references
                    .extend(sites(&path, &mut file.references));
                callables
                    .callback_arguments
                    .extend(sites(&path, &mut file.callbacks));
                callables
                    .reflected_methods
                    .extend(sites(&path, &mut file.reflections));
                symbols.extend(
                    std::mem::take(&mut file.types)
                        .into_iter()
                        .map(|declaration| Symbol {
                            path: path.clone(),
                            declaration,
                        }),
                );
            }
        }
        let commands_only = combined
            && !entries.iter().any(|entry| {
                matches!(entry.outcome, Outcome::Parsed(_)) && entry.path.extension().is_some()
            });
        let mut report = Self::assemble(entries, limit, combined);
        report.classes = classes;
        if commands_only && report.errors.is_empty() {
            report.errors.push(Problem::new(
                ".".into(),
                None,
                "No PHP files selected for health checks.".into(),
            ));
            report.status = Status::Incomplete;
        }
        if report.errors.is_empty() {
            symbols::drupal::annotate(&composer, &symbols, &mut callables.functions);
            let types = symbols::resolve(
                &mut symbols,
                &mut class_references,
                &mut calls,
                &mut callables,
                &file_includes,
            );
            laravel.resolve_actions(&symbols, &types, review_routes);
            if inspect_laravel {
                symbols::methods::link_container_calls(
                    &mut calls,
                    &symbols,
                    &types,
                    &callables.functions,
                );
                laravel.collect_commands(&composer, &symbols, &types, &calls);
                laravel.collect_policies(&composer, &symbols, &types);
            }
            wrapper_calls.retain(|site| site.item.plausible(&symbols, &types));
            callables.possible_wrapper_calls = wrapper_calls;
            if let Some(vendor) = vendor
                && matches!(
                    format,
                    Format::Review {
                        with_vendor: true,
                        ..
                    }
                )
            {
                match composer::vendor::link(root, &vendor, &mut symbols, &types) {
                    Ok(count) => {
                        report.dependency_types = count;
                        if count != 0 {
                            symbols::resolve_methods(&symbols, &types, &mut calls, &mut callables);
                        }
                    }
                    Err(message) => {
                        report.status = Status::Incomplete;
                        report.errors.push(Problem::new(vendor, None, message));
                    }
                }
            }
            drop(types);
            report.file_reachability = roots.map(|roots| {
                files::trace(
                    roots,
                    &file_includes,
                    &laravel,
                    &symbols,
                    &class_references,
                    &calls,
                    &callables,
                )
            });
            report.laravel_routes = laravel.routes;
            report.laravel_actions = laravel.actions;
            report.composer = composer;
        }
        report.class_references = class_references;
        report.file_includes = file_includes;
        report.symbols = Some(symbols);
        report.callables = callables;
        // Preserve the order of both lists without allocating a second
        // buffer for instance calls, which dominate large application scans.
        report.static_calls = calls
            .extract_if(.., |site| site.item.operator.is_scoped())
            .collect();
        report.instance_calls = calls;
        report
    }

    pub fn from_scan(entries: Vec<Entry>, duplicate_limit: Option<u32>) -> Self {
        Self::assemble(entries, duplicate_limit, false)
    }

    fn assemble(entries: Vec<Entry>, duplicate_limit: Option<u32>, overview: bool) -> Self {
        // The per-file streams already exist. Allocate the combined stream
        // once so growing it never requires two project-sized buffers.
        let token_count = entries
            .iter()
            .map(|entry| match &entry.outcome {
                Outcome::Parsed(file) => file.tokens.len(),
                _ => 0,
            })
            .sum();
        let mut tokens = Vec::with_capacity(token_count);
        let mut files = Vec::new();
        let mut generated = HashSet::new();
        let mut checked = 0;
        let mut lines = 0;
        let mut parsed = 0;
        let mut ignored = 0;
        let mut excluded = Vec::new();
        let mut findings = Vec::new();
        let mut errors = Vec::new();
        for entry in entries {
            match entry.outcome {
                Outcome::Parsed(file) => {
                    let (items, file_tokens) = (file.findings, file.tokens);
                    if !file_tokens.is_empty() {
                        files.push((tokens.len(), relative_path(&entry.path)));
                        tokens.extend(file_tokens);
                    }
                    if file.generated {
                        generated.insert(relative_path(&entry.path));
                    }
                    checked += file.checked;
                    lines += file.lines;
                    parsed += 1;
                    if !items.is_empty() {
                        let path = relative_path(&entry.path);
                        // Classify before display filters so selecting just length
                        // cannot demote a registration with another violation.
                        let mut registrations = file.route_blocks;
                        if !registrations.is_empty() {
                            for finding in &items {
                                if finding.rule != "function-lines" {
                                    registrations.remove(&finding.location);
                                }
                            }
                        }
                        findings.extend(items.into_iter().map(|f| {
                            let registration = registrations.contains(&f.location);
                            Violation::new(&path, f, registration)
                        }));
                    }
                }
                Outcome::Ignored(reason) => {
                    ignored += 1;
                    if reason == project::EXCLUDED {
                        excluded.push(relative_path(&entry.path));
                    }
                }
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
        if let Some(limit) = duplicate_limit {
            findings.extend(duplicates(&tokens, &files, limit, overview));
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
            dependency_types: 0,
            classes: None,
            checked,
            generated,
            lines,
            audit: None,
            parsed,
            ignored,
            excluded,
            findings,
            errors,
            symbols: None,
            class_references: Vec::new(),
            file_includes: Vec::new(),
            laravel_routes: Vec::new(),
            laravel_actions: Vec::new(),
            file_reachability: None,
            static_calls: Vec::new(),
            instance_calls: Vec::new(),
            callables: callables::Evidence::default(),
            composer: composer::Evidence::default(),
            baseline: None,
            exceptions: Vec::new(),
        }
    }

    pub fn duplicate_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.rule == "duplication")
            .count()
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

        if let Format::Review {
            with_vendor,
            json: true,
        } = format
        {
            return self.write_review_json(out, with_vendor);
        }
        if matches!(format, Format::Review { .. } | Format::PrivateMethods) {
            self.write_review(out, format)?;
        }
        if let Some(audit) = &self.audit {
            writeln!(
                out,
                "Function audit against {} ({} limits). Duplication and advisory review excluded.",
                audit.base, audit.configuration
            )?;
            audit.write_improvements(out)?;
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
        if !self.excluded.is_empty() {
            writeln!(out, "Excluded paths: {}", self.excluded.join(", "))?;
        }
        if let Some(summary) = &self.baseline {
            summary.write(out)?;
        }
        for review in &self.exceptions {
            review.write(out)?;
        }
        if let Format::Text = format {
            if self.errors.is_empty() || !self.findings.is_empty() {
                writeln!(out, "Violations: {}", self.findings.len())?;
            }
            if !self.errors.is_empty() {
                let hint = match self.errors[0].path.as_str() {
                    "Git base" => {
                        "Run audit inside a Git checkout. Use --base with a local commit or run briarpatch for an overview."
                    }
                    "briarpatch.toml" if self.errors[0].message == "missing briarpatch.toml" => {
                        "Run briarpatch for a read-only overview or briarpatch init to create limits."
                    }
                    "briarpatch.toml" => {
                        "Run briarpatch config validate in the project directory and fix the settings."
                    }
                    "briarpatch.baseline.json" => {
                        "Check the saved baseline. Run briarpatch baseline only when adopting a new baseline."
                    }
                    _ => {
                        "Check the directory and inspect the selected files with briarpatch parse . --list."
                    }
                };
                eprintln!("Incomplete scan. {hint}\n{}", crate::cli::GUIDE);
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Violation {
    #[serde(skip)]
    guidance: Option<Box<crate::engine::Guidance>>,
    #[serde(skip)]
    hotspot: Option<Box<crate::engine::Hotspot>>,
    #[serde(skip)]
    shared: Option<std::sync::Arc<Violation>>,
    #[serde(skip)]
    body_ranges: Vec<std::ops::Range<Location>>,
    #[serde(skip)]
    enclosing_symbol: Option<String>,
    #[serde(skip)]
    route_registration: bool,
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
    Copy {
        path: String,
        line: u32,
        column: u32,
        end_line: u32,
        end_column: u32,
    },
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
        #[serde(skip_serializing_if = "Option::is_none")]
        nested_lines: Option<u32>,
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

fn duplicates(
    tokens: &[Token],
    files: &[(usize, String)],
    limit: u32,
    overview: bool,
) -> Vec<Violation> {
    let path = |index| {
        files[files.partition_point(|(start, _)| *start <= index) - 1]
            .1
            .clone()
    };
    let (groups, shared) =
        duplication::detect(tokens, (limit as usize).saturating_add(1), overview);
    let violation = |group: duplication::Group| {
        let first = group.starts[0];
        let (line, column) = tokens[first].start;
        let evidence = group
            .starts
            .into_iter()
            .map(|start| {
                let (line, column) = tokens[start].start;
                let (end_line, end_column) = tokens[start + group.length - 1].end;
                Detail::Copy {
                    path: path(start),
                    line,
                    column,
                    end_line,
                    end_column,
                }
            })
            .collect();
        Violation {
            shared: None,
            guidance: None,
            hotspot: None,
            body_ranges: Vec::new(),
            route_registration: false,
            path: path(first),
            line,
            column,
            rule: "duplication",
            symbol: "<project>".into(),
            enclosing_symbol: None,
            score: group.length as u64,
            previous_score: None,
            limit,
            evidence,
        }
    };
    let mut result: Vec<_> = groups.into_iter().map(violation).collect();
    for family in shared {
        let block = std::sync::Arc::new(violation(family.block));
        for i in family.members {
            result[i].shared = Some(block.clone());
        }
    }
    result
}

impl Violation {
    fn new(path: &str, finding: Finding, route_registration: bool) -> Self {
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
            Evidence::Lines { last, nested_lines } => vec![Detail::Lines {
                first: line,
                last,
                nested_lines: (nested_lines != 0).then_some(nested_lines),
            }],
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
            route_registration,
            shared: None,
            symbol: finding.symbol,
            guidance: finding.guidance,
            hotspot: finding.hotspot,
            body_ranges: finding.body_ranges,
            enclosing_symbol: finding.enclosing_symbol,
            score: finding.score,
            previous_score: None,
            limit: finding.limit,
            evidence,
        }
    }

    fn write_text(&self, out: &mut impl Write) -> io::Result<()> {
        if self.rule == "duplication" {
            writeln!(
                out,
                "{}:{}:{}: duplication across {} copies, {} tokens (limit {})",
                single_line(&self.path),
                self.line,
                self.column,
                self.evidence.len(),
                self.score,
                self.limit
            )?;
        } else {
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
        }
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
                Detail::Copy {
                    path,
                    line,
                    column,
                    end_line,
                    end_column,
                } => writeln!(
                    out,
                    "  copy {}:{line}:{column}-{end_line}:{end_column}",
                    single_line(path)
                )?,
                Detail::Lines {
                    first,
                    last,
                    nested_lines,
                } => {
                    write!(out, "  lines {first} through {last} inclusive")?;
                    if let Some(n) = nested_lines {
                        write!(out, " minus {n} nested callable lines")?;
                    }
                    writeln!(out)?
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
            Outcome::Parsed(..) => println!("parsed {path}"),
            Outcome::Ignored(reason) => println!("ignored {path} ({reason})"),
            _ => {}
        }
    }
}

fn sites<'a, T>(path: &'a str, items: &'a mut Vec<T>) -> impl Iterator<Item = Site<T>> + 'a {
    std::mem::take(items).into_iter().map(move |item| Site {
        path: path.to_owned(),
        item,
    })
}

// A filename or parser message may contain newlines or terminal controls.
pub(crate) fn single_line(text: &str) -> String {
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
