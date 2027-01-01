//! Record a single, measured function exception without rewriting project settings.
use super::{Report, Violation, baseline, single_line};
use crate::{
    engine::{Config, STARTER, deadline, named_symbol},
    parser::{Analysis, Declarations},
    project,
};
use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::{Read, Write},
    path::Path,
    time::SystemTime,
};

const USAGE: &str =
    "Use defer <file:line|symbol> \"reason\" [--rule RULE] [--until YYYY-MM-DD] [--dry-run].";

struct Request<'a> {
    target: &'a str,
    reason: &'a str,
    rule: Option<&'a str>,
    until: Option<&'a str>,
    preview: bool,
}

impl<'a> Request<'a> {
    fn parse(args: &'a [OsString]) -> Result<Self, String> {
        let mut args = args.iter().map(|arg| arg.to_str().ok_or(USAGE));
        let target = args.next().ok_or(USAGE)??;
        let reason = args.next().ok_or(USAGE)??.trim();
        if target.is_empty() || reason.is_empty() || reason.starts_with("--") {
            return Err(USAGE.into());
        }
        let mut req = Self {
            target,
            reason,
            rule: None,
            until: None,
            preview: false,
        };
        while let Some(flag) = args.next() {
            match flag? {
                "--dry-run" if !req.preview => req.preview = true,
                "--rule" if req.rule.is_none() => req.rule = Some(args.next().ok_or(USAGE)??),
                "--until" if req.until.is_none() => {
                    let date = args.next().ok_or(USAGE)??;
                    if deadline(date)? <= SystemTime::now() {
                        return Err("Choose a future --until date (UTC).".into());
                    }
                    req.until = Some(date);
                }
                _ => return Err(USAGE.into()),
            }
        }
        Ok(req)
    }

    fn select<'b>(
        &self,
        report: &'b Report,
        counts: &Declarations,
    ) -> Result<&'b Violation, String> {
        if !report.errors.is_empty() {
            return Err(
                "Scan incomplete. Run briarpatch check or the overview to inspect errors.".into(),
            );
        }
        let split_number = |value: &'a str| {
            let (prefix, number) = value.rsplit_once(':')?;
            Some((prefix, number.parse::<u32>().ok()?))
        };
        let location = split_number(self.target.trim_end_matches(':')).map(|(prefix, last)| {
            let (path, line, column) = match split_number(prefix) {
                Some((path, line)) => (path, line, Some(last)),
                None => (prefix, last, None),
            };
            (
                path.trim_start_matches("./").replace('\\', "/"),
                line,
                column,
            )
        });
        let hits: Vec<_> = report
            .findings
            .iter()
            .filter(|f| {
                self.rule.is_none_or(|r| r == f.rule)
                    && location.as_ref().map_or_else(
                        || f.symbol.eq_ignore_ascii_case(self.target),
                        |(path, line, column)| {
                            *path == f.path
                                && *line == f.line
                                && column.is_none_or(|c| c == f.column)
                        },
                    )
            })
            .collect();
        let f = match hits.as_slice() {
            [] => return Err("No matching function finding. Use the declaration file:line or fully qualified symbol from the current report.".into()),
            [f] => *f,
            _ if hits.iter().all(|f| f.symbol == hits[0].symbol) => {
                let rules = hits.iter().map(|f| f.rule).collect::<Vec<_>>().join(", ");
                return Err(format!("Choose one rule with --rule followed by one of {rules}."));
            }
            _ => return Err("Multiple declarations match. Use a fully qualified symbol.".into()),
        };
        if !named_symbol(&f.symbol) || counts.count(&f.symbol) != 1 {
            return Err("Only uniquely named functions and methods can be deferred.".into());
        }
        Ok(f)
    }

    fn table(&self, f: &Violation) -> String {
        // JSON string escaping is valid for TOML basic strings except raw DEL.
        let quote = |s: &str| {
            serde_json::to_string(s)
                .unwrap()
                .replace('\u{7f}', "\\u007f")
        };
        let mut table = format!(
            "\n\n[[exceptions]]\nsymbol = {}\nrule = \"{}\"\nmax_score = {}\nreason = {}\n",
            quote(&f.symbol),
            f.rule,
            f.score,
            quote(self.reason)
        );
        if let Some(date) = self.until {
            table.push_str(&format!("until = \"{date}\"\n"));
        }
        table
    }
}

pub fn run(root: &Path, args: &[OsString]) -> Result<(), String> {
    let request = Request::parse(args)?;
    let original = Config::read_text(root)?;
    let mut config = Config::parse(original.as_deref().unwrap_or(STARTER))?;
    config.max_duplicate_tokens = None;
    let mut counts = Declarations::default();
    let report = Report::from_entries(project::scan(
        root,
        Analysis::Check(&config, Some(&mut counts)),
        &config.exclude,
        None,
    ));
    let finding = request.select(&report, &counts)?;
    if config
        .exceptions
        .iter()
        .any(|e| e.rule == finding.rule && e.symbol.eq_ignore_ascii_case(&finding.symbol))
    {
        return Err("Already reviewed. Edit the existing exception in briarpatch.toml to change its ceiling or date.".into());
    }
    let table = request.table(finding);
    let prefix = original
        .as_deref()
        .unwrap_or(STARTER.trim_end_matches('\n'));
    let next = format!("{prefix}{table}");
    let checked = Config::parse(&next)?;
    baseline::validate_existing(root, &checked.exceptions)?;
    if request.preview {
        print!("{}", if original.is_some() { &table } else { &next });
        return Ok(());
    }
    let path = root.join("briarpatch.toml");
    if let Some(text) = original {
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        file.try_lock().map_err(|e| e.to_string())?;
        let mut current = String::new();
        file.read_to_string(&mut current)
            .map_err(|e| e.to_string())?;
        if current != text || !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err("briarpatch.toml changed during the scan. Retry the command.".into());
        }
        file.write_all(table.as_bytes())
            .map_err(|e| e.to_string())?;
    } else {
        std::fs::File::create_new(path)
            .and_then(|mut file| file.write_all(next.as_bytes()))
            .map_err(|e| e.to_string())?;
        println!("Created briarpatch.toml with starter settings.");
    }
    println!(
        "Deferred {} in {} up to {}{} in briarpatch.toml.",
        finding.rule,
        single_line(&finding.symbol),
        finding.score,
        checked.exceptions.last().unwrap().until_label()
    );
    Ok(())
}
