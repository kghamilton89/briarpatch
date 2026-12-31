use super::{Format, Report, single_line};
use crate::symbols::{
    callables::{CallbackValue, FunctionReview, Reference},
    methods::{Method, Operator, Receiver},
    private::{Reachability, Review},
};
use std::collections::{HashMap, HashSet};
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
        if matches!(format, Format::Review) {
            self.write_missing_methods(out)?;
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
        let direct = calls.chain(references).filter_map(|(path, call, kind)| {
            if !call.missing_method {
                return None;
            }
            let (class, prefix) = match (&call.receiver, &call.operator) {
                (Receiver::Current { scope: Some(class) }, _) => (class, "self::"),
                (Receiver::This { scope: Some(class) }, Operator::Nullsafe) => (class, "$this?->"),
                (Receiver::This { scope: Some(class) }, _) => (class, "$this->"),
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
