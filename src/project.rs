use crate::engine::{Config, Finding};
use crate::parser::{Declarations, Diagnostic, Parser};
use std::fs;
use std::path::{Path, PathBuf};

pub struct Entry {
    pub path: PathBuf,
    pub outcome: Outcome,
}

pub enum Outcome {
    Parsed(Vec<Finding>, Vec<crate::duplication::Token>),
    Ignored(&'static str),
    Diagnostic(Diagnostic),
    Failed(String),
}

pub fn scan(
    root: &Path,
    config: Option<&Config>,
    declarations: Option<&mut Declarations>,
) -> Vec<Entry> {
    let mut parser = Parser::new(declarations);
    let mut results = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(dir) = pending.pop() {
        let entries = match fs::read_dir(root.join(&dir)) {
            Ok(entries) => entries,
            Err(error) => {
                results.push(Entry {
                    path: dir,
                    outcome: Outcome::Failed(error.to_string()),
                });
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    results.push(Entry {
                        path: dir.clone(),
                        outcome: Outcome::Failed(error.to_string()),
                    });
                    continue;
                }
            };
            let path = dir.join(entry.file_name());
            let outcome = match entry.file_type() {
                Err(error) => Outcome::Failed(error.to_string()),
                Ok(kind) if kind.is_symlink() => Outcome::Ignored("symlink"),
                Ok(kind) if kind.is_dir() => {
                    if !matches!(
                        entry.file_name().to_str(),
                        Some(".git" | "vendor" | "node_modules")
                    ) {
                        pending.push(path);
                        continue;
                    }
                    Outcome::Ignored("excluded directory")
                }
                Ok(_) if !has_extension(&path, "php") => continue,
                Ok(kind) if !kind.is_file() => {
                    Outcome::Failed("expected a regular PHP file".into())
                }
                Ok(_) => parse_file(&mut parser, &entry.path(), config),
            };
            results.push(Entry { path, outcome });
        }
    }
    results.sort_by(|a, b| a.path.cmp(&b.path));
    results
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

fn parse_file(parser: &mut Parser, path: &Path, config: Option<&Config>) -> Outcome {
    if path
        .file_stem()
        .is_some_and(|stem| has_extension(Path::new(stem), "blade"))
    {
        return Outcome::Ignored("Blade template");
    }
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    match parser.parse(&source, config) {
        Ok((findings, tokens)) => Outcome::Parsed(findings, tokens),
        Err(error) => Outcome::Diagnostic(error),
    }
}
