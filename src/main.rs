mod parser;
mod project;

use project::Outcome;
use std::{env, path::Path, process::ExitCode};

const HELP: &str = "Briarpatch — code health for PHP

Usage: briarpatch parse <directory> [--list]
       briarpatch [OPTIONS]

  parse          Check discovery and PHP parsing only
  --list         Show parsed and ignored paths as well as errors
  -h, --help     Show this help
  -V, --version  Print the version

Development build. Code health rules are not available yet.";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => println!("{HELP}"),
        [flag] if flag == "-h" || flag == "--help" => println!("{HELP}"),
        [flag] if flag == "-V" || flag == "--version" => {
            println!("briarpatch {}", env!("CARGO_PKG_VERSION"));
        }
        [command, root] if command == "parse" => return parse(Path::new(root), false),
        [command, root, flag] if command == "parse" && flag == "--list" => {
            return parse(Path::new(root), true);
        }
        _ => {
            eprintln!("Unsupported arguments. Run 'briarpatch --help' for available options.");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn parse(root: &Path, list: bool) -> ExitCode {
    let entries = project::scan(root);
    let mut parsed = 0;
    let mut ignored = 0;
    let mut errors = 0;
    for entry in entries {
        let path = if entry.path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &entry.path
        };
        let path = display_path(path);
        match entry.outcome {
            Outcome::Parsed => {
                parsed += 1;
                if list {
                    println!("parsed {path}");
                }
            }
            Outcome::Ignored(reason) => {
                ignored += 1;
                if list {
                    println!("ignored {path} ({reason})");
                }
            }
            Outcome::Syntax(error) => {
                errors += 1;
                let message = single_line(&error.message);
                match error.location {
                    Some((line, column)) => eprintln!("{path}:{line}:{column}: {message}"),
                    None => eprintln!("{path}: {message}"),
                }
            }
            Outcome::Failed(message) => {
                errors += 1;
                eprintln!("{path}: {}", single_line(&message));
            }
        }
    }
    println!("PHP files parsed: {parsed}, ignored entries: {ignored}, errors: {errors}");
    if parsed == 0 && errors == 0 {
        eprintln!("No PHP files selected.");
    }
    if errors > 0 || parsed == 0 {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}

fn display_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    single_line(&path.replace(std::path::MAIN_SEPARATOR, "/"))
}

// A filename or parser message may contain newlines or terminal controls.
fn single_line(text: &str) -> String {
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
