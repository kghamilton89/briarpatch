use super::{Report, single_line};
use crate::symbols::{
    methods::Method,
    private::{Reachability, Review},
};
use std::io::{self, Write};

impl Report {
    pub(super) fn write_private_methods(&self, out: &mut impl Write) -> io::Result<()> {
        if !self.errors.is_empty() {
            return writeln!(
                out,
                "Private method review withheld because the scan is incomplete."
            );
        }
        let symbols = self
            .symbols
            .as_deref()
            .ok_or_else(|| io::Error::other("Private method review requires a symbol scan."))?;
        let mut candidates = 0;
        let mut uncertain = 0;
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
