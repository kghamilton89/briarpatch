# Architecture proposal

Briarpatch can [discover and parse PHP files](README.md#check-project-discovery-and-parsing).
The design below describes the
[planned analysis workflow](ROADMAP.md). The [M1 decision](docs/parser-decision.md)
selects php-rs-parser for M2. Supported PHP versions, configuration syntax
and the public report schema remain open.

## First acceptance case

Use a limit of **2** for this example only. Both functions return the same
answer for all four pairs of Boolean arguments. The second requires a reader
to keep an additional condition in mind.

```php
<?php
function canPublish(bool $verified, bool $blocked): bool
{
    if (!$verified) {       // +1
        return false;
    }
    if ($blocked) {         // +1
        return false;
    }
    return true;
}
```

```php
<?php
function canPublish(bool $verified, bool $blocked): bool
{
    if ($verified) {        // +1
        if (!$blocked) {    // +1 for the decision, +1 for nesting
            return true;
        }
    }
    return false;
}
```

Run each variant separately as `src/Permission.php`. For the third case,
remove the closing parenthesis from the inner condition.

| Input | Expected result in CI and locally | Proposed exit code |
| --- | --- | --- |
| Flat | Score 2 equals the limit. The check passes. | `0` |
| Nested | Report `src/Permission.php:2`, `canPublish`, score 3, limit 2 and contributions from lines 4 and 5. | `1` |
| Malformed | Identify the file and syntax error. Mark the analysis incomplete. | `2` |

If violations and an analysis error occur together, the error takes precedence.
CI should surface both. A valid report must distinguish a clean scan from one
that unexpectedly found no input files.

## Parser evaluation

Repeat the [M1 comparison](research/parsers/README.md) when reconsidering
the parser. Keep candidate-specific code in the evaluation until a decision
is recorded. The PHP examples above are enough to begin.

1. **Check fit.** Record the candidate version, licence, dependency footprint,
   maintenance activity, PHP syntax coverage and compatibility with the pinned
   Rust toolchain. Flag anything that requires installing PHP or executing
   the target application.
2. **Check evidence.** Compare function and method boundaries, nested control
   flow and source ranges against hand-labelled examples. Include attributes,
   namespaces, traits, anonymous classes, closures, arrow functions, `match`,
   mixed HTML, non-ASCII text and CRLF line endings.
3. **Check failure behaviour.** Try truncated and unsupported input. Record
   diagnostics and whether the parser silently recovers. A partial tree must
   never yield an unqualified pass.
4. **Measure.** Use identical source lists and release builds. Record project
   revisions, file counts, machine details, commands, run count, elapsed time
   and peak memory. Separate discovery from parsing and cold from warm runs.
5. **Decide.** Publish a short decision record with reproducible results, known
   gaps, alternatives and conditions that would justify switching. Require
   accurate source ranges and observable parse errors before ranking speed.

## Analysis flow

1. **Discover.** Determine the project root and validate configuration. Resolve
   includes, exclusions, ignore rules and Composer metadata. Account for each
   selected file, including read failures.
2. **Parse.** Keep parser-specific access behind a small boundary. Make source
   locations available to all rules. Charge parsing costs once per file per
   scan and avoid retaining entire trees when a summary is enough.
3. **Measure.** File-level rules inspect syntax and collect evidence. Later
   passes can combine summaries for duplication and reference analysis.
   Framework integrations supply possible entry points to the resolver.
4. **Evaluate.** Apply project thresholds, baseline matches and narrow exceptions
   to findings. Keep analysis errors outside suppression logic.
5. **Report.** Sort findings deterministically. Render text, JSON and later
   GitHub annotations from the same result. The CI adapter translates outcomes
   into job status. It must not recalculate scores or limits.

A finding needs a stable rule identifier, project-relative path, source range,
symbol when available, evidence and severity. A scored finding includes its
value and limit. Keep the explanation independent of the output format.

## Performance targets

Initial targets for full analysis are under 2 seconds for 1,000 PHP files
and under 15 seconds for 10,000 files. Aim for under a second for a typical
incremental change. These are unverified targets. Define the machine, corpus,
enabled rules and change size before using them to judge a release. Measure
whole-project checks separately and verify that incremental results match a
clean scan.

## Beyond the first check

- **Scoring.** Document branches, logical operator sequences, closures,
  recursion and PHP-specific constructs using hand-scored examples. Treat
  defaults as hypotheses until calibration.
- **Baselines.** Match stable rule and symbol identity with supporting evidence.
  Store the measured value separately so a regression stays visible. Never
  rely on line numbers alone or silently accept ambiguous matches.
- **Duplication.** Index normalised token sequences, then verify matches against
  the tokens before reporting ranges. Bound work on repetitive inputs.
- **Reachability.** Track known references and unresolved dynamic uses. Cover
  routes, container bindings, jobs, listeners, model conventions and templates
  incrementally. Unsupported patterns must lower confidence.

Keep the initial implementation small. Introduce a new crate, cache or
extension boundary when a real caller or benchmark justifies it.
