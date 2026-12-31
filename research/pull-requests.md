# Replaying nine merged PHP pull requests

Would a team adopting a baseline see changes worth reviewing on its next
pull request? We ran [Briarpatch at 8d70e97](https://github.com/kghamilton89/briarpatch/commit/8d70e979a08729e26e686ddc23617cdf8ba15686)
on nine pairs of public source trees. We used the original PHP files without seeding faults.
Each baseline came from the first parent of the linked merge revision.

Eight changes passed. One raised three findings in two methods. A full
scan counted 1,252 findings across the nine parents and the same number
across the nine merges. Comparing totals alone would have missed all
three increases.

| Pull request | Merge | Directory | PHP files | Changed | Parent findings | Regressions |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| [getkirby/kirby #9318](https://github.com/getkirby/kirby/pull/9318) | [`f9f66c35`](https://github.com/getkirby/kirby/commit/f9f66c35c5853b1d015f2c571be80d20be842fc4) | `src` | 670 | 20 | 130 | 0 |
| [larastan/larastan #2726](https://github.com/larastan/larastan/pull/2726) | [`596cd394`](https://github.com/larastan/larastan/commit/596cd394b80bedc2d143992d785b8f3219c792d9) | `src` | 187 | 2 | 70 | 3 |
| [phpbench/phpbench #1162](https://github.com/phpbench/phpbench/pull/1162) | [`a745fa34`](https://github.com/phpbench/phpbench/commit/a745fa340629d0b2cba5197e44b1a9428797ba1b) | `lib` | 465 | 3 | 39 | 0 |
| [rectorphp/rector-src #9569](https://github.com/rectorphp/rector-src/pull/9569) | [`8bea012e`](https://github.com/rectorphp/rector-src/commit/8bea012e8dde9b405310adb975eb0569ee0576ef) | `src` | 445 | 1 | 92 | 0 |
| [thephpleague/flysystem #1932](https://github.com/thephpleague/flysystem/pull/1932) | [`53fd5d4a`](https://github.com/thephpleague/flysystem/commit/53fd5d4aa1946d00b12406ad21743146b952aa79) | `src` | 187 | 2 | 10 | 0 |
| [phpDocumentor/phpDocumentor #4235](https://github.com/phpDocumentor/phpDocumentor/pull/4235) | [`d7d6e7bc`](https://github.com/phpDocumentor/phpDocumentor/commit/d7d6e7bc2c005ca406619de9beef9c51c98d60d7) | `src` | 387 | 1 | 15 | 0 |
| [brefphp/bref #2442](https://github.com/brefphp/bref/pull/2442) | [`c93c9cb7`](https://github.com/brefphp/bref/commit/c93c9cb7ff1ceb8266358fc1dcfafd385ab1421a) | `src` | 53 | 1 | 2 | 0 |
| [snipe/snipe-it #20379](https://github.com/snipe/snipe-it/pull/20379) | [`4c02b32e`](https://github.com/snipe/snipe-it/commit/4c02b32ebca459679f0635c751374da3e2deec42) | `app` | 944 | 2 | 725 | 0 |
| [pimcore/pimcore #19905](https://github.com/pimcore/pimcore/pull/19905) | [`b0220647`](https://github.com/pimcore/pimcore/commit/b0220647d920ca4037877cfd313c60cb8d318f28) | `lib` | 676 | 1 | 169 | 0 |

## What a reviewer would see

The Larastan change added support for more schema operations. Both
methods already exceeded a limit of 15. We checked the score changes
against the source diff and the evidence in the JSON report.

| Method | Score | Before | After | Added decisions |
| --- | --- | ---: | ---: | --- |
| `SchemaAggregator::addUpMethodStatements` | Cyclomatic | 22 | 27 | Five more conditions in a `match` |
| `SchemaFingerprinter::addStatement` | Cognitive | 16 | 17 | One additional `&&` sequence |
| `SchemaFingerprinter::addStatement` | Cyclomatic | 19 | 22 | Two `??` operators and one `&&` |

A reviewer can decide whether the extra branches warrant splitting
either method. We did not run the PHP application or test its behaviour.

## Why the review directory matters

All nine advisory reports were identical between parent and merge.
No missing method warnings or private method candidates appeared.
Three named functions came up for review.

- In Flysystem, `src/` contains two test helpers whose callers live in
  [mocked-functions.php](https://github.com/thephpleague/flysystem/blob/53fd5d4aa1946d00b12406ad21743146b952aa79/mocked-functions.php#L6-L10)
  at the repository root. Adding that file to the scan cleared both
  warnings. Scanning all 196 PHP files also cleared them. Taking just
  that file out brought both warnings back, on both revisions.
- In Snipe-IT, the scan found no caller for
  [`App\Models\a`](https://github.com/snipe/snipe-it/blob/4c02b32ebca459679f0635c751374da3e2deec42/app/Models/SnipeSCIMConfig.php#L23)
  in `app/`. Its runtime use remains unconfirmed.

A narrow directory can work well for enforcing complexity limits.
For a removal decision, include entry points and callers outside it.
[Review remains advisory](../docs/ci.md#dead-code-review).

## How to repeat the checks

1. Build the pinned Briarpatch revision with `cargo build --locked --release`.
   Use the linked merge commit and its first parent from Git. Verify
   the changed paths against the pull request. Flysystem's download
   archive omitted both changed files through export rules.
2. For each revision, copy regular PHP files under the listed directory
   into a separate temporary root, preserving repository-relative paths.
   Use the [source selection exclusions](calibration/validation.py)
   for test, tests, fixtures, vendor, node_modules and .git directories.
   Include the root `composer.json`. Verify paths and file contents
   against each Git tree. No target project code needs to run.
3. Put the [five starting limits](../docs/reference.md#function-health)
   in `briarpatch.toml` in both roots. Use 80 lines, 7 parameters, depth 4
   and 15 for both complexity scores. Leave duplication checks off.
4. Set `base` and `head` to those temporary roots. Run the following
   from the Briarpatch checkout, recording each exit status.

```sh
bp=target/release/briarpatch
"$bp" check "$base" --format json
"$bp" check "$head" --format json
"$bp" baseline "$base"
"$bp" check "$base" --baseline --format json
cp "$base/briarpatch.baseline.json" "$head/"
"$bp" check "$head" --baseline --format json
"$bp" check "$head" --baseline --format json --report-only
"$bp" review "$base"
"$bp" review "$head"
```

All nine baselines passed on their own parent. Both modes produced
identical JSON on the merges. No selected PHP files were ignored and
all scans completed.

We also ran [the Action entry point](../scripts/action.cjs) locally
under Node 24 with the merge root as the workspace, path `.`, baseline
and review enabled, in both modes. Each run used a separate temporary
directory for runner output and the step summary. All 18 matched the CLI reports
and exit codes. The three Larastan annotations pointed to the expected
files and lines. They appeared as warnings in report-only mode and
errors in enforced mode.

This is a convenience sample of 33 changed PHP files across 4,014
selected files per revision. We selected one recent merged change per
project, preferring the default branch. The replay measures local
behaviour. Hosted runner integration, developer responses and the
frequency of real defects remain unmeasured.

## Upgrading from beta.1 to beta.2

We repeated the comparison with the released source revisions for
[beta.1](https://github.com/kghamilton89/briarpatch/commit/78d306b4fd42b09170da54cdcec85591975ff4c9)
and [beta.2](https://github.com/kghamilton89/briarpatch/commit/2ab81bc3286b33d013a8cd53c1bacabf397363fb).

For each pair above, start with fresh copies of the selected files and
the same five limits. Generate the baseline on the parent with beta.1
and copy it unchanged to the merge. Run both binaries on each revision
with `check . --baseline --format json`. Compare exit codes and decoded
reports. On the merge, repeat without `--baseline` to check findings
that a saved allowance could hide.

Beta.2 read all nine beta.1 baselines (1,252 entries). Both versions
passed every parent and flagged the same three increases on Larastan.
The exit codes and JSON objects matched in all 27 comparisons. This
exercise covers the five function rules. It excludes duplication,
reviewed exceptions and advisory review.
