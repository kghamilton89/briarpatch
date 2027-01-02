<p align="center">
  <a href="https://briarpatch.dev/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/briarpatch-dark.svg">
      <img src="assets/briarpatch.svg" width="370" alt="Briarpatch">
    </picture>
  </a>
</p>

<p align="center">
  <strong>Catch tangled PHP before you merge.</strong><br>
  Flag overly complex logic, duplicate code and functions that may be unused.
</p>

<p align="center">
  <a href="https://github.com/kghamilton89/briarpatch/actions/workflows/ci.yml"><img src="https://github.com/kghamilton89/briarpatch/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://packagist.org/packages/briarpatch/briarpatch"><img src="https://img.shields.io/packagist/vpre/briarpatch/briarpatch?label=Packagist" alt="Latest Briarpatch version on Packagist"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-005335" alt="MIT licence"></a>
</p>

<p align="center">
  <a href="https://briarpatch.dev/"><strong>briarpatch.dev</strong></a> ·
  <a href="#try-the-first-check">Quickstart</a> ·
  <a href="#in-pull-requests">Pull requests</a> ·
  <a href="docs/ci.md">GitHub Actions</a> ·
  <a href="docs/reference.md">Reference</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

---

## Try the first check

From your PHP project root, install the beta from [Packagist](https://packagist.org/packages/briarpatch/briarpatch)
as a development dependency and run your first scan.

```sh
composer require --dev briarpatch/briarpatch:@beta
vendor/bin/briarpatch
```

Use [Composer 2](docs/composer.md) with PHP CLI 8.0 or later on Apple silicon
macOS, Linux x64 with glibc or Windows x64. On Windows, run
`vendor\bin\briarpatch.bat`. In the examples below, use `vendor/bin/briarpatch`
wherever you see `briarpatch`. For a [standalone installation](#build-locally)
or [Homebrew](docs/homebrew.md), run `briarpatch` directly.

[Take the report tour](https://briarpatch.dev/demo/) to see how three sample
findings map to PHP source. To explore your own results, run
`vendor/bin/briarpatch --format json > report.json` and choose **Open JSON**.
Your report stays in the browser tab.

## How baselines work

Briarpatch records where your PHP project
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
The standalone binary runs without PHP. The Composer launcher needs PHP CLI 8.0 or later.

## What else can you check?

- **Find duplicate code.** Spot [repeated blocks](#duplication)
  across files and check whether each copy needs the same fix.
- **Review code for removal.** Find functions and private methods with no
  apparent callers, including groups of private methods that only call each other.
  The default [review](docs/reference.md#read-unused-code-coverage) skips
  whole classes and public and protected methods. Development builds add
  [opt-in internal class review](docs/reference.md#review-internal-classes).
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

## Read the overview

The scan reads your PHP files once. It checks function health, duplication
and possible missing or unused code without changing your project.
It uses your configured rules or, if there is no configuration, the
[suggested limits](#function-health) and a 99-token duplication limit.
For example, the first few lines on Slim 4.14.0 include this result.

```text
Function findings: 4   Duplicate groups: 0

Start here   3 of 3 groups · score/limit

  01  handle  Slim/MiddlewareDispatcher.php:173
      Cognitive complexity 27/15 · Cyclomatic complexity 19/15
```

The first five groups favour different files within each priority level.
Scores show the measured value followed by the limit. Use `briarpatch --all`
to see every group or `briarpatch --path Slim --rule cognitive-complexity --verbose`
to see which branches contribute. Run `briarpatch explain cognitive-complexity`
for a worked example.

Start by reading the branches in `handle`. It resolves middleware through
a callable resolver, a container or a class name. Consider testing each
path before extracting the fallback logic. The two complexity findings
point to the same method.

Use [`briarpatch --format json`](docs/reference.md#first-run) for the full
evidence in scripts and coding agents. For a shorter report, check whether
`briarpatch --help` lists `--top N` on the same usage line as `--format json`.
If so, try [`briarpatch --format json --top 5`](docs/agents.md#give-a-coding-agent-a-scoped-task).
A complete overview exits 0 even with findings. An incomplete scan exits 2.

If tooling stubs cause parse errors, inspect them first. With beta.4 you can
[exclude a specific path](docs/reference.md#exclude-files) for one scan or
save the same scope in your project settings.

**Review each suggestion before deleting code.** Templates, framework hooks
and calls built at runtime can hide real uses. These suggestions never block
a pull request.

[Share feedback](https://github.com/kghamilton89/briarpatch/issues/new?template=feedback.md)
on your first run. One useful finding, false alarm or confusing step is
enough. GitHub issues are public, so keep private code out of your report.
[Report security problems privately](https://github.com/kghamilton89/briarpatch/security/advisories/new).

### Function health

Run `briarpatch init` with beta.4 or later to save the six suggested
limits. Preview with `briarpatch init --dry-run`. If you want to adopt a
function baseline before tackling duplication, use `briarpatch init --functions-only`.
Neither variant overwrites your settings. Inspect the active limits with
`briarpatch config show` and check your file with `briarpatch config validate`.
Development builds after beta.4 can [preview new starter settings](docs/reference.md#upgrade-settings)
with `briarpatch config upgrade`. Add `--apply` to save them.

With beta.3, create
`briarpatch.toml` manually. Pick the limits that matter
to your team and omit the others. These are [suggested starting points](research/calibration/README.md).

```toml
max_function_lines = 80
max_cognitive_complexity = 15
max_cyclomatic_complexity = 15
max_nesting = 4
max_parameters = 7
max_duplicate_tokens = 99
```

```sh
briarpatch check . --report-only
```

This shows every finding without failing the check. If Briarpatch can't
finish the scan, it still reports an error. See [what each rule counts](docs/reference.md#function-health).

Development builds after beta.4 adjust the suggested settings for
[nested callables](docs/reference.md#nested-callables) and property-only
constructors. They also skip length for [Laravel registration blocks and migration methods](docs/reference.md#laravel-registrations-and-migrations)
and skip duplication inside recognised migration methods.
Existing configuration files keep their scoring. You can also
[exclude paths from one rule](docs/reference.md#exclude-paths-from-one-rule)
without removing those files from the scan.

## In pull requests

With beta.4 or later, [`briarpatch audit --base origin/main`](docs/reference.md#compare-changes)
compares function scores in your working tree with a local Git revision.
It writes no baseline. For a lasting team policy, choose your
[function limits](#function-health) in `briarpatch.toml` first. Record
existing function findings **once** on your main branch.

```sh
briarpatch baseline .
```

Duplicate groups still fail a baseline check. Preview the remaining work with
`briarpatch check --baseline --report-only` before enabling enforcement.
Review and commit `briarpatch.baseline.json` alongside `briarpatch.toml`.
Then run this command locally and in your [pull request workflow](docs/ci.md#baselines).

```sh
briarpatch check . --baseline
```

Suppose you shorten `calculateTotal` from 112 lines to 95. To keep the
improvement, update the matching entry in `briarpatch.baseline.json`.
Set `score` to the new measurement and leave `limit` at the project threshold.

```json
{"symbol":"calculateTotal","rule":"function-lines","score":95,"limit":80}
```

A change to 96 lines now fails. At 80 lines or fewer, remove the entry.
See [baselines](docs/ci.md#baselines) for how to handle stale entries.

If splitting a function would make it harder to read, consider a
[reviewed exception](docs/ci.md#reviewed-exceptions). Remove any baseline
entry for that symbol and rule before adding the exception. Development
builds after beta.4 can [save the current score](docs/reference.md#defer-a-finding)
with a reason. Add `--dry-run` to preview the change.

```sh
briarpatch defer src/Reader.php:12 "Required by the interface"
```

### Duplication

Use `max_duplicate_tokens = 99` in your settings to flag copies of 100 or
more PHP tokens. Names, operators and punctuation count. Spaces and comments
don't. [Duplicate checks](docs/reference.md#duplication) cover the whole
project, including existing copies, even with a baseline.

In development builds after beta.4, use `briarpatch --similar` to
[compare similar functions and methods](docs/reference.md#similar-bodies).
It shows both locations and what changed. This experimental view runs
only when requested and leaves CI checks unchanged.

## Build locally

**Using Composer?** Follow the [Composer guide](docs/composer.md) to
install the package in your project. For a standalone binary, choose a
platform below or [verify a release download](docs/verify.md) yourself.

**Apple silicon macOS or Linux x64 with glibc.** Install the pinned
release in `~/.local/bin` without Rust or administrator privileges.

```sh
curl -fsSL https://briarpatch.dev/install.sh | sh
```

**Windows x64.** In PowerShell, install in `$env:LOCALAPPDATA\Briarpatch`.

```powershell
irm https://briarpatch.dev/install.ps1 | iex
```

These commands run a script from briarpatch.dev. Inspect the
[Unix installer](https://briarpatch.dev/install.sh) or
[Windows installer](https://briarpatch.dev/install.ps1) first if you prefer.
Each checks the archive against the published release digest before extraction.
For independent provenance checks, [verify the download](docs/verify.md).
The installers print the path and leave existing files and your shell settings
alone. Add the directory to your PATH or use the printed path. To choose
another location, set `BRIARPATCH_BIN_DIR` to an absolute directory.
To uninstall, remove the installed executable.

To try the overview on macOS or Linux without keeping an installation, run
this inside your project. Arguments after `--run` go directly to Briarpatch.

```sh
curl -fsSL https://briarpatch.dev/install.sh | sh -s -- --run
```


[Check PHP and platform compatibility](docs/compatibility.md) or
[upgrade an existing installation](docs/compatibility.md#upgrading-from-beta3-to-beta4).

With [Rust and Cargo](https://rustup.rs/) installed, run this command to
install the same build as the [GitHub Action](docs/ci.md).

```sh
cargo install --locked --git https://github.com/kghamilton89/briarpatch --rev 0bbc889ce02966c4bcea7400e627cd7fdc8314d1 briarpatch
```

Run `briarpatch --version` to confirm `0.9.0-beta.5`. The build downloads
dependencies. Scans run offline.

Prefer a prebuilt binary? [Download the release](https://github.com/kghamilton89/briarpatch/releases/tag/v0.9.0-beta.5)
and [verify it](docs/verify.md) before unpacking it. You can also install
with [Composer](docs/composer.md).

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
cargo build --locked
python3 -B tests/refactor_guide.py
```

## Licence

Briarpatch is free and open source under the [MIT licence](LICENSE).
See the [parser licence notice](docs/parser-license.txt) for the BSD-licensed
PHP parser, lexer and syntax tree dependencies.
