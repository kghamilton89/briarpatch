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

## First experiment in development builds

[Internal class review](../docs/reference.md#review-internal-classes) is opt-in.
The caller identifies a directory with static, application-only use. A
reference anywhere in the project vetoes a candidate, even inside another
unreferenced class. This deliberately misses dead cycles. Raw word matches
also veto candidates where resolution alone loses evidence, including
callback strings and imports.

The [lookup rules](../docs/reference.md#how-lookups-affect-class-review)
use the original call arguments before the symbol report discards them.
The PHP visitor records named class references as before. A separate
word check covers escaped class strings. For computed class operands,
only literal edges constrain the possible runtime name. Check spellings
with and without a leading backslash. An unknown middle can be empty.

A single unbounded lookup or skipped caller can still prevent all class
findings in a framework application. Pair each refinement with a live
target, an unrelated class and a control with no known target. Keep the
default review unchanged until held-out applications yield enough
independently verified candidates to assess precision.

## Framework evidence

Keep possible framework calls separate until Composer requirements and
local definitions are available. An imported alias can resolve to the
framework type, while a local class with the same short name can implement
arbitrary dispatch. Inspect nested expressions even when the outer call
matches. Custom bindings, macros and external subclasses remain a manual
check.

Only the opt-in review reads Blade views in Laravel projects. A supported
view contributes word matches to the same veto as PHP strings. Classify
the entire view before accepting it. A simple first echo cannot make a
later dynamic lookup safe. Keep unsupported views visible in
[coverage](../docs/reference.md#laravel-and-blade) and preserve ordinary
PHP scan counts.

## Interpreting withheld results

The [breakdown](../docs/reference.md#why-class-candidates-were-withheld)
keeps two totals independently checkable. Each unresolved call contributes
one lookup category after package and shadowing checks. Each unresolved
Blade view contributes its first unsupported construct. A change in that
distribution can reflect a later failure in the same view. Compare the
number of fully recognised views and verify the actual candidates.

For a new Blade block, test a caller in a nested branch, remove its only
reference and then replace it with an unknown expression. Check that the
live class, the unrelated class and the project-wide veto behave as expected.
Never render a view to obtain this evidence.

## Checks before widening coverage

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
