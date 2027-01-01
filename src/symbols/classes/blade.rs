//! Recognise only a closed subset of Blade. Never compile or execute a view.
//! Matching words can veto a candidate but cannot establish a PHP reference.
use super::Evidence;
use std::{fs, io, path::Path};

impl Evidence {
    pub(crate) fn read_blade(&mut self, path: &Path) -> io::Result<()> {
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(io::Error::other("expected a regular Blade template"));
        }
        let bytes = fs::read(path)?;
        match std::str::from_utf8(&bytes) {
            Ok(text) if bounded(text) => {
                self.observe(text);
                self.blade.bounded += 1;
            }
            _ => self.blade.unresolved += 1,
        }
        Ok(())
    }
}

fn bounded(mut text: &str) -> bool {
    while let Some(pos) = text.find(['<', '{', '@']) {
        text = &text[pos..];
        if let Some(after) = text.strip_prefix('<') {
            if after.starts_with('?')
                || ["x-", "x:", "livewire:", "flux:"].iter().any(|prefix| {
                    after
                        .get(..prefix.len())
                        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
                })
            {
                return false;
            }
            text = after;
        } else if let Some(after) = text.strip_prefix("{{") {
            let Some((expr, rest)) = after.split_once("}}") else {
                return false;
            };
            if !simple_echo(expr.trim()) {
                return false;
            }
            text = rest;
        } else if let Some(after) = text.strip_prefix("@inject(") {
            let Some((args, rest)) = after.split_once(')') else {
                return false;
            };
            let Some((var, service)) = args.split_once(',') else {
                return false;
            };
            if !quoted(var).is_some_and(identifier) || !quoted(service).is_some_and(namespaced) {
                return false;
            }
            text = rest;
        } else {
            return false;
        }
    }
    true
}

fn quoted(value: &str) -> Option<&str> {
    value.trim().strip_prefix('\'')?.strip_suffix('\'')
}

fn simple_echo(expr: &str) -> bool {
    if let Some(var) = expr.strip_prefix('$') {
        return identifier(var);
    }
    let value = expr
        .strip_prefix("app(")
        .and_then(|s| s.strip_suffix(')'))
        .map(str::trim)
        .unwrap_or(expr);
    value.strip_suffix("::class").is_some_and(namespaced)
}

fn namespaced(name: &str) -> bool {
    let name = name.strip_prefix('\\').unwrap_or(name);
    name.contains('\\') && name.split('\\').all(identifier)
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && !s.as_bytes()[0].is_ascii_digit()
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
