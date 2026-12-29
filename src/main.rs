use std::{env, process::ExitCode};

const HELP: &str = "Briarpatch — code health for PHP

Usage: briarpatch [OPTIONS]

Options:
  -h, --help     Show this help
  -V, --version  Print the version

Development build. PHP analysis is not available yet.";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, None) => println!("{HELP}"),
        (Some(flag), None) if flag == "-h" || flag == "--help" => println!("{HELP}"),
        (Some(flag), None) if flag == "-V" || flag == "--version" => {
            println!("briarpatch {}", env!("CARGO_PKG_VERSION"));
        }
        _ => {
            eprintln!("Unsupported arguments. Run 'briarpatch --help' for available options.");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
