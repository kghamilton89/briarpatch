pub mod revision;
use crate::parser::{Analysis, Diagnostic, Parsed, Parser};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

const PHPSTAN_CACHE: &str = "storage/framework/cache/phpstan";
const COMMAND_HEADER_BYTES: usize = 256;

pub struct Entry {
    pub path: PathBuf,
    pub outcome: Outcome,
}

pub enum Outcome {
    Parsed(Box<Parsed>),
    Ignored(&'static str),
    Diagnostic(Diagnostic),
    Failed(String),
}

pub const DEPENDENCY_DIR: &str = "excluded directory";
pub const BLADE: &str = "Blade template";
pub const EXCLUDED: &str = "project exclusion";

pub fn scan(
    root: &Path,
    analysis: Analysis<'_>,
    exclude: &[String],
    vendor: Option<&Path>,
) -> Vec<Entry> {
    let symbols = matches!(analysis, Analysis::Symbols(..) | Analysis::Combined(..));
    let mut parser = Parser::new(analysis);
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
                // Prune before opening files or descending into a directory.
                Ok(_) if exclude.iter().any(|item| path == Path::new(item)) => {
                    Outcome::Ignored(EXCLUDED)
                }
                Ok(kind) if kind.is_dir() => {
                    if path != Path::new(PHPSTAN_CACHE)
                        && Some(path.as_path()) != vendor
                        && !matches!(
                            entry.file_name().to_str(),
                            Some(".git" | "vendor" | "node_modules")
                        )
                    {
                        pending.push(path);
                        continue;
                    }
                    Outcome::Ignored(DEPENDENCY_DIR)
                }
                Ok(kind) if !has_extension(&path, "php") => {
                    if !symbols
                        || !kind.is_file()
                        || path.extension().is_some()
                        || entry.file_name().as_encoded_bytes().starts_with(b".")
                    {
                        continue;
                    }
                    match read_command(&mut parser, &entry.path()) {
                        Ok(Some(outcome)) => outcome,
                        Ok(None) => continue,
                        Err(error) => Outcome::Failed(error.to_string()),
                    }
                }
                Ok(kind) if !kind.is_file() => {
                    Outcome::Failed("expected a regular PHP file".into())
                }
                Ok(_) => parse_file(&mut parser, root, &path),
            };
            results.push(Entry { path, outcome });
        }
    }
    results.sort_by(|a, b| a.path.cmp(&b.path));
    results
}

// Extensionless PHP commands can be the only callers of shared helpers.
// Probe only a bounded header before reading source, never run the command.
fn read_command(parser: &mut Parser, path: &Path) -> std::io::Result<Option<Outcome>> {
    let mut file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(COMMAND_HEADER_BYTES as u64)
        .read_to_end(&mut bytes)?;
    if !php_header(&bytes) {
        return Ok(None);
    }
    // A packaged command can have a PHP stub followed by a large binary archive.
    if !bytes.contains(&0) {
        BufReader::new(file).read_until(0, &mut bytes)?;
    }
    if bytes.contains(&0) {
        return Ok(Some(Outcome::Ignored("binary PHP command")));
    }
    Ok(Some(parsed_source(parser, &bytes, true, path)))
}

fn php_header(prefix: &[u8]) -> bool {
    let Some(end) = prefix.iter().position(|&b| b == b'\n') else {
        return false;
    };
    if !prefix[end + 1..].starts_with(b"<?php") {
        return false;
    }
    let Some(line) = std::str::from_utf8(&prefix[..end])
        .ok()
        .and_then(|s| s.strip_prefix("#!"))
    else {
        return false;
    };
    let mut words = line.split_ascii_whitespace();
    match words.next().and_then(|word| word.rsplit('/').next()) {
        Some("php") => true,
        Some("env") => words.next() == Some("php"),
        _ => false,
    }
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

fn is_blade(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|stem| has_extension(Path::new(stem), "blade"))
}

fn parse_file(parser: &mut Parser, root: &Path, path: &Path) -> Outcome {
    if is_blade(path) {
        return Outcome::Ignored(BLADE);
    }
    let source = match fs::read(root.join(path)) {
        Ok(source) => source,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    parse_source(parser, &source, path)
}

fn parse_source(parser: &mut Parser, source: &[u8], path: &Path) -> Outcome {
    parsed_source(parser, source, false, path)
}

fn parsed_source(parser: &mut Parser, source: &[u8], command: bool, path: &Path) -> Outcome {
    match parser.parse_file(source, command, path) {
        Ok(mut file) => {
            file.php_command = source.starts_with(b"#!")
                && php_header(&source[..source.len().min(COMMAND_HEADER_BYTES)]);
            Outcome::Parsed(Box::new(file))
        }
        Err(error) => Outcome::Diagnostic(error),
    }
}

pub fn relative_path(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return ".".into();
    }
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}
