# M1 · PHP parser decision

**Decision for M2** — Use [php-rs-parser 0.30.1](https://docs.rs/php-rs-parser/0.30.1/php_rs_parser/)
with the matching `php-ast` release behind a small boundary. Keep
[Mago](https://github.com/carthage-software/mago) as the first alternative.
The comparison lives in [research/parsers](../research/parsers/README.md).
The [project scanner](../src/project.rs) now uses the selected parser through
[one adapter](../src/parser.rs).

## Why this choice?

All three candidates preserved the tested source ranges and exposed errors on
malformed syntax. The deciding factors were the typed visitor, explicit PHP
version selection and a small dependency graph. The selected parser also
caught an invalid declaration the other two accepted. Parsing speed supports
the choice, but a few milliseconds on these inputs would not justify a switch
on their own.

| Candidate | Licence | Packages | Trade-off |
| --- | --- | ---: | --- |
| [php-rs-parser 0.30.1](https://github.com/jorgsowa/rust-php-parser/tree/0616dabd81819a1a830995b657f2f1f3cec8123d) | BSD-3-Clause | 11 | Typed AST and explicit language target. Young project with concentrated maintenance. |
| [mago-syntax 1.74.0](https://github.com/carthage-software/mago/tree/fa4a030836e3360129ff5bdac1a16cb843f01afa/crates/syntax) | MIT or Apache-2.0 | 86 | Rich syntax tree, trivia and a broader contributor base. More dependencies and a tighter Rust toolchain requirement. |
| [tree-sitter-php 0.26.0](https://github.com/tree-sitter/tree-sitter-php/tree/5c10d02ee7baab9c3dc3b269707bf8376b332b12) with [tree-sitter 0.27.3](https://docs.rs/tree-sitter/0.27.3/tree_sitter/) | MIT | 12 | Incremental parsing is attractive for editors. The Rust adapter uses grammar node names and the build needs a C compiler. Full parses were slower here. |

Counts include each candidate and its normal and build dependencies on the
test host, deduplicated by package and version. All built with Rust 1.100.0
and processed files offline without executing PHP. The licence column describes
the direct parser crates. Before distributing binaries, include the
[BSD notices](https://github.com/jorgsowa/rust-php-parser/blob/0616dabd81819a1a830995b657f2f1f3cec8123d/LICENSE)
and review notices for the final dependency graph.

[nikic/PHP-Parser](https://github.com/nikic/PHP-Parser) is a widely used
alternative. [PHPStan](https://phpstan.org/developing-extensions/abstract-syntax-tree)
uses it. It requires a PHP runtime, so it was outside the native benchmark.
Maintaining a separate grammar in Briarpatch would mean tracking language
changes, error recovery and source locations ourselves. Reconsider that
cost only if existing parsers cannot meet a demonstrated requirement.

## Correctness first

The [examples](../research/parsers/src/cases.rs) compare node kinds in traversal
order and exact half-open byte ranges against hand-labelled substrings.
They include flat and nested conditions, a namespaced trait with an attributed
method, an anonymous class, an arrow function, a match expression and a closure
in mixed HTML with UTF-8 and CRLF. Each candidate matched all five examples.
All three also accepted a PHP 8.4 property hook and a PHP 8.5 pipe expression.
Those last two are syntax probes only.

| Invalid input | php-rs | Mago | Tree-sitter |
| --- | --- | --- | --- |
| Missing closing parenthesis in a nested condition | 3 diagnostics | 1 diagnostic | 1 error node |
| Truncated function | 1 diagnostic | 2 diagnostics | 1 error node |
| Unsupported `async function` | 1 diagnostic | 1 diagnostic | 1 error node |
| Repeated `public public` modifier | 1 diagnostic | Accepted | Accepted |

PHP 8.5.11 rejects the repeated modifier during compilation. This is a useful
extra diagnostic beyond grammar recognition. None of these probes establishes
complete PHP compatibility. The experiment does not calculate complexity.

## Measurements

On 29 December 2026, all three accepted all 1,636 PHP files in the two pinned
source trees. PHP 8.5.11 also accepted them with `php -n -l`. That comparison
checks file acceptance only. The labelled examples above check tree structure.

| Source | Parser | Discover ms | Read ms | First parse ms | Warm median ms | Peak RSS MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Laravel · 1,358 files | php-rs | 5.8 | 20.9 | 26.1 | 24.8 | 18.5 |
| | Mago | 23.3 | 139.2 | 30.5 | 29.3 | 49.2 |
| | Tree-sitter | 5.3 | 22.1 | 376.8 | 381.1 | 17.6 |
| Composer · 278 files | php-rs | 0.9 | 4.3 | 12.6 | 12.1 | 12.9 |
| | Mago | 3.4 | 43.7 | 16.3 | 15.1 | 41.9 |
| | Tree-sitter | 1.0 | 6.6 | 190.4 | 190.3 | 12.8 |

Apple M1 Pro, 16 GB, macOS 26.7.3, arm64, release build, one thread. Each row
uses a fresh process with one first parse and five subsequent full parses over
preloaded sources. Peak resident memory includes the inputs and executable.
Mago ran first for each corpus. Filesystem caches were uncontrolled, so
discovery and read times should not be used to rank parsers. See the
[reproduction steps](../research/parsers/README.md) for revisions and scope.

## Integration and reasons to reconsider

- Pin the selected version initially. The upstream project was created in
  February 2026. Its [contributor list](https://github.com/jorgsowa/rust-php-parser/graphs/contributors)
  showed one human contributor at review time. All three projects published
  the evaluated parser or grammar versions in December 2026. Recent activity
  alone does not guarantee future support.
- Set an explicit PHP target. This comparison used 8.5 for php-rs. The
  supported version range remains open. Keep the parser context local to
  the worker and retain only Briarpatch-owned findings and source ranges
  after the arena resets. Do not copy the full AST into a second tree.
- Treat diagnostics, truncated error lists, unreadable files and unsupported
  encodings as incomplete analysis. The original experiment read UTF-8 only.
  The [source adapter](../src/parser/source.rs) now preserves individual
  non-UTF-8 bytes under the [file selection rules](reference.md#check-project-discovery-and-parsing).
- Re-run the cases on upgrades. Reopen this decision if a supported syntax
  feature loses locations, malformed code silently passes, required fixes
  stall upstream or a representative workload reverses the trade-off.

## M2 integration check

Using the [same two source archives](../research/parsers/README.md), run
`briarpatch parse` with `--list` against each `src` directory. Two runs per
project with an empty `PATH` gave identical lists. Comparing each path with
an independent directory walk confirmed 1,358 parsed files and 52 ignored
Blade templates for Laravel, and 278 parsed files for Composer.

In a temporary copy of Laravel's `Illuminate/Support/Str.php`, appending
`\necho ;\n` produced a diagnostic at line 2079, byte column 6. The same
scan reported an unreadable file, skipped a file symlink and a directory
loop, parsed the remaining file and returned exit code 2.
