mod engine;
mod parser;
mod project;

use engine::{Config, Evidence, Finding};
use project::Outcome;
use std::{env, path::Path, process::ExitCode};

const HELP: &str = "Briarpatch — code health for PHP

Usage: briarpatch check <directory>
       briarpatch parse <directory> [--list]
       briarpatch [OPTIONS]

  check          Apply the limits configured in briarpatch.toml
  parse          Check discovery and PHP parsing only
  --list         Show parsed and ignored paths as well as errors
  -h, --help     Show this help
  -V, --version  Print the version

Development build. Each rule requires an explicit limit.";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => println!("{HELP}"),
        [flag] if flag == "-h" || flag == "--help" => println!("{HELP}"),
        [flag] if flag == "-V" || flag == "--version" => {
            println!("briarpatch {}", env!("CARGO_PKG_VERSION"));
        }
        [command, root] if command == "check" => {
            let root = Path::new(root);
            match Config::load(root) {
                Ok(config) => return run(root, Some(&config), false),
                Err(message) => {
                    eprintln!("briarpatch.toml: {}", single_line(&message));
                    return ExitCode::from(2);
                }
            }
        }
        [command, root] if command == "parse" => return run(Path::new(root), None, false),
        [command, root, flag] if command == "parse" && flag == "--list" => {
            return run(Path::new(root), None, true);
        }
        _ => {
            eprintln!("Unsupported arguments. Run 'briarpatch --help' for available options.");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn run(root: &Path, config: Option<&Config>, list: bool) -> ExitCode {
    let entries = project::scan(root, config);
    let mut violations = 0;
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
            Outcome::Parsed(findings) => {
                violations += findings.len();
                for finding in findings {
                    print_finding(&path, &finding);
                }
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
            Outcome::Diagnostic(error) => {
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
    if config.is_some() {
        println!("Violations: {violations}");
    }
    if parsed == 0 && errors == 0 {
        eprintln!("No PHP files selected.");
    }
    if errors > 0 || parsed == 0 {
        ExitCode::from(2)
    } else if violations > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn print_finding(path: &str, finding: &Finding) {
    let (line, column) = finding.location;
    println!(
        "{path}:{line}:{column}: {} in {} scored {} (limit {})",
        finding.rule,
        single_line(&finding.symbol),
        finding.score,
        finding.limit
    );
    match &finding.evidence {
        Evidence::Conditions(decisions) => {
            for decision in decisions {
                let (line, column) = decision.location;
                println!(
                    "  {line}:{column} {} +{} (1 decision, {} nesting)",
                    decision.kind,
                    decision.points(),
                    decision.nesting
                );
            }
        }
        Evidence::Lines { last } => println!("  lines {line} through {last} inclusive"),
        Evidence::Parameters => {}
        Evidence::Nesting {
            deepest: (line, column),
        } => println!("  {line}:{column} deepest control flow"),
        Evidence::Paths(branches) => {
            println!("  {line}:{column} entry +1");
            for branch in branches {
                let (line, column) = branch.location;
                println!("  {line}:{column} {} +1", branch.kind);
            }
        }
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
