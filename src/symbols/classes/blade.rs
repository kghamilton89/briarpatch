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
        let result = std::str::from_utf8(&bytes)
            .map_err(|_| "encoding")
            .and_then(|text| {
                check(text)?;
                self.observe(text);
                Ok(())
            });
        match result {
            Ok(()) => self.blade.bounded += 1,
            Err(reason) => *self.blade_blockers.entry(reason).or_default() += 1,
        }
        Ok(())
    }
}

// No expression evaluation. A mismatched closer or unknown branch makes
// the whole view unresolved, even if an earlier branch was understood.
#[derive(PartialEq)]
enum Block {
    If,
    Unless,
    Isset,
    Foreach,
    Section,
    Else,
    UnlessElse,
    IssetElse,
}

type Checked<T> = Result<T, &'static str>;

fn check(mut text: &str) -> Checked<()> {
    let mut stack = Vec::new();
    while let Some(pos) = text.find(['<', '{', '@']) {
        text = &text[pos..];
        if let Some(after) = text.strip_prefix('<') {
            if after.starts_with('?') {
                return Err("php");
            }
            if ["x-", "x:", "livewire:", "flux:"].iter().any(|prefix| {
                after
                    .get(..prefix.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
            }) {
                return Err("component");
            }
            text = after;
        } else if let Some(after) = text.strip_prefix("{{--") {
            let (comment, rest) = after.split_once("--}}").ok_or("malformed")?;
            if comment.contains(['{', '}', '@', '<']) {
                return Err("comment");
            }
            text = rest;
        } else if let Some(after) = text.strip_prefix("{{") {
            let (expr, rest) = after.split_once("}}").ok_or("malformed")?;
            if !simple_echo(expr.trim()) {
                return Err("echo");
            }
            text = rest;
        } else if let Some(after) = text.strip_prefix('@') {
            text = directive(after, &mut stack)?;
        } else if text.starts_with("{!!") {
            return Err("raw_echo");
        } else {
            return Err("brace");
        }
    }
    if stack.is_empty() {
        Ok(())
    } else {
        Err("malformed")
    }
}

fn directive<'a>(text: &'a str, stack: &mut Vec<Block>) -> Checked<&'a str> {
    use Block::*;
    let end = text
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    if (name == "else" || name.starts_with("end")) && rest.trim_start().starts_with('(') {
        return Err("malformed");
    }
    match name {
        "else" => {
            let top = stack.last_mut().ok_or("malformed")?;
            *top = match top {
                If => Else,
                Unless => UnlessElse,
                Isset => IssetElse,
                _ => return Err("malformed"),
            };
            return Ok(rest);
        }
        "endif" | "endunless" | "endisset" | "endforeach" | "endsection" => {
            return match (name, stack.pop()) {
                ("endif", Some(If | Else))
                | ("endunless", Some(Unless | UnlessElse))
                | ("endisset", Some(Isset | IssetElse))
                | ("endforeach", Some(Foreach))
                | ("endsection", Some(Section)) => Ok(rest),
                _ => Err("malformed"),
            };
        }
        "php" => return Err("php"),
        "if" | "elseif" | "unless" | "isset" | "foreach" | "inject" | "section" | "extends"
        | "yield" => {}
        _ => return Err("directive"),
    }
    let (args, tail) = rest
        .trim_start()
        .strip_prefix('(')
        .and_then(|s| s.split_once(')'))
        .ok_or("malformed")?;
    let args = args.trim();
    match name {
        "inject" => {
            let (var, service) = args.split_once(',').ok_or("inject")?;
            if !quoted(var).is_some_and(identifier) || !quoted(service).is_some_and(namespaced) {
                return Err("inject");
            }
        }
        "foreach" => {
            check_loop(args)?;
            stack.push(Foreach);
        }
        "section" | "extends" | "yield" => {
            if check_layout(name, args)? {
                stack.push(Section);
            }
        }
        _ => {
            let condition = if name == "isset" {
                args
            } else {
                args.strip_prefix('!').unwrap_or(args).trim_start()
            };
            if !property(condition) {
                return Err("condition");
            }
            match name {
                "if" => stack.push(If),
                "unless" => stack.push(Unless),
                "isset" => stack.push(Isset),
                "elseif" if stack.last() == Some(&If) => {}
                _ => return Err("malformed"),
            }
        }
    }
    Ok(tail)
}

fn check_loop(args: &str) -> Checked<()> {
    let (source, targets) = args.split_once(" as ").ok_or("loop")?;
    let simple_var = |v: &str| v.trim().strip_prefix('$').is_some_and(identifier);
    let valid = match targets.split_once("=>") {
        Some((key, value)) => simple_var(key) && simple_var(value),
        None => simple_var(targets),
    };
    if valid && property(source.trim()) {
        Ok(())
    } else {
        Err("loop")
    }
}

// A section with an inline value does not open a block.
fn check_layout(name: &str, args: &str) -> Checked<bool> {
    let word = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
    let (key, inline) = match args.split_once(',') {
        Some((key, value)) if name == "section" => {
            let plain = quoted(value).is_some_and(|s| s.bytes().all(|b| b == b' ' || word(b)));
            if !plain && !property(value.trim()) {
                return Err("layout");
            }
            (key, true)
        }
        _ => (args, false),
    };
    if !quoted(key).is_some_and(|s| !s.is_empty() && s.bytes().all(word)) {
        return Err("layout");
    }
    Ok(name == "section" && !inline)
}

// Consume a complete variable path. A dynamic member, offset or call
// anywhere in the chain leaves the expression unresolved.
fn property(expr: &str) -> bool {
    let Some(mut part) = expr.strip_prefix('$') else {
        return false;
    };
    loop {
        let end = part
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(part.len());
        if !identifier(&part[..end]) {
            return false;
        }
        let mut rest = &part[end..];
        while let Some(after) = rest.strip_prefix('[') {
            let Some((key, tail)) = after.split_once(']') else {
                return false;
            };
            let key = key.trim();
            if !(quoted(key).is_some_and(identifier)
                || !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()))
            {
                return false;
            }
            rest = tail;
        }
        let Some(next) = rest.strip_prefix("->").or_else(|| rest.strip_prefix("?->")) else {
            return rest.is_empty();
        };
        part = next;
    }
}

fn quoted(value: &str) -> Option<&str> {
    value.trim().strip_prefix('\'')?.strip_suffix('\'')
}

fn simple_echo(expr: &str) -> bool {
    if property(expr) {
        return true;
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
