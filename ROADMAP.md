# Roadmap

**M0 through [M10](research/symbols.md) are complete.** The working
alpha builds from source and supports baselines, reviewed exceptions,
[opt-in duplicate detection](research/duplication.md) and a diagnostic
[PHP symbol report](docs/symbols.md).

**M11 is complete for advisory dead-code review.** No current category
proves a declaration unused. The [enforcement decision](research/private-methods.md#enforcement-decision)
shows how indirect calls can hide a live private method and its helpers.
[Adjacent reflection lookups](research/private-methods.md#stored-reflectors)
and [inline or stored closure calls](research/private-methods.md#stored-closure-calls)
now keep matching methods off the list when the class is known.
[CI can report candidates](docs/ci.md#dead-code-review)
while still failing incomplete scans.
[Unused-code coverage](research/unused-coverage.md) sets the precision target
for expanding review. Development builds add experimental
[internal class review](docs/reference.md#review-internal-classes).

- [Controlled changes](research/private-methods.md#listing-methods-through-reflection)
  surfaced 76.5% of the original isolated helpers. All 17,470 connected
  probes stayed off the list across ten scenarios.
- An [independent review](research/private-history.md) surfaced three of
  four historical removals in complete trees. A [replay after tracing
  private callback inputs](research/private-history.md#follow-up-after-tracing-private-callback-inputs)
  surfaced all four. Both runs flagged none of the 16 labelled methods
  with callers. Three other candidates needed a naming fix.
- A [follow-up across six more projects](research/removals.md) flagged all
  16 known removals and none of the 21 methods with callers. Tracing
  [calls in included templates](research/removals.md#follow-up-after-tracing-template-calls)
  cleared five false alarms without changing any of those results.
  [Reviewing the other six candidates](research/removals.md#reviewing-the-six-remaining-candidates)
  exposed a gap in `__CLASS__` callback lookup in an earlier revision.
- A [rename study across eight more projects](research/linked.md) flagged
  none of 64 linked methods and 37 after their declarations changed.
  [Tracing conditional callbacks](research/linked.md#follow-up-after-tracing-conditional-callbacks)
  raised that to 39. [Following local variables](research/linked.md#follow-up-after-tracing-local-callbacks)
  raised it to 40 with all 64 originals still clear. [Tracing callback
  tables](research/linked.md#follow-up-after-tracing-callback-tables)
  explained all 64 original uses and left the rename result at 40.
  [Tracing reused callback variables](research/linked.md#follow-up-after-tracing-reused-callback-variables)
  raised it to 42. [Tracing captured closures](research/linked.md#follow-up-after-tracing-captured-closures)
  raised it to 43. [Tracing closure factories](research/linked.md#follow-up-after-tracing-closure-factories)
  raised it to 44. [Checking private table writes](research/linked.md#follow-up-after-checking-private-callback-table-writes)
  raised it to 49 with all 64 originals still clear. All five additional
  cases came from one class. [Checking paths to dynamic callbacks](research/linked.md#follow-up-after-checking-paths-to-dynamic-callbacks)
  raised it to 51 with all 64 originals still clear. [Checking the original
  call sites](research/linked.md#follow-up-at-the-original-call-sites)
  surfaced six more broken references, bringing combined coverage to 57/64.
  [Checking instance call sites](research/linked.md#follow-up-at-instance-call-sites)
  added five more for 62/64. [Checking literal callback arrays](research/linked.md#follow-up-on-literal-callback-arrays)
  raised coverage to 63/64. Declaration review alone remains at 51/64.
- A [fresh rename study](research/replication.md) surfaced 111/125
  changes across 15 projects. Declaration review caught 97 and exact
  call-site warnings caught 66, with 52 in common. None of the 125
  original methods was flagged. One incomplete project was excluded.
  [Tracing private static instances](research/replication.md#follow-up-on-private-static-instances)
  added three callback warnings for 114/125 on the same sample.
  [Checking literal callback arrays](research/replication.md#follow-up-on-literal-callback-arrays)
  brought the same replay to 116/125.
- A [callback study on ten more projects](research/callback-holdout.md)
  found no change to the private review lists across 9,233 files.
  Controlled changes exposed four missed links when a local variable
  was assigned inside a branch or loop. [Following those assignments](research/callback-holdout.md#follow-up-after-tracing-assignments-inside-blocks)
  recovered all four links and left all seven data-only controls clear.
  [Reviewing the seven original candidates](research/callback-holdout.md#reviewing-the-seven-candidates)
  found six likely unused methods and one called through a test wrapper.
- The [named function study](research/file-paths.md#named-functions-in-included-files)
  surfaced all five deliberate naming mistakes. The report shows where
  other files load a candidate's file.
- [File reachability](docs/symbols.md#file-reachability) remains diagnostic.
  The [registration study](research/file-paths.md) recovered 164 controller
  paths with configured entry points. The 89 phpMyAdmin controllers still
  need a configured route file.

**M12 is complete for the initial Laravel scope.** The
[Laravel support matrix](docs/laravel.md) covers six snapshots of three
applications on Laravel 10 through 13. The [offline study](research/file-paths.md#laravel-support-matrix)
checks provider files, route registrations, console commands and policies.
Computed route paths still need explicit entry points.

**M13 is complete.** The [performance and reliability study](research/performance.md)
covers five pinned projects and two generated workloads. Each of the 28
measurements produced identical output and exit codes over six runs.
Eight incomplete scans returned explicit errors. The timings cover fresh
processes with the operating system's file cache intact.

A [local replay of nine merged pull requests](research/pull-requests.md)
caught three score increases despite unchanged finding totals. The
Action and CLI agreed on all nine changes in both modes.

**M14 is complete.** [Beta.2](https://github.com/kghamilton89/briarpatch/releases/tag/v0.9.0-beta.2)
is the first public release. The [release workflow](https://github.com/kghamilton89/briarpatch/actions/runs/52967035321)
tested native builds on Linux, macOS and Windows, the [Composer package](docs/composer.md)
and the [Homebrew formula](docs/homebrew.md). All six public files matched
the [verified downloads](docs/verify.md) from the tagged commit.
We verified that the [local install](https://briarpatch.dev/docs/#build-locally)
and [GitHub Action](https://briarpatch.dev/docs/ci/) examples both pinned
that commit. See the [release procedure](CONTRIBUTING.md#prepare-a-release)
for the rehearsal and signing steps.

**M15 is underway.** Collect [first-run feedback](https://github.com/kghamilton89/briarpatch/issues/new?template=feedback.md)
from independent projects. Check where setup stalls, which findings change
a review decision and which ones developers dismiss. Reproduce unexpected
results on small examples before changing the rules. The v1.0 review also
covers dependencies, licences, compatibility and security reporting.

An [eight-project replay](research/beta-history.md) found four of five
labelled unused methods on complete scans. Four projects had parse errors,
including all three with broken calls. In Moodle, excluding the affected
files hid the only place in the sample that created a `file_storage` object.
A [follow-up on recent fixes](research/beta-calls.md) caught three of four
distinct broken methods. An unresolved parent left six calls to the fourth
method unreported.

A [fresh comparison with beta.2](research/fresh.md) surfaced 112 of 149
controlled renames, up from 87. Named static calls accounted for 24 of
the 25 gains. Only one of five independently selected upstream fixes
triggered a warning. A [replay with local instance review](research/fresh.md#follow-up-on-locally-constructed-objects)
caught two of those five fixes. All five repaired selections remained
clear of missing-method warnings.

These are planning estimates in focused engineering days, including verification.
Version numbers indicate scope, not release dates. Complexity measures the
implementation challenge. Risk measures the potential for misleading results,
disruption or expensive rework. See the [risk register](docs/risks.md) for
mitigations. Revisit estimates after the parser evaluation and alpha.

## v0.1 · Working alpha

| ID | Deliverable | Complexity | Risk | Days | Evidence needed to finish |
| --- | --- | --- | --- | --- | --- |
| M0 | Repository and build | Low | Low | Done | The Rust build and checks pass on GitHub Actions. |
| M1 | Parser decision | High | Critical | 2–4 | Compare viable parsers on the same fixtures, review licences and record a reproducible decision with rejected alternatives. |
| M2 | Project discovery and parsing | Medium | High | 3–5 | Account for included, ignored and failed PHP files. Verify paths and source locations on a real project. |
| M3 | Engine and configuration | High | High | 3–5 | Run a rule through shared configuration and finding types. Reject invalid settings and produce stable output across repeated runs. |
| M4 | Function health | Medium | Medium | 3–5 | Hand-check length, nesting, parameters and cyclomatic complexity on functions and methods at and beyond each limit. |
| M5 | Cognitive complexity | High | High | 4–7 | Match hand-scored fixtures and explain each point. Document the treatment of PHP-specific syntax and unresolved recursion. |
| M6 | CI and reporting | Medium | Medium | 3–5 | Run a sample PHP project locally and in GitHub Actions. Verify passing, violating and incomplete analyses, including text and JSON output. |
| M7 | Alpha calibration | Medium | High | 2–4 | Run in report-only mode on a real application and unrelated public PHP projects. Review false positives, timings, memory and proposed defaults. |

Build the first cognitive complexity example through M2–M6 before broadening
rule coverage. A successful build of Briarpatch itself only satisfies M0.

## v0.2–v1.0 · Adoption and reliability

| ID | Deliverable | Complexity | Risk | Days | Evidence needed to finish |
| --- | --- | --- | --- | --- | --- |
| M8 | v0.2 · Baselines and exceptions | High | High | 3–6 | Moving unchanged code preserves its baseline match. A worsening score is visible. Stale and ambiguous exceptions are reported. |
| M9 | v0.3 · Duplication | Very high | High | 5–10 | Report verified matching ranges across files, group overlaps and measure behaviour on repeated boilerplate. |
| M10 | v0.4 · Symbol resolution | Very high | Critical | 7–12 | Resolve representative Composer, namespace, trait and inheritance cases. Retain uncertainty for dynamic references. |
| M11 | v0.4 · Dead code | Very high | Critical | 7–15 | Separate proven unused cases from uncertain references. Check both false positives and missed findings against labelled examples. |
| M12 | v0.5 · Laravel support | Very high | Critical | 5–10 | Keep framework-invoked code reachable on versioned fixtures. Publish a support matrix and document unsupported patterns. |
| M13 | Performance and reliability | High | High | 4–8 | Publish cold and repeat-run measurements. Verify deterministic results and explicit errors on incomplete inputs. |
| M14 | v0.9 · Distribution and docs | Medium | Medium | 4–7 | Smoke-test Linux, macOS and Windows binaries, release verification, Composer and Homebrew installs, the GitHub Action and PR annotations. Publish setup and rule guides at briarpatch.dev. |
| M15 | v1.0 · Stabilisation | High | High | 5–10 | Triage beta feedback across independent projects, review licences and dependencies, document compatibility and security reporting, and rehearse a release. |

The initial ranges sum to **20–35 days through alpha** and **60–113 days
through v1.0**. Time waiting for external feedback is additional. Validate
each release on its own merits before expanding the [product scope](PROJECT.md).
