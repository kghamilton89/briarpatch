# Briarpatch

Lightweight PHP code health checks for CI and local development.

Briarpatch aims to catch overly complex, duplicated and unused PHP code in pull
requests. Developers should be able to reproduce every finding locally with
the same analysis engine, project configuration and baseline that CI uses.

**Status** — Early development. The CLI discovers and parses PHP files.
Code health rules and configurable limits are still in development.

## First milestone

Run a cognitive complexity check on a sample PHP project in GitHub Actions
and reproduce the result locally from the command line.

- A change within the configured limit passes.
- A new violation fails the check and identifies the file, line, function or
  method, score and limit. The report explains which statements added points.
- A failed analysis returns a distinct error so CI cannot mistake it for a clean scan.

See the [project goals](PROJECT.md), [roadmap](ROADMAP.md),
[architecture proposal](ARCHITECTURE.md) and [risk register](docs/risks.md).

## Build locally

Install [rustup](https://rustup.rs/), then run these commands from the repository root.
Rustup reads the compiler version and components from `rust-toolchain.toml`.

```sh
cargo run --locked -- --help
cargo build --locked --release
./target/release/briarpatch --version
```

## Check project discovery and parsing

Run the development command against a directory. Add `--list` to see each
project-relative path and why an entry was ignored.

```sh
./target/release/briarpatch parse /path/to/project --list
```

- The scanner reads regular `.php` files as UTF-8, including hidden files.
  Extension matching is case-insensitive. It uses the PHP 8.5 grammar
  offline without running PHP or loading the application.
- Inside the supplied directory, it skips symlinks, `.blade.php` templates
  and directories named `.git`, `vendor` or `node_modules`. Each skipped
  directory counts once. Other file types fall outside the scan. The
  scanner does not yet read Composer configuration or Git ignore files.
- The summary goes to standard output. Errors go to standard error. The
  first parser diagnostic for each failed file includes a one-based line
  and UTF-8 byte column when available. Other files are still checked.
- Exit `0` means the parser accepted every selected file. Exit `2` means
  discovery, reading or parsing failed, or no PHP files were selected.
  Successful parsing alone cannot establish that PHP will execute the
  program or that it meets any code health limits.

## Development checks

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## Contributing

Have a PHP example that is difficult to follow? Share a small, anonymised snippet
in an [issue](https://github.com/kghamilton89/briarpatch/issues). Examples where
a tool gives misleading advice are particularly useful. See the
[contributor guide](CONTRIBUTING.md) to get started.

## Licence

Briarpatch is free and open source under the [MIT licence](LICENSE).

See the [parser licence notice](docs/parser-license.txt) for the BSD-licensed
PHP parser, lexer and syntax tree dependencies.
