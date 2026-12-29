# Risk register

Use this register when reviewing the [roadmap](../ROADMAP.md). The ratings
describe what could go wrong before mitigation. Reassess them using the
evidence from each milestone.

## Critical risks

| Risk | Milestones | How to detect it | Response |
| --- | --- | --- | --- |
| A partial scan passes CI | M2–M6, M13 | A malformed, missing or unreadable file vanishes from a scan. | Track discovery and parse outcomes. Exercise mixed failures and return an analysis error even when other files pass. |
| Parser limitations force a rewrite | M1–M3 | A candidate loses source ranges, silently accepts unsupported syntax or leaks its types into unrelated rules. | Apply the [parser evaluation](../ARCHITECTURE.md#parser-evaluation) before selection. Keep the integration small and rerun fixtures on upgrades. |
| Live code is reported as unused | M10–M12 | Known calls through traits, dynamic dispatch, routes or framework hooks are missed. | Reduce confidence, keep uncertain results advisory and add a reproducer before enabling enforcement. Never delete code automatically. |
| Untrusted projects trigger execution | M2, M10, M12, M14 | Analysis needs to bootstrap a framework, run Composer scripts or load project code. | Read project sources and metadata as data. Verify scans work offline without application credentials or a PHP runtime. |
| Scope obscures whether the tool works | M1–M15 | Work expands into new integrations before a real PR can both pass and fail. | Complete the [first acceptance case](../ARCHITECTURE.md#first-acceptance-case) before broadening rule coverage. Defer adjacent products. |

## High risks

| Risk | Milestones | How to detect it | Response |
| --- | --- | --- | --- |
| Scores reward unreadable rewrites | M4–M8 | Clear code gets split solely to satisfy a number. | Explain each point, review real examples, calibrate defaults and permit scoped exceptions with reasons. |
| Baselines mask deterioration | M8 | A moved finding is duplicated, or a higher score silently passes. | Check movement, regression, removal and ambiguous matches separately. Surface stale exceptions. |
| Duplication checks overwhelm reviewers or runners | M9, M13 | Boilerplate produces many overlapping reports or memory growth. | Verify candidate matches, group ranges and benchmark repetitive files before changing defaults. |
| Local results diverge from CI | M3–M7, M13 | Paths, ordering, parallelism or stale caches change results. | Compare normalised reports and exit status on identical inputs across runners, including a clean run. |
| A dependency or release is unsafe to distribute | M1, M14–M15 | Unclear licence terms, unresolved advisories or unverifiable binaries. | Record dependency provenance, review updates, verify checksums and release provenance, and hold affected releases. |
| Private project data becomes public | M1, M7, M15 | A report or reproducer includes customer code, credentials or identifying paths. | Use synthetic fixtures or redistributable public examples. Keep private measurements local and publish only approved aggregates. |
| Integration maintenance grows unchecked | M12–M15 | Framework updates invalidate findings or a release depends on one maintainer's machine. | Maintain a [versioned support matrix](laravel.md), reproducible release instructions and documented limitations. |

## Adoption risks

A small sample can bias the product toward one framework. During M7 and M15,
compare onboarding effort, false positives and actionable findings across
independent projects. Track why maintainers disable a rule. Prioritise fixes
where users cannot trust or reproduce a result.
