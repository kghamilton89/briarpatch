# Working on Briarpatch

Read [PROJECT.md](PROJECT.md) for scope and [ROADMAP.md](ROADMAP.md) for the
current milestone. Check [ARCHITECTURE.md](ARCHITECTURE.md) and the
[risk register](docs/risks.md) before changing analysis behaviour. Distinguish
planned features from commands that work today.

## Engineering decisions

- Keep CI and local use on the same analysis path. A developer must be able to
  reproduce a failed check with the same project inputs and settings.
- Prefer readable code to a lower score. Introduce abstractions when they
  clarify an existing responsibility. Avoid speculative plugins and services.
- Parse source as data. Do not execute a target application's PHP, bootstrap
  its framework or send source to an external service.
- Preserve evidence and source locations. Incomplete analysis is an error.
  Uncertain reachability cannot justify an enforced dead code finding.
- Review licence, maintenance and build cost before adding dependencies.
  Record consequential choices and their trade-offs near the design they affect.

## Verification and handoff

- Use the pinned toolchain and the [development checks](README.md#development-checks)
  for Rust changes. For documentation changes, check links and examples.
- Choose tests that prevent real regressions. For a rule change, use minimal
  PHP examples that demonstrate a finding and a closely related passing case.
  Show scoring changes by hand. Reuse existing fixtures where possible.
- For changes to CI behaviour, compare exit status and findings locally and in
  a sample project. A green build of the analyser alone proves only that it builds.
- Use synthetic or public fixtures with suitable redistribution rights. Keep
  private application code, paths, credentials and logs out of the repository.
- Keep PRs reviewable. Report verification, remaining uncertainty and any
  changes to user-visible behaviour. Mark milestones complete only with evidence.
