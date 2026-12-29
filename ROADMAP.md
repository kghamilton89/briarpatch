# Roadmap

**M0 through [M10](research/symbols.md) are complete.** The working
alpha builds from source and supports baselines, reviewed exceptions,
[opt-in duplicate detection](research/duplication.md) and a diagnostic
[PHP symbol report](docs/symbols.md).

**M11 is in progress.** The [private method review](research/private-methods.md)
traces chains and cycles and covers [indirect calls](research/private-methods.md#indirect-calls).
[Controlled changes](research/private-methods.md#controlled-changes)
surfaced 76.5% of isolated helpers after accounting for [computed method names](research/private-methods.md#computed-method-names).
All 15,723 connected controls stayed off the review list.
An [independent review](research/private-history.md) surfaced three of four
historical removals in complete trees and flagged none of the 16 labelled
methods with callers. Three other candidates needed a naming fix.
The [advisory report](docs/symbols.md#private-method-review) now shows
locations, reasons and immediate private callers. It distinguishes missing
references from isolated chains, cycles and self-references. A missing
reference alone cannot prove a declaration is unused.

The [project review](docs/symbols.md#named-function-review) also checks
named functions across files. [File includes](docs/symbols.md#file-includes)
now trace possible paths from Composer startup files to indirectly loaded
helpers. [Class references](docs/symbols.md#class-references) link named
uses to candidate files. [File reachability](docs/symbols.md#file-reachability)
now traces possible paths from web and command entry points and Composer
startup files. A [registration study](research/file-paths.md) found
missing paths to 164 registered controllers. [Configuring three route
files](docs/symbols.md#configured-entry-points) recovered all 164 paths
without changing Composer manifests. The 89 phpMyAdmin controllers
still need a configured route file.

The [named function study](research/file-paths.md#named-functions-in-included-files)
found four test helpers with no visible caller in a file loaded by two
tests. The text review now shows those load sites. All five BookStack
controls stayed off the list and all five deliberate naming mistakes
surfaced. Next, decide which findings can establish unused code within a
defined scope. Keep untraced files and uncertain uses out of enforcement.

**M12 is complete for the initial Laravel scope.** The
[Laravel support matrix](docs/laravel.md) covers six snapshots of three
applications on Laravel 10 through 13. The [offline study](research/file-paths.md#laravel-support-matrix)
checks provider files, route registrations, console commands and policies.
Computed route paths still need explicit entry points.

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
