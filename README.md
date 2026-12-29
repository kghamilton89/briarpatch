# Briarpatch

Lightweight PHP code health checks for CI and local development.

Briarpatch aims to catch overly complex, duplicated and unused PHP code in pull
requests. Developers should be able to reproduce every finding locally with
the same analysis engine, project configuration and baseline that CI uses.

**Status** — Working alpha from source. Five [function health checks](#function-health)
and [duplicate detection](#duplication) run locally and in [GitHub Actions](docs/ci.md). Text and JSON reports include
the evidence behind each finding. Try [report-only checks](docs/ci.md#report-only-checks)
on an existing application, then [record a baseline](docs/ci.md#baselines)
to enforce new findings. Use [reviewed exceptions](docs/ci.md#reviewed-exceptions)
when keeping a particular function together makes it easier to follow.

## Try the CI example

From a checkout of this repository, run the [sample PHP project](examples/php)
with the pinned Rust toolchain. The sample passes at its configured limit of
two. The [worked example](ARCHITECTURE.md#first-acceptance-case) shows a change
that fails and how an incomplete scan differs from a violation.

```sh
cargo run --locked --release -- check examples/php
cargo run --locked --release -- check examples/php --format json
```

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

## Try the first check

Create a regular file named `briarpatch.toml` in the directory being checked.
Use this low limit only for the [worked example](ARCHITECTURE.md#first-acceptance-case).

```toml
max_cognitive_complexity = 2
```

Run the same command locally and in CI after building the executable.

```sh
./target/release/briarpatch check /path/to/project
```

[Cognitive complexity](docs/cognitive-complexity.md) measures how hard it is
to follow a function's control flow. Two consecutive `if` statements score 2
and pass. Nesting the second inside the first scores 3 and produces this finding.

```text
src/Permission.php:2:10: cognitive-complexity in canPublish scored 3 (limit 2)
  4:5 if +1 (1 decision, 0 nesting)
  5:9 if +2 (1 decision, 1 nesting)
```

| Exit | Meaning |
| --- | --- |
| 0 | Analysis completed with no remaining violations. |
| 1 | Analysis completed with at least one remaining violation. |
| 2 | Configuration was invalid, the scan was incomplete or no PHP files were selected. Findings from successfully checked files are still shown. |

Use `--format json` after the directory to get a [machine-readable report](docs/ci.md#json-report).
The exit codes are the same in both formats. Add `--report-only` to return
0 for a completed scan with findings. Incomplete scans still return 2.

To adopt function checks on an existing project, run `briarpatch baseline <directory>`
once and review the generated `briarpatch.baseline.json`. Commit it with
the configuration. Use `briarpatch check <directory> --baseline` locally and
in CI. Only new findings and scores above the recorded ceilings fail a
complete check. Ambiguous matches remain visible.

A [reviewed exception](docs/ci.md#reviewed-exceptions) in `briarpatch.toml`
can allow one named function or method to exceed one project limit. It needs
a reason and an explicit score ceiling. A higher score still fails the check.

Configure at least one limit for `check` and `baseline`. Each limit must
be an integer from 0 to 4,294,967,295.
Omitting a rule disables it. A score equal to the limit passes.
Missing files, symlinks in place of the configuration file, unknown keys and
duplicate settings fail the check. File selection follows the rules below.
Very deep expression trees can exceed the visitor's 512-level recursion
budget and produce an incomplete result. Configuration and rule names may
change during alpha.

## Function health

Choose any combination of these settings in `briarpatch.toml`. These starting
points come from [testing three PHP projects](research/calibration/README.md).
Briarpatch imposes no default thresholds.

```toml
max_cognitive_complexity = 15
max_function_lines = 80
max_parameters = 7
max_nesting = 4
max_cyclomatic_complexity = 15
```

| Setting | What counts |
| --- | --- |
| `max_cognitive_complexity` | [Control flow, nesting, logical sequences and direct recursion](docs/cognitive-complexity.md). Each function starts at zero. |
| `max_function_lines` | Physical lines from the name through the closing brace, inclusive. For anonymous functions the range starts at the expression and for arrows ends at the last byte of the body expression. Blank lines, comments and nested declarations within the range count. |
| `max_parameters` | Each declared parameter counts once, including optional, promoted and variadic parameters. Closure captures are excluded. |
| `max_nesting` | Maximum depth of control structures. A flat body starts at zero. Each conditional chain, loop, switch, match, ternary or try/catch/finally group adds one level. Sibling branches share a depth. |
| `max_cyclomatic_complexity` | One entry point plus one per decision, independent of nesting. The report lists each contribution. |

Each function, concrete method, closure and arrow function has its own score.
Nested functions start at depth zero. Decisions in a callback do not affect
the enclosing function. Top-level code, property hooks, abstract declarations
and parameter defaults are outside the body checks.

If you used the experimental `max_if_complexity` setting, replace it with
`max_cognitive_complexity` and review the limit. The new rule counts more
constructs. Using the old key returns exit 2 with migration instructions.

### Counting cyclomatic decisions

Count each `if`, `elseif`, loop, `catch` clause, non-default switch case,
individual match condition and ternary (including `?:`). A multi-catch
counts once. Each `&&`, `||`, `and`, `or`, `??` and `??=` adds one.
For these operators the report points to the right-hand operand. An `else`,
`default`, `finally`, `xor` or nullsafe member access adds no point.

```php
function selectRows($rows, ...$filters) {
    foreach ($rows as $row) {
        if ($row) { return $row; }
    }
}
```

This function has five lines and two parameters. The loop gives depth one
and the conditional reaches depth two. Cyclomatic complexity is three
(one entry, one loop and one conditional). Cognitive complexity is also three
(one for the loop and two for the nested conditional).

## Duplication

To flag repeated blocks of **100 or more PHP tokens**, put this setting at
the top level of `briarpatch.toml`, before any `[[exceptions]]` tables.

```toml
max_duplicate_tokens = 99
```

This is an [example threshold](research/duplication.md). The check is off
unless configured. Try `check <directory> --report-only` first. **Baselines
and exceptions cover function rules only.** An enabled duplication check
enforces all matches even with `--baseline`.

A token can be a variable, operator, literal or punctuation mark. For example,
`$x = trim($s);` contains seven tokens. Comments and whitespace between
tokens are ignored. Names, case and literal spellings must match. HTML and
PHP tags separate blocks. Matches can begin mid-expression and span several
functions in the same PHP block.

Briarpatch prefers longer matches and reports each selected block once,
with the locations of its disjoint copies within or across files. It omits
overlapping alternatives. Use the ranges to review whether the copies
should change together. Shared syntax alone can be intentional boilerplate.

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
  directory counts once. Git ignore rules do not affect selection.
- The symbol scans (`review`, `parse --symbols` and `parse --private-methods`)
  also recognise [extensionless PHP commands](docs/symbols.md#scope) and
  read the root `composer.json`. Its mappings never change file selection.
- Plain `parse` and `--list` print the summary to standard output and
  errors to standard error. The first parser diagnostic for each failed
  file includes a one-based line and UTF-8 byte column when available.
  Other files are still checked.
- Exit `0` means the parser accepted every selected file. Exit `2` means
  discovery, reading or parsing failed, or no PHP files were selected.
  Successful parsing alone cannot establish that PHP will execute the
  program or that it meets any code health limits.

### Review functions and private methods

Run from the package root so that the scan can see Composer's autoload
settings as well as callers in other files.

```sh
./target/release/briarpatch review /path/to/project
```

This lists [named functions](docs/symbols.md#named-function-review) with no
recognised reference in the scan, followed by the private method review.
Check for callers outside the project, in templates and in dynamic code.
The report is advisory. It exits `0` on a complete scan or `2` with diagnostics
and no candidates on an incomplete one. No configuration is required.

### Review private methods

Find private methods with no recognised reference and groups of private
methods that only reference each other. No configuration is required.

```sh
./target/release/briarpatch parse /path/to/project --private-methods
```

The [advisory report](docs/symbols.md#private-method-review) shows where each
candidate is declared and which private methods reference it. Check for
misspelled calls, framework hooks and uses outside the scan before removing
code. Uncertain methods are counted separately. A complete review exits
`0` even with candidates. An incomplete scan withholds the review and exits
`2`. This option leaves `check` and baselines unchanged.

### Inspect PHP type relationships

Run `parse` with `--symbols` to see which declarations match each direct
`extends`, `implements` or trait `use`. This optional [JSON report](docs/symbols.md)
works without a `briarpatch.toml`. Follow [class references](docs/symbols.md#class-references)
such as `new Invoice()` and type hints to the files that declare those types.
For projects with a root `composer.json`,
inspect [PSR-4 lookups](docs/symbols.md#composer-psr-4-lookups),
[classmap candidates and explicitly loaded files](docs/symbols.md#classmaps-and-explicit-files)
in production and development. Follow [PHP includes](docs/symbols.md#file-includes)
from each call site to its target file when the path is known.
[File reachability](docs/symbols.md#file-reachability) shows one possible
route from a web entry point, command or Composer startup file to each
file reached. Briarpatch follows [Laravel provider files](docs/symbols.md#laravel-provider-files)
and [route registrations](docs/symbols.md#laravel-route-discovery)
from application bootstrap code. For other loading patterns,
list the route files as [additional entry points](docs/symbols.md#configured-entry-points)
in `briarpatch.toml`. The report also traces
[scoped calls](docs/symbols.md#method-lookup) and
[instance calls](docs/symbols.md#instance-calls) to candidate declarations
in classes, traits and parents.

For [function calls](docs/symbols.md#function-calls), inspect which names
PHP can look up across files and namespaces. The report lists
[first-class callable references](docs/symbols.md#first-class-callable-references)
and [callback arguments](docs/symbols.md#string-and-array-callbacks)
separately. The [private method review](docs/symbols.md#private-method-review)
traces private calls back to possible entry points. It highlights isolated
chains and cycles for manual review and leaves CI checks unchanged.

```sh
./target/release/briarpatch parse /path/to/project --symbols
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

See the [parser licence notice](docs/parser-license.txt) for the BSD-licensed
PHP parser, lexer and syntax tree dependencies.
