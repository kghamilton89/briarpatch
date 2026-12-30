<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/briarpatch-dark.svg">
    <img src="assets/briarpatch.svg" width="370" alt="Briarpatch">
  </picture>
</p>

<p align="center">
  <strong>Catch tangled PHP before you merge.</strong><br>
  Flag overly complex logic, duplicate code and functions that may be unused.
</p>

<p align="center">
  <a href="https://github.com/kghamilton89/briarpatch/actions/workflows/ci.yml"><img src="https://github.com/kghamilton89/briarpatch/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-005335" alt="MIT licence"></a>
</p>

<p align="center">
  <a href="#try-the-first-check">Quickstart</a> ·
  <a href="#in-pull-requests">Pull requests</a> ·
  <a href="docs/ci.md">GitHub Actions</a> ·
  <a href="docs/reference.md">Reference</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

---

**Start with the code you have.** Briarpatch records where your PHP project
already exceeds your team's limits. You can then check every pull request
for new problems without fixing years of old code first.

Suppose your team limits functions to 80 lines. In your checkout code,
`calculateTotal` already takes 112. Save that starting point as a **baseline**
and the length check works like this.

| What changes in the pull request? | Result | Why |
| --- | --- | --- |
| Fix a rounding bug in the same 112 lines | **Pass** | The function stayed the same size. |
| Add a discount rule and reach 118 lines | **Fail** | The function grew by six lines. |
| Add a new 90-line function | **Fail** | The 80-line limit applies to new code. |

The same checks run locally and in [GitHub Actions](docs/ci.md).
Briarpatch reads your code offline without executing it or uploading it.
You don't need an account or a PHP installation.

## What else can you check?

- **Find duplicate code.** Spot [repeated blocks](#duplication)
  across files and check whether each copy needs the same fix.
- **Review code for removal.** Find functions and private methods with no
  apparent callers, including groups of private methods that only call each other.
- **Follow a request through a project.** Trace a [Laravel route](docs/symbols.md#laravel-route-discovery)
  to its controller or see how [Composer loads a helper](docs/symbols.md#file-includes).

## Why did this check fail?

Only verified users who aren't blocked can publish. Here's one way to write that rule.

```php
if ($verified) {
    if (!$blocked) {
        return true;
    }
}
return false;
```

For [this example](ARCHITECTURE.md#first-acceptance-case), we set the
complexity limit to 2. Briarpatch explains why the function scores 3.

```text
src/Permission.php:2:10: cognitive-complexity in canPublish scored 3 (limit 2)
  4:5 if +1 (1 decision, 0 nesting)
  5:9 if +2 (1 decision, 1 nesting)
```

The inner check costs two points because the reader has to keep the outer
condition in mind. Here the same rule fits on one line and [scores 1](docs/cognitive-complexity.md).

```php
return $verified && !$blocked;
```

## Try the first check

[Build Briarpatch](#build-locally), then open your PHP project's root
directory. Start with a read-only review that needs no configuration.

```sh
briarpatch review .
```

**Review each suggestion before deleting code.** Templates, framework hooks
and calls built at runtime can hide real uses. These suggestions never block
a pull request.

### Function health

Create `briarpatch.toml` in your PHP project. Pick the limits that matter
to your team and omit the others. These are [suggested starting points](research/calibration/README.md).

```toml
max_function_lines = 80
max_cognitive_complexity = 15
max_cyclomatic_complexity = 15
max_nesting = 4
max_parameters = 7
```

```sh
briarpatch check . --report-only
```

This shows every finding without failing the check. If Briarpatch can't
finish the scan, it still reports an error. See [what each rule counts](docs/reference.md#function-health).

## In pull requests

Record existing function findings **once** on your main branch.

```sh
briarpatch baseline .
```

Review and commit `briarpatch.baseline.json` alongside `briarpatch.toml`.
Then run this command locally and in your [pull request workflow](docs/ci.md#baselines).

```sh
briarpatch check . --baseline
```

When you shorten a function, lower its [recorded limit](docs/ci.md#baselines)
to keep the improvement. When splitting a function would make it harder to
read, [record an exception](docs/ci.md#reviewed-exceptions) with a reason
and a limit for that function.

### Duplication

Add `max_duplicate_tokens = 99` to your settings to flag copies of 100 or
more PHP tokens. Names, operators and punctuation count. Spaces and comments
don't. [Duplicate checks](docs/reference.md#duplication) cover the whole
project, including existing copies, even with a baseline.

## Build locally

If a [release](https://github.com/kghamilton89/briarpatch/releases) is
available for your platform, you can [verify a binary](docs/verify.md) or
install with [Composer](docs/composer.md) or [Homebrew](docs/homebrew.md).

To build from source, install [rustup](https://rustup.rs/) and run these
commands outside your PHP project. The last two commands put Briarpatch on
your path for the current shell and check the [sample project](examples/php).

```sh
git clone https://github.com/kghamilton89/briarpatch.git
cd briarpatch
cargo build --locked --release
export PATH="$PWD/target/release:$PATH"
briarpatch check examples/php
```

## Learn more

- [Command and rule reference](docs/reference.md) · [JSON reports](docs/ci.md#json-report)
- [Follow calls and trace files](docs/symbols.md) · [Laravel providers](docs/symbols.md#laravel-provider-files) · [Laravel routes](docs/symbols.md#laravel-route-discovery)
- [Roadmap](ROADMAP.md) · [Project goals](PROJECT.md) · [Architecture](ARCHITECTURE.md)

## Contributing

Found a case Briarpatch gets wrong? [Open an issue](https://github.com/kghamilton89/briarpatch/issues)
with a small, anonymised PHP example and the result you expected.
The [contributor guide](CONTRIBUTING.md) explains how to propose a change.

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
