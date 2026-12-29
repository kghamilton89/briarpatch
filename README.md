# Briarpatch

A lightweight code health CLI for PHP, written in Rust.

Briarpatch aims to help PHP developers find code that is hard to follow, duplicated
or unused. The goal is one command that explains each finding and can flag new
problems in pull requests while teams work through existing ones.

**Status** — Early development. The CLI supports `--help` and `--version`.
PHP analysis is still to come.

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

## First milestone

Given a PHP file, identify each function and method, report its location and
explain how its complexity score was calculated. Start with small examples
where a reader can verify every point by hand.

## Contributing

Have a PHP example that is difficult to follow? Share a small, anonymised snippet
in an [issue](https://github.com/kghamilton89/briarpatch/issues). Examples where
a tool gives misleading advice are particularly useful. See the
[contributor guide](CONTRIBUTING.md) to work on the CLI.

## Licence

Briarpatch is free and open source under the [MIT licence](LICENSE).
