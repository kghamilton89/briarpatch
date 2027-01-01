# Expanding unused-code review

Prefer a missed candidate to a false accusation of dead code. A developer
may delete a working feature on the strength of a plausible finding.
[Coverage](../docs/reference.md#read-unused-code-coverage) records what the
current review assessed. It makes no claim about precision or recall.

## Lessons from other analysers

- [PHPStan](https://phpstan.org/developing-extensions/always-used-methods)
  allows extensions to mark private methods used through reflection.
  A missing call site alone gives incomplete evidence.
- [Psalm](https://psalm.dev/docs/running_psalm/issues/PossiblyUnusedMethod/)
  distinguishes possibly unused methods and recognises public APIs that
  external consumers can call.
- [ShipMonk](https://github.com/shipmonk-rnd/dead-code-detector) models
  framework uses through providers. Registration can supply the only
  evidence that a listener runs.
- [Fallow](https://fallow.tools/docs/analysis/dead-code/) warns about results
  when it cannot identify entry points. Missing roots can make an entire
  reachable graph look unused.

## Proposed checks before widening coverage

Start with class declarations in applications. Evaluate public and protected
methods separately. Keep every new category advisory.

1. Establish entry points and scope. Withhold candidates where missing roots,
   excluded callers or externally consumed APIs make reachability unclear.
2. Check imports, inheritance, contracts, callbacks, framework registration,
   configuration and reflection. Keep plausible dynamic targets and their
   reachable helpers uncertain. Leave unsupported categories outside review.
3. Pair each candidate fixture with a live control whose only caller exercises
   one of those paths. Remove the caller and check the result again. Include
   cycles and verify the original declaration location.
4. Manually trace proposed candidates on held-out projects. Record confirmed
   unused, confirmed live and unresolved cases separately. Count missed known
   examples too. Narrow the rule for confirmed false positives and add a
   regression test before enabling it. Never recommend automatic deletion.
