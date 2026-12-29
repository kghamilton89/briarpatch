<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/briarpatch-dark.svg">
    <img src="assets/briarpatch.svg" width="370" alt="Briarpatch">
  </picture>
</p>

<p align="center">
  <strong>Catch complexity and duplication in PHP pull requests.</strong><br>
  See which lines add complexity. Enforce your team’s limits locally and in CI.
</p>

<p align="center">
  <a href="https://github.com/kghamilton89/briarpatch/actions/workflows/ci.yml"><img src="https://github.com/kghamilton89/briarpatch/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="ROADMAP.md"><img src="https://img.shields.io/badge/status-alpha-005335" alt="Alpha"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-005335" alt="MIT licence"></a>
</p>

<p align="center">
  <a href="#build-locally">Quickstart</a> ·
  <a href="docs/ci.md">GitHub Actions</a> ·
  <a href="docs/reference.md">Reference</a> ·
  <a href="ROADMAP.md">Roadmap</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

---

Briarpatch is a standalone PHP analyser written in Rust. It runs offline
without PHP, Composer or an account. It reads your source without executing it.

## Why did this check fail?

Two consecutive permission checks score 2 for cognitive complexity. Nest the
second inside the first and the score rises to 3. With the limit set to 2,
Briarpatch shows exactly where the extra point came from.

```text
src/Permission.php:2:10: cognitive-complexity in canPublish scored 3 (limit 2)
  4:5 if +1 (1 decision, 0 nesting)
  5:9 if +2 (1 decision, 1 nesting)
```

[See both PHP versions](ARCHITECTURE.md#first-acceptance-case) or
[follow the scoring rules](docs/cognitive-complexity.md).

## Build locally

**Alpha · Build from source.** Install [rustup](https://rustup.rs/), then run
the bundled [PHP example](examples/php) with the pinned Rust toolchain.

```sh
git clone https://github.com/kghamilton89/briarpatch.git
cd briarpatch
cargo build --locked --release
./target/release/briarpatch check examples/php
```

The example uses two early returns and passes. The commands below assume
your PHP project is in `../app`.

## Try the first check

### Function health

Create `../app/briarpatch.toml` with the limits your team wants to use.
These [suggested starting points](research/calibration/README.md) are optional.
Omit any rule to disable it.

```toml
max_cognitive_complexity = 15
max_cyclomatic_complexity = 15
max_function_lines = 80
max_nesting = 4
max_parameters = 7
```

```sh
./target/release/briarpatch check ../app --report-only
```

Each finding includes a location, score and limit. Add `--format json` for
[machine-readable results](docs/ci.md#json-report). In report-only mode,
findings leave the check green. An incomplete scan still fails.

### Duplication

Add `max_duplicate_tokens = 99` to flag repeated blocks of 100 or more
PHP tokens. Briarpatch shows where each copy starts and ends.
[Duplication](docs/reference.md#duplication) checks the whole project,
including existing copies, even with a baseline.

## In pull requests

1. **Record existing function findings once.** Run the first command on the
   base branch. Review and commit `briarpatch.baseline.json` with `briarpatch.toml`.
2. **Check each change.** Run the second command locally and in
   [GitHub Actions](docs/ci.md#baselines) with the same Briarpatch revision.

```sh
./target/release/briarpatch baseline ../app
./target/release/briarpatch check ../app --baseline
```

A function that already scores 18 against a limit of 15 can stay at 18.
If it climbs to 19, the check fails. For a deliberate design decision, a
[reviewed exception](docs/ci.md#reviewed-exceptions) records a reason and
a ceiling for one rule on one function.

## Explore an unfamiliar project

These commands work without a configuration file. Run them from the
Briarpatch checkout against your PHP project's root.

| Question | Command |
| --- | --- |
| Which functions and private methods might be unused? | `./target/release/briarpatch review ../app` |
| How does a PHP entry point lead to a controller? | `./target/release/briarpatch parse ../app --symbols` |
| Which files did the scanner include or skip? | `./target/release/briarpatch parse ../app --list` |

The [symbol report](docs/symbols.md) follows Composer mappings, PHP includes,
class references and supported Laravel registrations. **Dead code review is
advisory.** Dynamic calls, framework hooks and callers outside the scan can
hide real uses. Check each candidate before removing it.

## Contributing

Small PHP examples make great [bug reports](https://github.com/kghamilton89/briarpatch/issues).
Remove private details and include what you expected Briarpatch to report.
The [contributor guide](CONTRIBUTING.md), [project goals](PROJECT.md) and
[architecture](ARCHITECTURE.md) explain how to get involved.

### Development checks

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## Licence

Briarpatch is free and open source under the [MIT licence](LICENSE).
See the [parser licence notice](docs/parser-license.txt) for the BSD-licensed
PHP parser, lexer and syntax tree dependencies.
