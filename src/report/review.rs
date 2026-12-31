use super::{Format, Report, single_line};
use crate::symbols::{
    Link,
    callables::{CallbackValue, FunctionReview, Reference},
    laravel::ActionReview,
    methods::{Lookup, Method, Operator, Receiver, UnindexedParent},
    private::{Reachability, Review},
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Write};

impl Report {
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
        if let Format::Review { with_vendor } = format {
            if with_vendor {
                writeln!(
                    out,
                    "Composer dependency types loaded: {}",
                    self.dependency_types
                )?;
            }
            self.write_missing_methods(out)?;
            self.write_laravel_actions(out)?;
            self.write_functions(out)?;
        }
        self.write_private_methods(out)
    }

    fn write_missing_methods(&self, out: &mut impl Write) -> io::Result<()> {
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
            writeln!(
                out,
                "{}:{line}:{column}: No declaration found for {}::{} ({}).",
                single_line(path),
                single_line(class),
                single_line(name),
                single_line(&origin)
            )?;
        }
        Ok(())
    }

    fn write_parent_hints(
        &self,
        out: &mut impl Write,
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
            writeln!(
                out,
                "{}:{line}:{column}: Check required file {}. Parent {} was not indexed ({count} unresolved method reference{}).",
                single_line(source),
                single_line(path),
                single_line(parent),
                if count == 1 { "" } else { "s" }
            )?;
        }
        Ok(())
    }

    fn write_laravel_actions(&self, out: &mut impl Write) -> io::Result<()> {
        for site in &self.laravel_actions {
            let action = &site.item;
            let (Some(review), Receiver::Named { name: controller }, Some(method)) =
                (&action.review, &action.receiver, &action.name)
            else {
                continue;
            };
            let reason = match review {
                ActionReview::Missing => "no method declaration found",
                ActionReview::Unresolved => {
                    "could not verify the method because a parent or trait was unresolved"
                }
            };
            writeln!(
                out,
                "{}:{}:{}: Laravel route to {}::{} — {reason}.",
                single_line(&site.path),
                action.line,
                action.column,
                single_line(controller),
                single_line(method)
            )?;
        }
        Ok(())
    }

    fn write_functions(&self, out: &mut impl Write) -> io::Result<()> {
        let mut candidates = 0;
        let mut uncertain = 0;
        let mut candidate_files = HashSet::new();
        for site in &self.callables.functions {
            let function = &site.item;
            match &function.function_review {
                Some(FunctionReview::Referenced) => continue,
                Some(FunctionReview::Uncertain { .. }) => uncertain += 1,
                Some(FunctionReview::NoReferenceFound) => {
                    candidates += 1;
                    // A lossy filename could match a different file's include.
                    if !site.path.contains(char::REPLACEMENT_CHARACTER) {
                        candidate_files.insert(site.path.as_str());
                    }
                    writeln!(
                        out,
                        "{}:{}:{}: {}() — No recognised reference in this scan.",
                        single_line(&site.path),
                        function.line,
                        function.column,
                        single_line(&function.name)
                    )?;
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
                writeln!(
                    out,
                    "  Possible file load at {}:{}:{} — {} {}",
                    single_line(&site.path),
                    link.line,
                    link.column,
                    link.kind,
                    single_line(target)
                )?;
            }
        }
        writeln!(
            out,
            "Named functions for review (advisory): {candidates}, uncertain: {uncertain}"
        )?;
        if candidates > 0 {
            writeln!(
                out,
                "Check public APIs, dynamic calls and framework hooks before removing functions."
            )?;
        }
        Ok(())
    }

    fn write_private_methods(&self, out: &mut impl Write) -> io::Result<()> {
        let symbols = self
            .symbols
            .as_deref()
            .ok_or_else(|| io::Error::other("Private method review requires a symbol scan."))?;
        let mut candidates = 0;
        let mut uncertain = 0;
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
        for symbol in symbols {
            let Some(class) = &symbol.declaration.name else {
                continue;
            };
            let methods = &symbol.declaration.methods;
            for (index, method) in methods.iter().enumerate() {
                let Some(review) = &method.private_review else {
                    continue;
                };
                let callers: &[usize] = match review {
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
                        uncertain += 1;
                        continue;
                    }
                    Review::Referenced {
                        reachability: Reachability::EntryPath,
                        ..
                    } => continue,
                };
                candidates += 1;
                write_candidate(out, &symbol.path, class, methods, index, callers)?;
                if !wrappers.is_empty() {
                    let name = method.name.to_ascii_lowercase();
                    if let Some(site) = wrappers
                        .get(&(name.clone(), Some(class.to_ascii_lowercase())))
                        .or_else(|| wrappers.get(&(name, None)))
                    {
                        writeln!(
                            out,
                            "  Possible reflection wrapper {} at {}:{}:{} (same method name, target unknown)",
                            single_line(&site.item.wrapper),
                            single_line(&site.path),
                            site.item.line,
                            site.item.column
                        )?;
                    }
                }
            }
        }
        writeln!(
            out,
            "Private methods for review (advisory): {candidates}, uncertain: {uncertain}"
        )?;
        if candidates > 0 {
            writeln!(
                out,
                "Check for naming mistakes, indirect calls and framework hooks before removing code."
            )?;
        }
        Ok(())
    }
}

fn write_candidate(
    out: &mut impl Write,
    path: &str,
    class: &str,
    methods: &[Method],
    index: usize,
    callers: &[usize],
) -> io::Result<()> {
    let method = &methods[index];
    write!(
        out,
        "{}:{}:{}: {}::{} — ",
        single_line(path),
        method.line,
        method.column,
        single_line(class),
        single_line(&method.name),
    )?;
    match callers {
        [] => return writeln!(out, "No recognised reference."),
        [only] if *only == index => return writeln!(out, "Only referenced by itself."),
        _ => writeln!(
            out,
            "No entry path from outside this private chain or cycle."
        )?,
    }
    for &caller in callers {
        let caller = &methods[caller];
        writeln!(
            out,
            "  Referenced by {} (declared at {}:{})",
            single_line(&caller.name),
            caller.line,
            caller.column
        )?;
    }
    Ok(())
}
