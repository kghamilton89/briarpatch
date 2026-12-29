# Briarpatch

Briarpatch is a free, [MIT-licensed](LICENSE) code health project for PHP.
The goal is to catch maintainability regressions in pull requests and let
developers reproduce each finding locally. The [README](README.md) describes
what works today. This document describes what we intend to build.

## The experience we want

A team adopting Briarpatch on an established application should be able to
record existing findings, agree on limits and enforce them on the next change.
When a check fails, the developer should see what changed, where it happened
and why it matters. A reviewer should have enough evidence to challenge the
finding or accept a narrowly scoped exception.

One installation and one project configuration should cover the workflow.
The same revision, inputs and settings must produce the same findings and
outcome in CI and on a developer's machine. Analysis should run offline,
without a PHP runtime, an account or a hosted service. Telemetry is off by default.

## What makes a finding useful?

- **Explain the result.** Show the rule, source location and evidence. For a
  complexity finding, show which decisions added points and how nesting affected them.
- **Preserve readability.** A shorter function can be harder to follow. Use
  scores to guide review and allow a reasoned exception when keeping code
  together makes it easier to understand.
- **Respect uncertainty.** A framework may invoke a method indirectly.
  Uncertain dead code findings stay advisory. Never automatically delete code.
- **Make failures visible.** An incomplete scan cannot establish that a project
  passed. Distinguish tool errors from policy violations.
- **Measure the cost.** Track time and peak memory on representative PHP
  projects alongside correctness. Publish the conditions behind performance claims.

## Release scope

**First usable alpha.** Check function and method length, nesting, parameter
count, cyclomatic complexity and cognitive complexity. Support configurable
limits, human-readable and JSON reports, local execution and GitHub Actions.
Prove the full workflow with one rule first.

**MVP (1.0).** Add baselines, reviewed exceptions, duplication detection,
Composer-aware symbol resolution, conservative dead code checks and an initial
Laravel integration. Ship tested binaries, CI annotations and a rule reference
that describes limitations as clearly as supported cases.

**Later candidates.** Symfony and additional framework integrations,
architectural boundaries, dependency cycles, editor integrations and historical
trends. Prioritise these using feedback from real projects.

**Outside the MVP.** Formatting, general type checking, vulnerability scanning,
automated rewrites, hosted dashboards, paid services and other languages.

See the [roadmap](ROADMAP.md) for acceptance criteria, the
[architecture proposal](ARCHITECTURE.md) for design choices and the
[risk register](docs/risks.md) for cases that need particular care.
