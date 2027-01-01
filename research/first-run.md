# First run on large PHP projects

We scanned two public source archives without installed dependencies or
project-specific settings. Each project used the same suggested limits.
Only Briarpatch ran. We treated PHP as input data.

| Project and revision | PHP files | Function findings | Duplicate groups | Ranked groups | Previous median | Ranked median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Firefly III](https://github.com/firefly-iii/firefly-iii/tree/37a3ffe413aced383cc3f3037b79030f5e2ee26a) | 1,415 | 286 | 154 | 336 | 489 ms | 489 ms |
| [Laravel framework](https://github.com/laravel/framework/tree/9956ba446f30ec93eea79912ab27cc3e41206486) | 1,706 | 162 | 37 | 156 | 514 ms | 495 ms |

Build with `cargo build --release --locked` at b4b779f and on the ranked
overview branch. From each unpacked root run each binary with no arguments
five times, alternating order. Time the entire process with output captured,
after warming the filesystem with JSON and text runs. These are local macOS
arm64 measurements. Small differences can reflect normal variation.

Compare `--format json` across builds. Both projects retained identical
findings, reviews, exceptions, settings, file counts and errors. The review
had zero actionable candidates in these archives. Uncertainty remained
visible for 31 and 52 candidates respectively. Every finding index appeared
once in the new priorities, repeated reports matched, and `--all` showed all
groups. The first five groups pointed to five different files on each project.

Grouping reduces repeated navigation. For example, Firefly III's
`updateCollector` at `app/Support/Search/OperatorQuerySearch.php:1294`
exceeded three limits. Read those scores together before deciding whether
the code needs changes. A high score alone does not establish a defect.

## Nextcloud and tooling stubs

We scanned the [Nextcloud server archive](https://github.com/nextcloud/server/tree/75089ca7d2b9b047a74c9fb628a654a37d9acfbf)
without installing dependencies or initialising submodules. The default
overview at 00438b2 and the version with explicit exclusions both exited 2
with identical JSON. Two stub files declare alternative method signatures,
`Imagick::count` at `build/stubs/imagick.php:448` and `IntlCalendar::set` at
`build/stubs/intl.php:3101`. No advisory candidates were returned.

From the extracted archive root, run the following with a release build.

```sh
briarpatch --exclude build/stubs
briarpatch --exclude build/stubs --format json
```

The narrower scan covered 6,144 PHP files, 40,540 callables and 902,599
physical lines. Its 2,008 function findings, 817 duplicate groups and
17 advisory findings produced 2,141 ranked groups. There were 152 uncertain
candidates. We compared the entire JSON result to the merged binary on a
second copy extracted without `build/stubs`. Only the exclusion metadata
and ignored counts differed.

Three warm text runs took 6.08, 5.62 and 6.80 seconds on macOS arm64.
Peak resident memory measured with `wait4` ranged from 389 to 553 MiB.
These measurements include process startup and output redirected to a file.

At e182f9c, two of the first five groups were Composer support files and
one was a test data provider. Prioritising project code kept the missing
method at the top and surfaced the schema migration, sharing backend,
server registration and mail search. All 2,141 groups remained available,
including 987 test or fixture groups and 72 Composer groups. The first
five on Laravel and Firefly III stayed the same.

### Reading order after beta.4

The starter settings at `4264058` produced 2,682 health and duplication
findings plus 17 advisory findings in 2,008 groups on the same scoped
Nextcloud archive. The difference from the earlier run comes from the
[new starter settings](../docs/reference.md#nested-callables). Comparing
the ranking change against `4264058` preserved every finding, score,
location and review record. The original missing method still led. The
955-line schema migration moved behind application code. The new shortlist
included the sharing backend, mail search, user search and users controller.

On the same Laravel and Firefly III archives as above, all 142 and 324
groups respectively remained available. Laravel kept its first five files.
In Firefly III a duplicate in `TagController.php` replaced the path-count
finding in `helpers.php` in fifth place. A focused cyclomatic view still
shows that finding. This comparison checks ordering and evidence retention.
It does not establish that the higher-ranked code needs a rewrite.

### Repeat the large-project check

On macOS or Linux, extract the linked archive into a fresh directory without
adding dependencies or a configuration file. From the Briarpatch repository
root, run these commands with Python 3.9 or later.

```sh
cargo build --locked --release
python3 -B research/calibration/nextcloud.py /path/to/extracted/server
```

This offline check verifies the two diagnostics before narrowing the scan.
It measures three scoped JSON runs, compares their reports, validates coverage
and checks that every finding is ranked once. Review the printed first five
locations and investigate differences before updating expectations. Compare
timings on the same machine and with the same output format.

## Memory during the combined overview

Profiling the Nextcloud archive showed peaks while combining per-file
streams and separating static and instance calls. The scanner now reserves
space for the known number of calls and tokens, releases per-file buffers
as their contents move into the report and keeps the original call buffer
for instance methods. Static calls move to a separate list in source order.

| Project | Previous median | New median | Previous peak | New peak |
| --- | ---: | ---: | ---: | ---: |
| Firefly III | 524 ms | 518 ms | 113 MiB | 109 MiB |
| Laravel framework | 525 ms | 514 ms | 109 MiB | 103 MiB |
| Nextcloud with tooling stubs excluded | 5,614 ms | 5,159 ms | 556 MiB | 513 MiB |

We compared the release build at 5393266 with the buffer changes on macOS
arm64. Run each build three times in each archive root using `--format json`,
adding `--exclude build/stubs` only for Nextcloud. Alternate the order
of the two binaries each round. The values above are median wall time
and maximum resident memory measured with `wait4`. Compare the output
bytes on every run. Results matched throughout. Peak memory varies with
machine load, so these numbers do not establish a memory ceiling.

We also compared the overview, symbol report and advisory JSON for
10,000 files generated by [the performance runner](calibration/performance.py).
All three outputs were byte-identical across builds.

## Repeat scans and duplicate detection

The duplicate detector doubles the prefix length on each pass. Once two
prefixes differ, their order is settled for every longer prefix. Sorting
only tied runs after the first pass reduced elapsed time on these archives.

| Project | 83b0576 median | Tied runs median | Previous peak | Tied runs peak |
| --- | ---: | ---: | ---: | ---: |
| Firefly III | 540 ms | 346 ms | 110 MiB | 109 MiB |
| Laravel framework | 593 ms | 314 ms | 104 MiB | 103 MiB |
| Nextcloud with tooling stubs excluded | 5,817 ms | 2,786 ms | 497 MiB | 514 MiB |

We ran the same three-round alternating JSON comparison on macOS arm64.
All reports were byte-identical across builds and repetitions. The measured
Nextcloud peak increased by 17 MiB in this comparison. Both peaks fall
within the variation seen across previous runs. The algorithm retains
the same arrays and worst-case complexity.

### One-file edit

From the repository root, use the same pinned Nextcloud archive as above.
The runner works in a temporary copy. It changes one logical operator
to a comparison in `MailPlugin.php`, preserves byte length and modification
time and checks that the cognitive score falls by one. It verifies
that restoring the original file restores the complete report. Each run
starts a fresh process. The second mode disables only duplication to
isolate the cost of tokenisation and matching.

```sh
cargo build --locked --release
python3 -B research/calibration/repeat_scans.py /path/to/extracted/server
```

On 83b0576, the median edited scan took 6,559 ms with duplication and
720 ms without it. With the tied-run sorter the same medians were
2,339 ms and 699 ms. Unchanged scans with all checks took 7,421 ms on
83b0576 and 2,708 ms with the new sorter. These are separate runs from
the table. The timing gap
makes the duplicate index a priority for incremental work. Caching only
per-file scores would still leave project-wide matching on every run.
A future cache must detect changed content even when timestamps and file
sizes are identical. Duplicate groups also depend on other files, since a
new longer match can displace an existing shorter one.
