use super::{Format, Problem, Report, single_line};
use crate::symbols::{
    Kind, Link,
    callables::{CallbackValue, FunctionReview, Reference},
    laravel::ActionReview,
    methods::{Lookup, Method, Operator, Receiver, UnindexedParent, Visibility},
    private::{PrivateCaller, Reachability, ReferenceKind, ReferenceSite, Review},
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Write};

// Both renderers consume the same selection, ordering and evidence. Text
// streams directly, while JSON retains only the advisory items and hints.
enum Output<'a, 'report> {
    Text(&'a mut dyn Write),
    Json(&'a mut ReviewJson<'report>),
}

#[derive(Serialize)]
pub(super) struct ReviewJson<'a> {
    schema_version: u32,
    advisory: bool,
    status: &'static str,
    parsed: usize,
    ignored: usize,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub(super) excluded: &'a [String],
    errors: &'a [Problem],
    #[serde(skip_serializing_if = "Option::is_none")]
    dependency_types: Option<usize>,
    pub(super) findings: Vec<Finding<'a>>,
    unindexed_parents: Vec<ParentHint<'a>>,
    possible_file_loads: Vec<FileLoad<'a>>,
    pub(super) uncertain: Option<Uncertain>,
    pub(super) coverage: Option<Coverage<'a>>,
}

#[derive(Default, Serialize)]
struct Outcomes {
    referenced: usize,
    uncertain: usize,
    candidates: usize,
}

impl Outcomes {
    fn total(&self) -> usize {
        self.referenced + self.uncertain + self.candidates
    }
}

#[derive(Default, Serialize)]
struct Unreviewed {
    classes: usize,
    interfaces: usize,
    traits: usize,
    enums: usize,
    public_methods: usize,
    protected_methods: usize,
    private_methods: usize,
    methods_without_body: usize,
}

impl Unreviewed {
    fn record_method(&mut self, method: &Method) {
        if !method.has_body {
            self.methods_without_body += 1;
            return;
        }
        match method.visibility {
            Visibility::Public => self.public_methods += 1,
            Visibility::Protected => self.protected_methods += 1,
            Visibility::Private => self.private_methods += 1,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Coverage<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    classes: Option<&'a crate::symbols::classes::Review>,
    functions: Outcomes,
    private_methods: Outcomes,
    unreviewed: Unreviewed,
}

fn write_blockers(
    out: &mut dyn Write,
    label: &str,
    counts: &crate::symbols::classes::Blockers,
) -> io::Result<()> {
    if counts.is_empty() {
        return Ok(());
    }
    let mut ranked: Vec<_> = counts.iter().collect();
    ranked.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
    write!(out, "    {label}")?;
    for (name, count) in ranked.into_iter().take(3) {
        write!(out, " · {} {count}", name.replace('_', " "))?;
    }
    writeln!(out)
}

fn write_public_method(
    out: &mut dyn Write,
    m: &crate::symbols::classes::PublicLocation,
) -> io::Result<()> {
    writeln!(
        out,
        "    {}::{} · {}:{}:{}",
        single_line(&m.class),
        single_line(&m.name),
        single_line(&m.path),
        m.line,
        m.column
    )
}

fn write_public_names(
    out: &mut dyn Write,
    names: &crate::symbols::classes::PublicNames,
) -> io::Result<()> {
    if names.examined > 0 {
        writeln!(
            out,
            "  Public method names · other mentions {} · withheld {} · declaration alone {}",
            names.other_mentions,
            names.uncertain,
            names.locations.len()
        )?;
        if names.uncertain > 0 {
            for reason in &names.withheld {
                writeln!(out, "    Public method locations withheld · {reason}")?;
            }
        }
        let rows = &names.test_only_references;
        if !rows.is_empty() {
            writeln!(
                out,
                "    Public method calls observed only under tests/ · {}",
                rows.len()
            )?;
            writeln!(
                out,
                "      Check registration and runtime callers before drawing conclusions."
            )?;
            for row in rows.iter().take(5) {
                write_public_method(out, &row.declaration)?;
                write_test_sites(out, &row.references)?;
            }
            if rows.len() > 5 || rows.iter().any(|r| r.references.len() > 1) {
                writeln!(
                    out,
                    "    Use --format json for all methods and reference locations."
                )?;
            }
        }
        if !names.locations.is_empty() {
            writeln!(
                out,
                "    Name evidence only · verify external callers and registration."
            )?;
            for m in names.locations.iter().take(5) {
                write_public_method(out, m)?;
            }
            if names.locations.len() > 5 {
                writeln!(
                    out,
                    "    Showing 5 of {} names. Use --format json for all locations.",
                    names.locations.len()
                )?;
            }
        }
    }
    Ok(())
}

fn write_test_sites(
    out: &mut dyn Write,
    references: &[crate::symbols::classes::TestSite],
) -> io::Result<()> {
    let mut files = references.chunk_by(|a, b| a.path == b.path);
    for sites in files.by_ref().take(3) {
        let first = &sites[0];
        write!(
            out,
            "      ↳ {}:{}:{}",
            single_line(&first.path),
            first.line,
            first.column
        )?;
        if sites.len() > 1 {
            write!(out, "  +{} more", sites.len() - 1)?;
        }
        writeln!(out)?;
    }
    let remaining = files.count();
    if remaining > 0 {
        writeln!(out, "      … {remaining} more")?;
    }
    Ok(())
}

fn write_test_references(
    out: &mut dyn Write,
    rows: &[crate::symbols::classes::TestReferences],
) -> io::Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    writeln!(
        out,
        "  Direct PHP references only under tests/ · {}",
        rows.len()
    )?;
    writeln!(
        out,
        "    Check whether test use is intentional. Runtime callers may be invisible."
    )?;
    for row in rows.iter().take(5) {
        let class = &row.declaration;
        writeln!(
            out,
            "    {}:{}:{}  {}",
            single_line(&class.path),
            class.line,
            class.column,
            single_line(&class.name)
        )?;
        write_test_sites(out, &row.references)?;
    }
    if rows.len() > 5 {
        writeln!(out, "    Showing 5 of {} classes.", rows.len())?;
    }
    if rows.len() > 5 || rows.iter().any(|r| r.references.len() > 1) {
        writeln!(
            out,
            "    Use --format json for all classes and reference locations."
        )?;
    }
    Ok(())
}

impl Coverage<'_> {
    pub(super) fn write(&self, out: &mut dyn Write) -> io::Result<()> {
        writeln!(
            out,
            "  Unused-code review · named functions {} · private methods {}",
            self.functions.total(),
            self.private_methods.total()
        )?;
        if let Some(classes) = self.classes {
            writeln!(
                out,
                "  Internal classes in {} (advisory) · referenced {} · uncertain {} · candidates {}",
                single_line(&classes.directory),
                classes.referenced,
                classes.uncertain,
                classes.candidates
            )?;
            if classes.non_final > 0 {
                writeln!(
                    out,
                    "    Non-final classes included · {}",
                    classes.non_final
                )?;
            }
            if classes.known_callable_calls > 0 {
                writeln!(
                    out,
                    "  Known callable invocations · {}",
                    classes.known_callable_calls
                )?;
            }
            if classes.bounded_method_calls > 0 {
                writeln!(
                    out,
                    "  Calls limited to two literal method names · {}",
                    classes.bounded_method_calls
                )?;
            }
            let calls = &classes.container_calls;
            if calls.bounded + calls.unresolved > 0 {
                writeln!(
                    out,
                    "  Possible container calls · bounded {} · unresolved {}",
                    calls.bounded, calls.unresolved
                )?;
            }
            write_blockers(out, "Top unresolved calls", &classes.lookup_blockers)?;
            if classes.framework_calls > 0 {
                writeln!(
                    out,
                    "  Recognised framework calls · {}",
                    classes.framework_calls
                )?;
            }
            let blade = &classes.blade_templates;
            if blade.bounded + blade.unresolved > 0 {
                writeln!(
                    out,
                    "  Blade templates · bounded {} · unresolved {}",
                    blade.bounded, blade.unresolved
                )?;
            }
            write_blockers(
                out,
                "First unsupported Blade construct",
                &classes.blade_blockers,
            )?;
            write_blockers(out, "Dynamic PHP", &classes.dynamic_blockers)?;
            if !classes.indirect_markers.is_empty() {
                let markers = &classes.indirect_markers;
                write!(
                    out,
                    "    Indirect lookup words · {}",
                    markers[..markers.len().min(3)].join(", ")
                )?;
                if markers.len() > 3 {
                    write!(out, " and {} more", markers.len() - 3)?;
                }
                writeln!(out)?;
            }
            for reason in &classes.withheld {
                writeln!(out, "  Class candidates withheld · {reason}")?;
            }
            if classes.candidates > 0 {
                writeln!(
                    out,
                    "  Verify configuration, discovery and external callers before removal."
                )?;
            }
            write_test_references(out, &classes.test_only_references)?;
            write_public_names(out, &classes.public_methods)?;
        }
        let u = &self.unreviewed;
        let types = u.classes + u.interfaces + u.traits + u.enums;
        if types > 0 || self.classes.is_some() {
            writeln!(
                out,
                "  Outside review · classes {} · interfaces {} · traits {} · enums {}",
                u.classes, u.interfaces, u.traits, u.enums
            )?;
            writeln!(
                out,
                "                 · {} public, {} protected, {} private methods · {} bodyless",
                u.public_methods, u.protected_methods, u.private_methods, u.methods_without_body
            )?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub(super) struct Uncertain {
    pub(super) functions: usize,
    pub(super) private_methods: usize,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Finding<'a> {
    MissingMethod {
        path: &'a str,
        line: u32,
        column: u32,
        class: &'a str,
        name: &'a str,
        origin: String,
    },
    LaravelAction {
        path: &'a str,
        line: u32,
        column: u32,
        class: &'a str,
        name: &'a str,
        reason: &'static str,
    },
    Function {
        path: &'a str,
        line: u32,
        column: u32,
        name: &'a str,
        reason: &'static str,
    },
    Class {
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        non_final: bool,
        path: &'a str,
        line: u32,
        column: u32,
        name: &'a str,
        reason: &'static str,
    },
    PrivateMethod {
        path: &'a str,
        line: u32,
        column: u32,
        class: &'a str,
        name: &'a str,
        reason: PrivateReason,
        private_callers: Vec<Caller<'a>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        possible_wrapper: Option<Wrapper<'a>>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PrivateReason {
    NoReferenceFound,
    OnlySelfReference,
    NoEntryPath,
}

#[derive(Serialize)]
pub(super) struct Caller<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    first_reference: Option<ReferenceSite>,
    name: &'a str,
    line: u32,
    column: u32,
}

#[derive(Serialize)]
pub(super) struct Wrapper<'a> {
    path: &'a str,
    line: u32,
    column: u32,
    wrapper: &'a str,
}

#[derive(Serialize)]
struct ParentHint<'a> {
    path: &'a str,
    line: u32,
    column: u32,
    required_file: &'a str,
    parent: &'a str,
    unresolved_references: usize,
}

#[derive(Serialize)]
struct FileLoad<'a> {
    path: &'a str,
    line: u32,
    column: u32,
    kind: &'static str,
    target: &'a str,
}

impl Report {
    pub(super) fn write_review_json(
        &self,
        out: &mut impl Write,
        with_vendor: bool,
    ) -> io::Result<()> {
        serde_json::to_writer(&mut *out, &self.review_json(with_vendor)?)?;
        writeln!(out)
    }

    pub(super) fn review_json(&self, with_vendor: bool) -> io::Result<ReviewJson<'_>> {
        let complete = self.errors.is_empty();
        let mut review = ReviewJson {
            schema_version: 1,
            advisory: true,
            status: if complete { "complete" } else { "incomplete" },
            parsed: self.parsed,
            ignored: self.ignored,
            excluded: &self.excluded,
            errors: &self.errors,
            dependency_types: (complete && with_vendor).then_some(self.dependency_types),
            findings: Vec::new(),
            unindexed_parents: Vec::new(),
            possible_file_loads: Vec::new(),
            uncertain: None,
            coverage: None,
        };
        if complete {
            self.project_review(&mut Output::Json(&mut review))?;
        }
        Ok(review)
    }

    pub(super) fn write_review(&self, out: &mut impl Write, format: Format) -> io::Result<()> {
        if !self.errors.is_empty() {
            let scope = if matches!(format, Format::PrivateMethods) {
                "Private method"
            } else {
                "Project"
            };
            return writeln!(
                out,
                "{scope} review withheld because the scan is incomplete."
            );
        }
        if let Format::Review { with_vendor, .. } = format {
            if with_vendor {
                writeln!(
                    out,
                    "Composer dependency types loaded: {}",
                    self.dependency_types
                )?;
            }
            return self.project_review(&mut Output::Text(out));
        }
        self.write_private_methods(&mut Output::Text(out))
            .map(|_| ())
    }

    fn project_review<'a>(&'a self, out: &mut Output<'_, 'a>) -> io::Result<()> {
        self.write_missing_methods(out)?;
        self.write_laravel_actions(out)?;
        let functions = self.write_functions(out)?;
        let (private_methods, mut unreviewed) = self.write_private_methods(out)?;
        if let Some(classes) = &self.classes {
            unreviewed.classes -= classes.total();
            for candidate in &classes.locations {
                match out {
                    Output::Json(report) => report.findings.push(Finding::Class {
                        non_final: candidate.non_final,
                        path: &candidate.path,
                        line: candidate.line,
                        column: candidate.column,
                        name: &candidate.name,
                        reason: "no_reference_found",
                    }),
                    Output::Text(out) => writeln!(
                        out,
                        "  {}:{}:{}  {}{} · no class reference found",
                        single_line(&candidate.path),
                        candidate.line,
                        candidate.column,
                        single_line(&candidate.name),
                        if candidate.non_final {
                            " · non-final"
                        } else {
                            ""
                        }
                    )?,
                }
            }
        }
        let coverage = Coverage {
            classes: self.classes.as_ref(),
            functions,
            private_methods,
            unreviewed,
        };
        match out {
            Output::Json(report) => {
                report.uncertain = Some(Uncertain {
                    functions: coverage.functions.uncertain,
                    private_methods: coverage.private_methods.uncertain,
                });
                report.coverage = Some(coverage);
            }
            Output::Text(out) => coverage.write(*out)?,
        }
        Ok(())
    }

    fn write_missing_methods<'a>(&'a self, out: &mut Output<'_, 'a>) -> io::Result<()> {
        let calls = self
            .static_calls
            .iter()
            .chain(&self.instance_calls)
            .map(|site| (&site.path, &site.item, "call"));
        let references = self
            .callables
            .callable_references
            .iter()
            .filter_map(|site| {
                let (Reference::ScopedMethod(call) | Reference::InstanceMethod(call)) = &site.item
                else {
                    return None;
                };
                Some((&site.path, call, "callable"))
            });
        let sites = calls.chain(references);
        let callback_lookups =
            self.callables
                .callback_arguments
                .iter()
                .filter_map(|site| match &site.item.value {
                    CallbackValue::Method { lookup, .. } => Some(*lookup),
                    _ => None,
                });
        self.write_parent_hints(
            out,
            sites
                .clone()
                .map(|(_, call, _)| call.lookup)
                .chain(callback_lookups),
        )?;
        let direct = sites.filter_map(|(path, call, kind)| {
            let class = self.symbols.as_ref()?[call.missing_on?]
                .declaration
                .name
                .as_ref()?;
            let prefix = match (&call.receiver, &call.operator) {
                (Receiver::Named { .. }, Operator::Scoped) => "named static",
                (Receiver::Local { .. }, _) => "local instance",
                (Receiver::Current { .. }, _) => "self::",
                (Receiver::Parent { .. }, _) => "parent::",
                (Receiver::This { .. }, Operator::Nullsafe) => "$this?->",
                (Receiver::This { .. }, _) => "$this->",
                _ => return None,
            };
            Some((
                path,
                call.line,
                call.column,
                class,
                call.name.as_ref()?,
                format!("{prefix} {kind}"),
            ))
        });
        let callbacks = self.callables.callback_arguments.iter().filter_map(|site| {
            let callback = &site.item;
            if !callback.missing_method {
                return None;
            }
            let CallbackValue::Method {
                receiver,
                name: Some(name),
                ..
            } = &callback.value
            else {
                return None;
            };
            let (class, origin) = match receiver {
                Receiver::This { scope: Some(class) } => (class, "$this callback".to_owned()),
                Receiver::Current { scope: Some(class) } => {
                    (class, "current class callback".to_owned())
                }
                Receiver::StaticInstance { name, property } => {
                    (name, format!("self::${property} callback"))
                }
                _ => return None,
            };
            Some((
                &site.path,
                callback.line,
                callback.column,
                class,
                name,
                origin,
            ))
        });
        let mut sites: Vec<_> = direct.chain(callbacks).collect();
        sites.sort_unstable_by_key(|(path, line, column, ..)| (*path, *line, *column));
        for (path, line, column, class, name, origin) in sites {
            match out {
                Output::Json(report) => report.findings.push(Finding::MissingMethod {
                    path,
                    line,
                    column,
                    class,
                    name,
                    origin,
                }),
                Output::Text(out) => writeln!(
                    out,
                    "{}:{line}:{column}: No declaration found for {}::{} ({}).",
                    single_line(path),
                    single_line(class),
                    single_line(name),
                    single_line(&origin)
                )?,
            }
        }
        Ok(())
    }

    fn write_parent_hints<'a>(
        &'a self,
        out: &mut Output<'_, 'a>,
        lookups: impl Iterator<Item = Lookup>,
    ) -> io::Result<()> {
        // External parents are common. Only point to a matching local require
        // in the file that declares the inheritance edge.
        let mut required = HashMap::new();
        for site in &self.file_includes {
            if let Some((stem, path)) = site.item.unindexed_requirement() {
                let key = (&site.path, stem.to_ascii_lowercase());
                // Two different paths with the same basename give no unique lead.
                let first = required.entry(key).or_insert(Some((&site.item, path)));
                if first.is_some_and(|(_, original)| original != path) {
                    *first = None;
                }
            }
        }
        if required.is_empty() {
            return Ok(());
        }
        let mut blocked = HashMap::new();
        for lookup in lookups {
            if let Lookup::UnresolvedRelation {
                parent: Some(UnindexedParent::Project(child)),
            } = lookup
            {
                *blocked.entry(child).or_insert(0usize) += 1;
            }
        }
        let Some(symbols) = &self.symbols else {
            return Ok(());
        };
        // Siblings can share a parent and one require. Emit in source order.
        let mut hints = BTreeMap::new();
        for (child, count) in blocked {
            let symbol = &symbols[child];
            let Some(parent) = symbol
                .declaration
                .relations
                .iter()
                .find(|r| matches!(r.kind, Link::Extends))
                .and_then(|r| r.name.as_deref())
            else {
                continue;
            };
            let short = parent.rsplit('\\').next().unwrap_or(parent);
            if let Some(Some((link, path))) =
                required.get(&(&symbol.path, short.to_ascii_lowercase()))
            {
                let key = (&symbol.path, link.line, link.column, path, parent);
                *hints.entry(key).or_insert(0) += count;
            }
        }
        for ((source, line, column, path, parent), count) in hints {
            match out {
                Output::Json(report) => report.unindexed_parents.push(ParentHint {
                    path: source,
                    line,
                    column,
                    required_file: path,
                    parent,
                    unresolved_references: count,
                }),
                Output::Text(out) => writeln!(
                    out,
                    "{}:{line}:{column}: Check required file {}. Parent {} was not indexed ({count} unresolved method reference{}).",
                    single_line(source),
                    single_line(path),
                    single_line(parent),
                    if count == 1 { "" } else { "s" }
                )?,
            }
        }
        Ok(())
    }

    fn write_laravel_actions<'a>(&'a self, out: &mut Output<'_, 'a>) -> io::Result<()> {
        for site in &self.laravel_actions {
            let action = &site.item;
            let (Some(review), Receiver::Named { name: controller }, Some(method)) =
                (&action.review, &action.receiver, &action.name)
            else {
                continue;
            };
            let (reason, description) = match review {
                ActionReview::Missing => ("missing", "no method declaration found"),
                ActionReview::Unresolved => (
                    "unresolved",
                    "could not verify the method because a parent or trait was unresolved",
                ),
            };
            match out {
                Output::Json(report) => report.findings.push(Finding::LaravelAction {
                    path: &site.path,
                    line: action.line,
                    column: action.column,
                    class: controller,
                    name: method,
                    reason,
                }),
                Output::Text(out) => writeln!(
                    out,
                    "{}:{}:{}: Laravel route to {}::{} — {description}.",
                    single_line(&site.path),
                    action.line,
                    action.column,
                    single_line(controller),
                    single_line(method)
                )?,
            }
        }
        Ok(())
    }

    fn write_functions<'a>(&'a self, out: &mut Output<'_, 'a>) -> io::Result<Outcomes> {
        let mut counts = Outcomes::default();
        let mut candidate_files = HashSet::new();
        for site in &self.callables.functions {
            let function = &site.item;
            match &function.function_review {
                Some(FunctionReview::Referenced) => counts.referenced += 1,
                Some(FunctionReview::Uncertain { .. }) => counts.uncertain += 1,
                Some(FunctionReview::NoReferenceFound) => {
                    counts.candidates += 1;
                    // A lossy filename could match a different file's include.
                    if !site.path.contains(char::REPLACEMENT_CHARACTER) {
                        candidate_files.insert(site.path.as_str());
                    }
                    match out {
                        Output::Json(report) => report.findings.push(Finding::Function {
                            path: &site.path,
                            line: function.line,
                            column: function.column,
                            name: &function.name,
                            reason: "no_reference_found",
                        }),
                        Output::Text(out) => writeln!(
                            out,
                            "{}:{}:{}: {}() — No recognised reference in this scan.",
                            single_line(&site.path),
                            function.line,
                            function.column,
                            single_line(&function.name)
                        )?,
                    }
                }
                None => return Err(io::Error::other("Missing function review.")),
            }
        }
        // A load site applies to the whole file, regardless of how many helpers it declares.
        for site in &self.file_includes {
            let link = &site.item;
            if let Some(target) = link.target()
                && target != site.path
                && candidate_files.contains(target)
            {
                match out {
                    Output::Json(report) => report.possible_file_loads.push(FileLoad {
                        path: &site.path,
                        line: link.line,
                        column: link.column,
                        kind: link.kind,
                        target,
                    }),
                    Output::Text(out) => writeln!(
                        out,
                        "  Possible file load at {}:{}:{} — {} {}",
                        single_line(&site.path),
                        link.line,
                        link.column,
                        link.kind,
                        single_line(target)
                    )?,
                }
            }
        }
        if let Output::Text(out) = out {
            writeln!(
                out,
                "Named functions for review (advisory): {}, uncertain: {}",
                counts.candidates, counts.uncertain
            )?;
            if counts.candidates > 0 {
                writeln!(
                    out,
                    "Check public APIs, dynamic calls and framework hooks before removing functions."
                )?;
            }
        }
        Ok(counts)
    }

    fn write_private_methods<'a>(
        &'a self,
        out: &mut Output<'_, 'a>,
    ) -> io::Result<(Outcomes, Unreviewed)> {
        let symbols = self
            .symbols
            .as_deref()
            .ok_or_else(|| io::Error::other("Private method review requires a symbol scan."))?;
        let mut counts = Outcomes::default();
        // Keep at most one lead per name and argument class, favouring
        // a matching class over a call on an unknown wrapped object.
        let mut wrappers = HashMap::new();
        for site in &self.callables.possible_wrapper_calls {
            let item = &site.item;
            let key = (
                item.name.to_ascii_lowercase(),
                item.argument_class.as_ref().map(|s| s.to_ascii_lowercase()),
            );
            wrappers.entry(key).or_insert(site);
        }
        // Vendor lookup appends dependency declarations to the symbol table.
        // They supply inheritance evidence only. Count project declarations once.
        let mut unreviewed = Unreviewed::default();
        for symbol in &symbols[..symbols.len() - self.dependency_types] {
            let ty = &symbol.declaration;
            match ty.kind {
                Kind::Class => unreviewed.classes += 1,
                Kind::Trait => unreviewed.traits += 1,
                Kind::Interface => unreviewed.interfaces += 1,
                Kind::Enum => unreviewed.enums += 1,
            }
            let methods = &ty.methods;
            for (index, method) in methods.iter().enumerate() {
                let (Some(class), Some(review)) = (&ty.name, &method.private_review) else {
                    unreviewed.record_method(method);
                    continue;
                };
                let callers: &[PrivateCaller] = match review {
                    Review::NoReferenceFound => &[],
                    Review::Referenced {
                        reachability: Reachability::NoEntryPath,
                        private_callers,
                        ..
                    } => private_callers,
                    Review::Uncertain { .. }
                    | Review::Referenced {
                        reachability: Reachability::Uncertain,
                        ..
                    } => {
                        counts.uncertain += 1;
                        continue;
                    }
                    Review::Referenced {
                        reachability: Reachability::EntryPath,
                        ..
                    } => {
                        counts.referenced += 1;
                        continue;
                    }
                };
                counts.candidates += 1;
                let wrapper = if wrappers.is_empty() {
                    None
                } else {
                    let name = method.name.to_ascii_lowercase();
                    wrappers
                        .get(&(name.clone(), Some(class.to_ascii_lowercase())))
                        .or_else(|| wrappers.get(&(name, None)))
                        .map(|site| Wrapper {
                            path: &site.path,
                            line: site.item.line,
                            column: site.item.column,
                            wrapper: &site.item.wrapper,
                        })
                };
                write_candidate(out, &symbol.path, class, methods, index, callers, wrapper)?;
            }
        }
        if let Output::Text(out) = out {
            writeln!(
                out,
                "Private methods for review (advisory): {}, uncertain: {}",
                counts.candidates, counts.uncertain
            )?;
            if counts.candidates > 0 {
                writeln!(
                    out,
                    "Check for naming mistakes, indirect calls and framework hooks before removing code."
                )?;
            }
        }
        Ok((counts, unreviewed))
    }
}

fn write_candidate<'a>(
    out: &mut Output<'_, 'a>,
    path: &'a str,
    class: &'a str,
    methods: &'a [Method],
    index: usize,
    callers: &[PrivateCaller],
    possible_wrapper: Option<Wrapper<'a>>,
) -> io::Result<()> {
    let method = &methods[index];
    let (reason, description) = match callers {
        [] => (PrivateReason::NoReferenceFound, "No recognised reference."),
        [only] if only.method == index => (
            PrivateReason::OnlySelfReference,
            "Only referenced by itself.",
        ),
        _ => (
            PrivateReason::NoEntryPath,
            "No entry path from outside this private chain or cycle.",
        ),
    };
    let callers = callers.iter().map(|caller| {
        let declaration = &methods[caller.method];
        Caller {
            name: &declaration.name,
            line: declaration.line,
            column: declaration.column,
            first_reference: caller.first_reference,
        }
    });
    match out {
        Output::Json(report) => report.findings.push(Finding::PrivateMethod {
            path,
            line: method.line,
            column: method.column,
            class,
            name: &method.name,
            reason,
            private_callers: callers.collect(),
            possible_wrapper,
        }),
        Output::Text(out) => {
            writeln!(
                out,
                "{}:{}:{}: {}::{} — {description}",
                single_line(path),
                method.line,
                method.column,
                single_line(class),
                single_line(&method.name),
            )?;
            for caller in callers {
                write!(
                    out,
                    "  Referenced by {} (declared at {}:{})",
                    single_line(caller.name),
                    caller.line,
                    caller.column
                )?;
                if let Some(site) = caller.first_reference {
                    let kind = match site.kind {
                        ReferenceKind::Call => "call",
                        ReferenceKind::Callable => "callable creation",
                        ReferenceKind::Callback => "callback",
                    };
                    write!(
                        out,
                        " — {kind} at {}:{}:{}",
                        single_line(path),
                        site.line,
                        site.column
                    )?;
                }
                writeln!(out)?;
            }
            if let Some(hint) = possible_wrapper {
                writeln!(
                    out,
                    "  Possible reflection wrapper {} at {}:{}:{} (same method name, target unknown)",
                    single_line(hint.wrapper),
                    single_line(hint.path),
                    hint.line,
                    hint.column
                )?;
            }
        }
    }
    Ok(())
}

impl Finding<'_> {
    pub(super) fn write_context(&self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::MissingMethod { origin, .. } => writeln!(
                out,
                "      Check the {} and inherited methods.",
                single_line(origin)
            ),
            Self::LaravelAction { .. } => writeln!(
                out,
                "      Check the route registration and controller hierarchy."
            ),
            Self::Class { .. } | Self::Function { .. } => writeln!(
                out,
                "      Look for framework hooks, public APIs and template calls."
            ),
            Self::PrivateMethod {
                private_callers,
                possible_wrapper,
                ..
            } => {
                for caller in private_callers {
                    writeln!(
                        out,
                        "      Called by {} at line {}",
                        single_line(caller.name),
                        caller.line
                    )?;
                }
                if let Some(wrapper) = possible_wrapper {
                    writeln!(
                        out,
                        "      Possible wrapper at {}:{}",
                        single_line(wrapper.path),
                        wrapper.line
                    )?;
                }
                Ok(())
            }
        }
    }
}
