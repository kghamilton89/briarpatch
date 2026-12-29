# Checking a PHP project in GitHub Actions

Commit a [briarpatch.toml](../README.md#function-health) at the root of
the PHP repository. Checks apply to the whole selected project, including
existing violations. Baselines are planned for M8.

While Briarpatch is in development, build from a reviewed commit. Create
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

When adopting Briarpatch, add `--report-only` to the final command in the
workflow. Pin a revision that includes this option. Review the
[initial limits](../research/calibration/README.md) against your own code.

```sh
./briarpatch/target/release/briarpatch check app --report-only
```

A completed scan exits 0 even with findings. The text and JSON stay identical
to the enforced run, including JSON status `violations`. Consumers should
read the report to determine whether there were findings. Configuration
errors, incomplete scans and output failures still exit 2. Remove the flag
when the team is ready to enforce the configured limits.

## JSON report

Append `--format json` to the check command for one JSON object on standard
output. Redirect it to a file if another step needs to read it. Preserve
the command's exit code. The table shows the default enforced behaviour.

```sh
./target/release/briarpatch check examples/php --format json
```

```json
{"schema_version":1,"status":"passed","parsed":1,"ignored":0,"findings":[],"errors":[]}
```

| Exit | Status | Meaning |
| --- | --- | --- |
| 0 | `passed` | All selected files were checked and within limits. |
| 1 | `violations` | Analysis completed and at least one limit was exceeded. |
| 2 | `incomplete` | Check the errors. Findings from successfully checked files remain available. |

Invalid arguments or output failures can also exit 2 without a usable
report. Treat missing, truncated or unsupported reports as failures.

In schema version 1, `parsed` counts successfully analysed PHP files and
`ignored` counts skipped entries. Use the lengths of `findings` and `errors`
for violation and error counts. Paths are relative to the project root and
use forward slashes. Lines and UTF-8 byte columns start at one.

Each finding includes `path`, `line`, `column`, `rule`, `symbol`, `score`,
`limit` and an array of evidence in source order.

| Rule | Evidence |
| --- | --- |
| `cognitive-complexity` | Each `decision` gives its location, kind, points and nesting cost. |
| `cyclomatic-complexity` | Each `path` gives its location, kind and points, including the entry point. |
| `function-lines` | `lines` gives the inclusive first and last lines. |
| `nesting` | `deepest` gives the first location at maximum depth. |
| `parameters` | The score is the count. The evidence array is empty. |

An error has a path, message and nullable line and column. Configuration
errors identify `briarpatch.toml`. An empty selection identifies the root
as `.`. Check the status even if the findings array is empty.
