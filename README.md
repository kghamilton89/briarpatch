# Briarpatch

Lightweight PHP code health checks for CI and local development.

Briarpatch aims to catch overly complex, duplicated and unused PHP code in pull
requests. Developers should be able to reproduce every finding locally with
the same analysis engine, project configuration and baseline that CI uses.

**Status** — Early development. This repository's CI builds and checks the Rust
project. The CLI supports `--help` and `--version`. PHP analysis and enforcement
in downstream projects are still in development.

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
