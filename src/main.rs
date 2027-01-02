mod cli;
mod composer;
mod duplication;
mod engine;
mod parser;
mod project;
mod report;
mod symbols;

use engine::Config;
use parser::{Analysis, Declarations};
use report::{Format, Mode, Report};
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const HELP: &str = "Briarpatch — code health for PHP

Usage: briarpatch [--exclude PATH] [--top N | --all] [--path PATH] [--rule RULE] [--verbose | --quiet]
       briarpatch [--exclude PATH] [--top N] [--path PATH] [--rule RULE] --format json
       briarpatch --similar [--path PATH] [--exclude PATH] [--top N | --all] [--verbose]
       briarpatch --similar [--exclude PATH] --format json
       briarpatch explain <rule>
       briarpatch config show|validate
       briarpatch config upgrade [--apply]
       briarpatch init [directory] [--dry-run] [--functions-only] [--exclude PATH]
       briarpatch audit [--base <revision>] [--format text|json]
       briarpatch check [directory] [--format text|json] [--report-only] [--baseline]
       briarpatch defer <file:line|symbol> <reason> [--rule RULE] [--until YYYY-MM-DD] [--dry-run]
       briarpatch baseline [directory]
       briarpatch review [directory] [--with-vendor] [--internal-classes DIR] [--format text|json] [--json-report <file>]
       briarpatch parse <directory> [--list|--symbols|--private-methods]
       briarpatch [OPTIONS]

  (no command)       Explore health, duplication and advisory findings without writing files
  --similar          Compare similar named bodies and show differences (experimental)
  --top N            Show N ranked groups (text defaults to 5, JSON to all)
  --all              Show every matching group in text output
  --exclude PATH     Skip a project-relative file or directory in overview or init (repeatable)
  --path PATH        Focus on a project-relative file or directory
  --rule RULE        Focus on one rule. Run briarpatch explain for names
  --verbose          Show evidence for the selected groups
  --quiet            Only print analysis errors
  init               Create starter limits in a new briarpatch.toml
  audit              Check function regressions against a Git revision (default HEAD)
  check              Apply the limits configured in briarpatch.toml
  review             Review missing method references and possibly unused code
  parse              Inspect discovery, parsing and optional type relationships
  defer              Record one reviewed score in briarpatch.toml
  baseline           Record current violations in a new briarpatch.baseline.json
  --baseline         Check for new or worsened violations against that file
  --format           Choose text (default) or JSON for scans, checks, audits and reviews
  --json-report      Save a new JSON file alongside a text review
  --report-only      Show violations without failing a complete check
  --list             Show parsed and ignored paths as well as errors
  --symbols          Write PHP relationships and file paths from entry points as JSON
  --with-vendor      Check inherited methods using installed Composer dependencies
  --internal-classes DIR  Review classes and public method names in a static, application-only directory
  --private-methods  Show private methods to review and their callers (advisory)
  -h, --help         Show this help
  -V, --version      Print the version

Use --help after a command for examples. Start in your project root.
https://briarpatch.dev/docs/";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if let Some(result) = cli::guide(&args) {
        return result;
    }
    match args.as_slice() {
        [] => overview(&args),
        [flag, ..] if flag.as_encoded_bytes().starts_with(b"-") => overview(&args),
        [command, options @ ..] if command == "defer" => {
            match report::defer::run(Path::new("."), options) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => cli::fail(&e),
            }
        }
        [command, options @ ..] if command == "audit" => audit(options),
        [command, args @ ..] if command == "init" || command == "baseline" => {
            let (root, options) = directory(args);
            if command == "init" {
                return init(root, options);
            }
            if !options.is_empty() {
                eprintln!("Expected a single project directory.");
                return ExitCode::from(2);
            }
            baseline(root)
        }
        [command, args @ ..] if command == "check" || command == "review" => {
            let (root, options) = directory(args);
            if command == "check" {
                check(root, options)
            } else {
                review(root, options)
            }
        }
        [command, root] if command == "parse" => parse(Path::new(root), false),
        [command, root, flag] if command == "parse" && flag == "--symbols" => {
            inspect_symbols(Path::new(root), Format::Json)
        }
        [command, root, flag] if command == "parse" && flag == "--private-methods" => {
            inspect_symbols(Path::new(root), Format::PrivateMethods)
        }
        [command, root, flag] if command == "parse" && flag == "--list" => {
            parse(Path::new(root), true)
        }
        _ => {
            eprintln!("Unsupported arguments. Run 'briarpatch --help' for available options.");
            ExitCode::from(2)
        }
    }
}

fn directory(args: &[OsString]) -> (&Path, &[OsString]) {
    match args {
        [root, rest @ ..] if !root.as_encoded_bytes().starts_with(b"-") => (Path::new(root), rest),
        _ => (Path::new("."), args),
    }
}

fn command_hint(root: &Path) -> &'static str {
    let local = if cfg!(windows) {
        r"vendor\bin\briarpatch.bat"
    } else {
        "vendor/bin/briarpatch"
    };
    if root.join(local).is_file() {
        local
    } else {
        "briarpatch"
    }
}

fn init(root: &Path, options: &[OsString]) -> ExitCode {
    let (mut preview, mut functions) = (false, false);
    let mut exclude = Vec::new();
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match option.to_str() {
            Some("--exclude") => match cli::exclusion(options.next().and_then(|v| v.to_str())) {
                Ok(path) if !exclude.contains(&path) => exclude.push(path),
                Ok(_) => (),
                Err(message) => return cli::fail(message),
            },
            Some("--dry-run") if !preview => preview = true,
            Some("--functions-only") if !functions => functions = true,
            _ => {
                return cli::fail(
                    "Use init [directory] [--dry-run] [--functions-only] [--exclude PATH].",
                );
            }
        }
    }
    let mut template = if functions {
        engine::STARTER
            .lines()
            .filter(|l| !l.starts_with("max_duplicate_tokens") && !l.starts_with("# Duplication"))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        engine::STARTER.to_owned()
    };
    if !exclude.is_empty() {
        // Validated paths contain no controls or backslashes. JSON string
        // quoting also escapes embedded double quotes in TOML basic strings.
        let paths = serde_json::to_string(&exclude).expect("serializing paths");
        template.push_str(&format!("\nexclude = {paths}\n"));
    }
    if preview {
        print!("{template}");
        return ExitCode::SUCCESS;
    }
    let path = root.join("briarpatch.toml");
    match std::fs::File::create_new(&path).and_then(|mut f| f.write_all(template.as_bytes())) {
        Ok(()) => {
            println!(
                "Created {}. Review the limits, then run {} check --report-only in that directory.",
                path.display(),
                command_hint(root)
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Could not create {}: {error}", path.display());
            if error.kind() == io::ErrorKind::AlreadyExists {
                eprintln!(
                    "Your settings are unchanged. Run {} config show to inspect them.",
                    command_hint(root)
                );
            }
            ExitCode::from(2)
        }
    }
}

fn overview(args: &[OsString]) -> ExitCode {
    let options = match cli::Options::parse(args) {
        Ok(options) => options,
        Err(message) => return cli::fail(message),
    };
    let mut out = io::BufWriter::new(io::stdout().lock());
    match Report::overview(Path::new("."), &options, &mut out)
        .and_then(|code| out.flush().map(|_| code))
    {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Could not write overview: {error}");
            ExitCode::from(2)
        }
    }
}

fn output_format(value: Option<&OsString>) -> Result<Format, ExitCode> {
    match value.and_then(|value| value.to_str()) {
        Some("text") => Ok(Format::Text),
        Some("json") => Ok(Format::Json),
        _ => {
            eprintln!("Expected --format text or --format json.");
            Err(ExitCode::from(2))
        }
    }
}

fn review(root: &Path, options: &[OsString]) -> ExitCode {
    let mut format = None;
    let mut with_vendor = false;
    let mut internal = None;
    let mut json_report = None;
    let mut args = options.iter();
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--internal-classes") if internal.is_none() => {
                let Some(dir) = args
                    .next()
                    .and_then(|v| v.to_str())
                    .filter(|s| !s.starts_with('-') && crate::engine::exact_path(s))
                else {
                    eprintln!("Expected a project-relative directory after --internal-classes.");
                    return ExitCode::from(2);
                };
                internal = Some(dir);
            }
            Some("--with-vendor") if !with_vendor => with_vendor = true,
            Some("--json-report") if json_report.is_none() => {
                let Some(file) = args
                    .next()
                    .filter(|v| !v.is_empty() && !v.as_encoded_bytes().starts_with(b"-"))
                else {
                    eprintln!("Expected a new file path after --json-report.");
                    return ExitCode::from(2);
                };
                json_report = Some(Path::new(file));
            }
            Some("--format") if format.is_none() => {
                format = match output_format(args.next()) {
                    Ok(value) => Some(value),
                    Err(code) => return code,
                };
            }
            _ => {
                eprintln!("Unknown or repeated review option. Run 'briarpatch --help'.");
                return ExitCode::from(2);
            }
        }
    }
    let json = matches!(format, Some(Format::Json));
    if json && json_report.is_some() {
        eprintln!("Use --json-report with text output only.");
        return ExitCode::from(2);
    }
    let format = Format::Review { with_vendor, json };
    let report = Report::scan_symbols(root, format, internal);
    if let Some(path) = json_report
        && let Err(error) = save_review(&report, path, with_vendor)
    {
        eprintln!("Could not save JSON review: {error}");
        return ExitCode::from(2);
    }
    write_report(report, format, Mode::Enforce)
}

fn save_review(report: &Report, path: &Path, with_vendor: bool) -> io::Result<()> {
    let mut out = io::BufWriter::new(std::fs::File::create_new(path)?);
    report.write(
        &mut out,
        Format::Review {
            with_vendor,
            json: true,
        },
    )?;
    out.flush()
}

fn check(root: &Path, options: &[OsString]) -> ExitCode {
    let mut format = None;
    let mut mode = Mode::Enforce;
    let mut baseline = false;
    let mut args = options.iter();
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--baseline") if !baseline => baseline = true,
            Some("--report-only") if mode == Mode::Enforce => mode = Mode::ReportOnly,
            Some("--format") if format.is_none() => {
                format = match output_format(args.next()) {
                    Ok(value) => Some(value),
                    Err(code) => return code,
                };
            }
            _ => {
                eprintln!("Unknown or repeated check option. Run 'briarpatch --help'.");
                return ExitCode::from(2);
            }
        }
    }

    let format = format.unwrap_or(Format::Text);
    let config = match Config::load(root) {
        Ok(config) => config,
        Err(message) => return write_report(Report::config_error(message), format, mode),
    };
    let mut counts = Declarations::default();
    let track = baseline || !config.exceptions.is_empty();
    let mut report = Report::from_scan(
        project::scan(
            root,
            Analysis::Check(&config, track.then_some(&mut counts)),
            &config.exclude,
            None,
        ),
        config.max_duplicate_tokens,
    );
    if baseline {
        report.apply_baseline(root, &counts, &config.exceptions);
    }
    report.apply_exceptions(config.exceptions, &counts);
    write_report(report, format, mode)
}

fn baseline(root: &Path) -> ExitCode {
    let config = match Config::load(root) {
        Ok(config) => config,
        Err(message) => {
            return write_report(Report::config_error(message), Format::Text, Mode::Enforce);
        }
    };
    let mut counts = Declarations::default();
    let report = Report::from_scan(
        project::scan(
            root,
            Analysis::Check(&config, Some(&mut counts)),
            &config.exclude,
            None,
        ),
        config.max_duplicate_tokens,
    );
    match report.save_baseline(root, &counts, &config.exceptions) {
        Ok(None) => write_report(report, Format::Text, Mode::Enforce),
        Ok(Some(count)) => {
            println!("Recorded {count} function findings in briarpatch.baseline.json");
            if config.max_duplicate_tokens.is_some() {
                let n = report.duplicate_count();
                eprintln!("Baselines cover functions only. Duplicate groups still enforced: {n}.");
                if n > 0 {
                    eprintln!(
                        "These duplicates will fail check --baseline. Preview with {} check --baseline --report-only or remove max_duplicate_tokens from briarpatch.toml.",
                        command_hint(root)
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Could not create briarpatch.baseline.json: {error}");
            ExitCode::from(2)
        }
    }
}

fn parse(root: &Path, list: bool) -> ExitCode {
    let config = match Config::read(root) {
        Ok(config) => config,
        Err(message) => {
            return write_report(Report::config_error(message), Format::Parse, Mode::Enforce);
        }
    };
    let exclude = config.as_ref().map_or(&[][..], |c| c.exclude.as_slice());
    let entries = project::scan(root, Analysis::Parse, exclude, None);
    if list {
        report::list_files(&entries);
    }
    write_report(Report::from_entries(entries), Format::Parse, Mode::Enforce)
}

fn inspect_symbols(root: &Path, format: Format) -> ExitCode {
    write_report(
        Report::scan_symbols(root, format, None),
        format,
        Mode::Enforce,
    )
}

fn write_report(report: Report, format: Format, mode: Mode) -> ExitCode {
    let mut out = io::BufWriter::new(io::stdout().lock());
    let result = report.write(&mut out, format);
    if let Err(error) = result.and_then(|_| out.flush()) {
        eprintln!("Could not write report: {error}");
        return ExitCode::from(2);
    }
    report.exit_code(mode)
}

fn audit(options: &[OsString]) -> ExitCode {
    let mut base = None;
    let mut format = None;
    let mut args = options.iter();
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--base") if base.is_none() => {
                let Some(value) = args
                    .next()
                    .and_then(|v| v.to_str())
                    .filter(|v| !v.is_empty() && !v.starts_with('-'))
                else {
                    eprintln!("Expected a Git revision after --base.");
                    return ExitCode::from(2);
                };
                base = Some(value);
            }
            Some("--format") if format.is_none() => {
                format = match output_format(args.next()) {
                    Ok(value) => Some(value),
                    Err(code) => return code,
                };
            }
            _ => {
                eprintln!("Unknown or repeated audit option. Run 'briarpatch --help'.");
                return ExitCode::from(2);
            }
        }
    }
    write_report(
        Report::audit(base.unwrap_or("HEAD")),
        format.unwrap_or(Format::Text),
        Mode::Enforce,
    )
}
