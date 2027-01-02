# Check pull requests

## GitHub Action

Add two files to your PHP repository. GitHub will show findings on pull
requests without failing the check for violations. An incomplete scan
still fails. You don't need to install Briarpatch on your computer.

**1. Choose limits in `briarpatch.toml` at the repository root.**

```toml
max_function_lines = 80
max_cognitive_complexity = 15
max_duplicate_tokens = 99
```

**2. Save this workflow as `.github/workflows/briarpatch.yml`.**

```yaml
name: PHP code health
on: [pull_request]
permissions:
  contents: read

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1
        with:
          persist-credentials: false
      - uses: kghamilton89/briarpatch@0bbc889ce02966c4bcea7400e627cd7fdc8314d1
        id: health
        with:
          report-only: 'true'
          review: 'true'
```

Commit both files and open a pull request. Look for warnings on the
diff and [possible dead code](#dead-code-review) in the job summary.

The workflow pins [Briarpatch v0.9.0-beta.5](https://github.com/kghamilton89/briarpatch/releases/tag/v0.9.0-beta.5)
to the same commit as the [local install](../README.md#build-locally).
To upgrade, review the changes and replace the commit after `@`.

### Enforce limits

The example checks the whole project. To fail on violations, remove
the `report-only: 'true'` line. A [baseline](#baselines)
lets you enforce new or worsening function findings while you work through
existing ones. Duplicate checks cover all files in [duplication scope](reference.md#exclude-paths-from-one-rule).
You can also [record exceptions](#reviewed-exceptions) for specific decisions.

| Input | Default | Effect |
| --- | --- | --- |
| `path` | `.` | Select a directory inside the checkout, such as `apps/api`. Check mode requires `briarpatch.toml` there. |
| `mode` | `check` | In development builds after beta.5, set `audit` for [PR function changes](#audit-pull-request-changes). |
| `base` | PR merge first parent | In audit mode, optionally select a local Git revision. Required outside a standard PR merge checkout. |
| `report-only` | `false` | Set to `true` to show violations as warnings. Incomplete scans still fail. |
| `baseline` | `false` | Set to `true` to compare against `briarpatch.baseline.json` in the project directory. A missing baseline fails the check. |
| `review` | `false` | Add a [dead code review](#dead-code-review) to the job summary. |

For example, to try a baseline in a subdirectory without blocking merges
on violations, use this step after checkout.

```yaml
      - uses: kghamilton89/briarpatch@0bbc889ce02966c4bcea7400e627cd7fdc8314d1
        id: health
        with:
          path: apps/api
          baseline: 'true'
          report-only: 'true'
```

The equivalent local command is `briarpatch check apps/api --baseline --report-only`.
The Action builds the pinned source with Rust and the committed dependency
lockfile. Use a runner with rustup and network access for the build. The scan
itself runs offline without PHP or Composer.

GitHub annotations point to the source file and line. Each duplicate group
gets one annotation at the first copy. The full [JSON report](#json-report)
includes the other locations and all findings even when GitHub limits the
annotations it displays.

Later steps can read `steps.health.outputs.status` (including `violations`
in report-only mode), `findings` and `errors` (counts), and `report`
(a JSON file path on the same runner). Use `if: always()` when a step
needs to run after a failure. Setup failures can leave these outputs empty.

### Audit pull request changes

**Development builds after beta.5 only.** The published beta.5 Action
does not recognise `mode` or `base`. Use a reviewed commit containing
these inputs. In the starter workflow above, set `fetch-depth: 2` under
the checkout step's `with`, update the Briarpatch pin to that commit
and use these inputs on the Briarpatch step.

```yaml
        with:
          mode: audit
          report-only: 'true'
```

The Action checks that the checkout is the event's PR merge commit and
compares the working tree against its first parent. That parent is the
base GitHub actually merged, even if the target branch moved. A shallow
checkout missing the parents fails. For a custom checkout or another event,
set `base` to a revision you have fetched. The Action never fetches it.
Use `path: apps/api` to compare a nested project. Run
`briarpatch audit --base HEAD^1` there to reproduce the default comparison
on the same merge checkout.

The [Git audit](reference.md#compare-changes) uses the current function
limits on both revisions, falling back to suggested limits without a config.
It includes untracked PHP, so run it before generating files. It does not
read a saved baseline. Combining `baseline: 'true'` with audit fails.
Duplication stays outside the function audit. Add `review: 'true'` for
a separate project-wide advisory review.

New or worsening over-limit findings and violated exceptions produce
warnings with `report-only: 'true'` and fail the step by default.
An incomplete comparison always fails. The summary shows the base,
findings and improvements, including locations beyond the inline annotation
limit. Large summaries are shortened. Read `steps.health.outputs.report`
for the full JSON, including `audit.improvements`. Check `status` first.
An incomplete report can contain partial scores without a valid comparison.

## Manual build

For workflows that also need the CLI, build from a reviewed commit. Create
a GitHub Actions repository variable named `BRIARPATCH_REV` with that
commit's full 40-character SHA. Use a revision that includes JSON reporting.
Save this example as `.github/workflows/briarpatch.yml` in the PHP repository.

```yaml
name: PHP code health
on: [pull_request]
permissions:
  contents: read

jobs:
  check:
    runs-on: ubuntu-latest
    timeout-minutes: 10
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1
        with:
          path: app
          persist-credentials: false
      - name: Require a pinned Briarpatch revision
        env:
          REV: ${{ vars.BRIARPATCH_REV }}
        run: '[[ "$REV" =~ ^[0-9a-f]{40}$ ]]'
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1
        with:
          repository: kghamilton89/briarpatch
          ref: ${{ vars.BRIARPATCH_REV }}
          path: briarpatch
          persist-credentials: false
      - name: Build Briarpatch
        working-directory: briarpatch
        run: |
          rustup toolchain install
          cargo build --locked --release
      - name: Check PHP code health
        run: ./briarpatch/target/release/briarpatch check app
```

The two checkouts are siblings so the scanner only sees the PHP project.
To reproduce the job locally, build the same revision using the
[build instructions](../README.md#build-locally) and pass the project directory
to `check`. The scan itself works offline without installing PHP or Composer.

## Report-only checks

When adopting Briarpatch, set `report-only: 'true'` on the Action or add
`--report-only` to the manual check command. Review the
[initial limits](../research/calibration/README.md) against your own code.

```sh
./briarpatch/target/release/briarpatch check app --report-only
```

A completed scan exits 0 even with findings. The text and JSON stay identical
to the enforced run, including JSON status `violations`. Consumers should
read the report to determine whether there were findings. Configuration
errors, incomplete scans and output failures still exit 2. Remove the flag
when the team is ready to enforce the configured limits.

## Dead code review

The starter workflow sets `review: 'true'` to show
[missing method references](symbols.md#missing-self-references),
[Laravel routes to check](symbols.md#laravel-controller-actions) and
possibly unused functions and private methods in the **job summary**.
Remove that line to skip the review.

The Action runs `briarpatch review` on the same project after a complete
check or audit. It reuses the build and scans the project a second time.
Candidates never fail the job. An incomplete review fails it even in
report-only mode. An incomplete check or audit skips the review.

The summary previews up to 64 KiB. Later steps can read the full text
file on the runner at `steps.health.outputs.review-report` and the
outcome at `steps.health.outputs.review-status` (`complete` or
`incomplete`). The original `status`, counts and JSON report describe
the primary check or audit alone.

**With the Action pinned to beta.3 or later**, the same review produces two more outputs.

- `steps.health.outputs.review-json` points to the
  [JSON review](reference.md#give-a-review-to-a-coding-agent) on the runner.
  On an incomplete review, use `if: always()` to inspect its diagnostics.
- `steps.health.outputs.review-findings` counts advisory findings across
  all categories. A complete review with no findings returns `0`. An
  incomplete review leaves the count empty.

All review outputs are empty when the review is skipped.

If you use the [manual build](#manual-build), add this step after the
existing check to see the review in the job log.

```yaml
      - name: Review possible dead code
        run: ./briarpatch/target/release/briarpatch review app
```

A complete review exits `0` regardless of the candidate count. An incomplete
review withholds the list and exits `2`. Let that failure reach CI so a
broken scan is visible. The review needs no rule configuration.

Check the scan directory before acting on a candidate. For example,
a scan of `src/` can miss calls in a test bootstrap at the repository
root. If the job checks a subdirectory, run `briarpatch review .` from
the repository root as a second check.

Keep removal decisions with a reviewer. An [indirect call](../research/private-methods.md#enforcement-decision)
can make a whole chain of live methods appear unused. The candidate list
does not affect `check`, baselines or exceptions.

## Baselines

Baselines apply to function rules. Every [duplicate group](../README.md#duplication)
still counts in `check --baseline`. Starting in beta.4, `baseline` reports how
many groups remain when duplication is enabled. Run `check --baseline --report-only`
to review them. To start with function limits alone, use `briarpatch init --functions-only`
on a new project or omit `max_duplicate_tokens` from your existing file.

Choose limits and review a full scan first. Run the first command once from
a trusted checkout of your project's base revision. Review and commit the
generated `briarpatch.baseline.json` next to `briarpatch.toml`. Then use the
second command for each pull request or enable `baseline: 'true'` on the
Action. These commands use the [manual build](#manual-build) layout.

```sh
./briarpatch/target/release/briarpatch baseline app
./briarpatch/target/release/briarpatch check app --baseline
```

Creating a baseline requires a complete scan. The command creates a new file
and refuses to overwrite an existing one. Keep generation out of the PR job.
Review changes to the baseline as carefully as changes to the limits. A plain
`check` ignores the file, so you can still inspect the entire backlog.

Suppose a method scores 22 against a limit of 15. With a saved ceiling of 22,
a score of 20 passes and 23 fails. A new violation in another method or rule
also fails. To preserve the improvement to 20, change the baseline entry’s
`score` to 20 in the same review. Keep `limit` at 15. Changing that field
makes the entry stale because it no longer matches the configured rule.
Remove the entry when the method meets the limit.
The check never rewrites ceilings automatically.

- Names include the PHP namespace and, for methods, the declaring class,
  trait or enum. Moving the file or changing line numbers preserves the match.
  A rename, a changed rule limit or a different namespace requires review.
  Reusing a removed name can reuse its allowance, so remove stale entries.
- Callbacks and anonymous class methods use a source fingerprint within their
  enclosing scope. Inserting a sibling preserves a match. Edits inside an
  anonymous body, including formatting, can produce a new finding.
- If multiple declarations share a key, generation skips them with a warning.
  Checks leave ambiguous findings active, even if only one definition is over
  the limit. Missing or invalid baseline files with `--baseline` return 2.
  Incomplete scans keep all findings and skip matching.
- Combine `--baseline` with `--report-only` to preview enforcement. The report
  still identifies new findings even though a complete scan exits 0.

## Reviewed exceptions

In beta.5, [defer a finding](reference.md#defer-a-finding)
to fill in the table below automatically. An optional `until = "2030-06-01"`
restores enforcement at the start of that day in UTC. Upgrade CI before
adding this field because beta.4 rejects unknown settings.

Use an exception when a specific design is worth keeping. For example, a
reader may need to implement an existing interface. Put all project limits
first and append one `[[exceptions]]` table per decision in `briarpatch.toml`.
Review the change in the pull request. Briarpatch checks the configuration.
Your team decides who can approve it.

```toml
max_parameters = 1

[[exceptions]]
symbol = 'App\Reader::read'
rule = "parameters"
max_score = 2
reason = "The interface requires the stream and its encoding."
```

With this example, `App\Reader::read` may take two parameters. Adding a third
fails an enforced check. Other methods still have a limit of one. No extra
flag is needed. A plain check and a baseline check both respect exceptions.

- Use the exact PHP name, including the namespace and declaring class,
  trait or enum where applicable. Use `App\read` for a namespaced function.
  Single quotes preserve backslashes in TOML. Omit the leading backslash.
  Matching ignores ASCII case. Wildcards and anonymous targets are invalid.
- Use the rule identifier printed in findings, such as `cognitive-complexity`
  or `function-lines`. Choose a positive integer ceiling and a nonblank
  reason. Unknown rules and duplicate symbol and rule pairs fail with exit 2.
- Remove any baseline entry for the same symbol and rule in the same PR.
  A baseline check rejects overlapping allowances. Generating a new baseline
  skips every reviewed pair, including a finding above its approved ceiling.
- Keep the reason suitable for CI logs. Text and JSON reports show it.
  Remove stale exceptions promptly. A new declaration with the same name
  can inherit an old exception.

Complete checks list exceptions in configuration order. JSON adds an
`exceptions` array when the configuration contains reviews. Each entry
contains the configured fields and its status.

| Status | Effect |
| --- | --- |
| `applied` | One declaration exceeded the project limit within the approved ceiling. JSON preserves its location, score and evidence in `finding`. |
| `expired` | The date has arrived and the violation remains active, even in an audit with no score increase. |
| `exceeded` | The score exceeds the ceiling. The violation remains in `findings`. |
| `ambiguous` | Multiple declarations share the name. All violations remain active, even if only one declaration exceeded the limit. |
| `stale` | No matching violation exists. Check for a removed or renamed symbol, an improved score or a disabled rule. |

Stale and ambiguous notices alone do not fail a check. An incomplete scan
skips both baselines and exceptions and exits 2, even with `--report-only`.

## JSON report

Append `--format json` to the check command for one JSON object on standard
output. Redirect it to a file if another step needs to read it. Preserve
the command's exit code. The table shows the default enforced behaviour.

```sh
briarpatch check examples/php --format json
```

```json
{"schema_version":1,"status":"passed","parsed":1,"ignored":0,"findings":[],"errors":[]}
```

| Exit | Status | Meaning |
| --- | --- | --- |
| 0 | `passed` | Analysis completed with no remaining violations. |
| 1 | `violations` | Analysis completed with at least one remaining violation. |
| 2 | `incomplete` | Check the errors. Findings from successfully checked files remain available. |

With `--baseline`, a complete report adds a `baseline` object with a `matched`
count and `stale` and `ambiguous` entry arrays. Those notices alone do not fail
the check. The `findings` array contains remaining violations, with qualified
symbols and a `previous_score` for regressions. A `passed` status can therefore
include existing violations covered by the baseline.

Invalid arguments or output failures can also exit 2 without a usable
report. Treat missing, truncated or unsupported reports as failures.

In schema version 1, `parsed` counts successfully analysed PHP files and
`ignored` counts skipped entries. Use the lengths of `findings` and `errors`
for violation and error counts. Paths are relative to the project root and
use forward slashes. Lines and source byte columns start at one.

Each finding includes `path`, `line`, `column`, `rule`, `symbol`, `score`,
`limit` and an array of evidence in source order.

| Rule | Evidence |
| --- | --- |
| `cognitive-complexity` | Each `decision` gives its location, kind, points and nesting cost. |
| `cyclomatic-complexity` | Each `path` gives its location, kind and points, including the entry point. |
| `function-lines` | `lines` gives the inclusive first and last lines. In beta.5, subtract `nested_lines` when present. |
| `nesting` | `deepest` gives the first location at maximum depth. |
| `parameters` | The score is the count. The evidence array is empty. |
| `duplication` | The score is the token count per copy. Each `copy` has a path, line, column, end_line and end_column. The end is exclusive. |

Duplication groups follow function findings, ordered by the first copy.
Their symbol is `<project>`. The top-level location repeats the first
evidence location. Each group counts as one violation. Reports contain
locations, so consumers can show the matches without storing source text.

An error has a path, message and nullable line and column. Configuration
errors identify `briarpatch.toml`. An empty selection identifies the root
as `.`. Check the status even if the findings array is empty.
