mod engine;
mod parser;
mod project;
mod report;

use engine::Config;
use report::{Format, Report};
use std::{
    env,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const HELP: &str = "Briarpatch — code health for PHP

Usage: briarpatch check <directory> [--format text|json]
       briarpatch parse <directory> [--list]
       briarpatch [OPTIONS]

  check          Apply the limits configured in briarpatch.toml
  parse          Check discovery and PHP parsing only
  --format       Write a text (default) or JSON check report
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
        [command, root] if command == "check" => return check(Path::new(root), Format::Text),
        [command, root, flag, format]
            if command == "check"
                && flag == "--format"
                && (format == "text" || format == "json") =>
        {
            let format = if format == "json" {
                Format::Json
            } else {
                Format::Text
            };
            return check(Path::new(root), format);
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

fn check(root: &Path, format: Format) -> ExitCode {
    let report = match Config::load(root) {
        Ok(config) => Report::from_entries(project::scan(root, Some(&config))),
        Err(message) => Report::config_error(message),
    };
    write_report(report, format)
}

fn parse(root: &Path, list: bool) -> ExitCode {
    let entries = project::scan(root, None);
    if list {
        report::list_files(&entries);
    }
    write_report(Report::from_entries(entries), Format::Parse)
}

fn write_report(report: Report, format: Format) -> ExitCode {
    let mut out = io::BufWriter::new(io::stdout().lock());
    let result = report.write(&mut out, format);
    if let Err(error) = result.and_then(|_| out.flush()) {
        eprintln!("Could not write report: {error}");
        return ExitCode::from(2);
    }
    report.exit_code()
}
