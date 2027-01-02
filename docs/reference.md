# Briarpatch reference

[Install Briarpatch](../README.md#build-locally) and replace `/path/to/project` with your PHP project directory.

- [Check results](#check-results)
- [Function health](#function-health)
- [Duplication](#duplication)
- [File discovery](#check-project-discovery-and-parsing)
- [Dead code review](#review-functions-and-private-methods)
- [Composer dependencies](#check-methods-inherited-from-composer-packages)
- [PHP type relationships](#inspect-php-type-relationships)

## First run

The combined overview, `init`, `audit` and optional directory arguments
require beta.4 or later. Run from your PHP project root.
The overview ignores saved baselines so you can see existing work. A present
configuration replaces the suggested limits. Omitted rules stay disabled
and an invalid file stops the scan. Use `briarpatch init` to create the
suggested configuration.

```sh
briarpatch
briarpatch --format json
```

The overview reads the project without saving changes. For a read-only
review, print results to the terminal. Shell redirection with `>` can
overwrite an existing file.

| Command | Files written |
| --- | --- |
| `init` | Creates `briarpatch.toml`. Preview with `--dry-run`. |
| `baseline` | Creates `briarpatch.baseline.json`. |
| `review --json-report FILE` | Creates a new report and refuses to overwrite an existing one. |
| `defer` (development builds after beta.4) | Creates or edits `briarpatch.toml`. Preview with `--dry-run`. |
| `config upgrade --apply` (development builds after beta.4) | Updates `briarpatch.toml`. Omit `--apply` to preview. |

### Work through a large project

“Start here” shows five groups. Each score is the measured value followed by
its limit. Rules on a single function share a row. Duplicate groups can share a row
when they have a [common block](#shared-duplicate-blocks). Each advisory
finding gets its own row. The review uses
[extensionless PHP commands](symbols.md#scope) as caller evidence only.

1. Check missing method and missing Laravel action references first.
2. Review function and duplicate groups in project code first, followed by
   tests and fixtures, then generated files and Composer support classes.
   In beta.4, within each level, rank by the largest excess divided by the limit
   (using one for a zero limit), rounded down to thousandths. More triggered
   rules break a tie, then source order.
3. Review unresolved Laravel inheritance, then possible unused code. Verify
   external callers, dynamic dispatch and framework hooks before editing.

Briarpatch recognises whole directory names `tests` and `fixtures` without
regard to case. A leading PHP comment line starting with `@generated` or
a Composer generation header marks generated code. Composer support files
must have both the expected path ending (`composer/ClassLoader.php` or
`composer/InstalledVersions.php`) and the corresponding fully qualified class.
Directories named `Testing` retain normal priority. These are hints about
where to start reading.

**Development builds after beta.4** rank whole directories named `migrations`
alongside tests and fixtures, regardless of case. Use `--path database/migrations`
to concentrate on that directory. A file named `migrations.php` keeps normal
priority.

These builds also change how a group earns its place. With a cognitive limit
enabled, cyclomatic complexity breaks ties. A long string of guards can create
many paths while staying easy to read. A function over only its cyclomatic
limit therefore follows groups with other violations at the same source level.
Run `briarpatch --rule cyclomatic-complexity` to rank by path count. With no
cognitive limit, cyclomatic complexity competes like any other rule.

In development builds after beta.4, the overview also treats a file ending
in `Test.php` as a test when it declares a class directly extending
`Tests\TestCase` or `PHPUnit\Framework\TestCase`. This includes imported
aliases. The filename alone is insufficient.

### Cognitive priority

Development builds after beta.4 use these defaults for the overview.
To customise them, put the top-level limit before any TOML tables.

```toml
max_cognitive_complexity = 15

[cognitive_priority]
high = 25
review = 30
critical = 40
```

| Cognitive score | Overview behaviour with these settings |
| --- | --- |
| 0–15 | No cognitive finding |
| 16–24 | Show the score |
| 25–29 | Label it high |
| 30–39 | Prioritise it for refactoring review |
| 40+ | Retain review priority and label it critical |

The three priority values must be positive and strictly increasing.
Omitted values use the defaults. Run `briarpatch config show` to see them.
Only the top-level limit determines whether the rule reports a finding.
With a limit of 30, a score of 30 passes. Removing the limit disables
the rule. Priority settings never change scores, baselines or CI limits.

Use `briarpatch --rule cognitive-complexity --verbose` for the
[decision and nesting breakdown](cognitive-complexity.md#inspect-a-finding)
of each displayed cognitive finding.

Within each source level, groups reaching the review threshold lead with
cognitive complexity and rank ahead of other groups. Inspect the decisions
before extracting helpers. Moving branches into another function can
increase the number of arguments without simplifying the workflow.

Within each priority, compare the largest relative excess among eligible rules. For equal
values, prefer cognitive complexity or nesting, then more contributing rules,
then the cyclomatic excess if reserved for ties, then source order. The
leading rule appears first in the group. Use `--verbose` to see the reason.
For example, with both limits set to 2, three nested conditions score 6
for cognitive complexity and 4 for paths. They rank ahead of a flat guard
scoring 3 and 12 respectively. Both scores remain visible and enforceable.

In development builds after beta.4, [starter settings](#laravel-registrations-and-migrations)
skip length for closures that only register Laravel routes. When length
checking is enabled for them, they rank alongside tests if length is
their only finding. This recognises common HTTP verbs, groups and
chained modifiers such as `name`. A handler in the same file keeps its own
score and priority. The filename alone never lowers priority.

A duplicate uses the highest-priority matching copy. Use `--path tests`
to focus on copies in that tree. Missing references still come first,
including in tests. No files are skipped by these ranking rules.

Within a level, the first five slots favour different files. The rest keep
their ranked order. This is a reading order. Enforcement uses the project
rules. See the [large project measurements](../research/first-run.md).

```sh
briarpatch --top 20
briarpatch --path src --rule nesting --verbose
briarpatch --rule duplication --all
briarpatch explain nesting
briarpatch check --help
```

Use a project-relative path with forward slashes. A match on any copy
includes the duplicate group. The `--path` and `--rule` filters select evidence after scanning. To skip reading files, [exclude them](#exclude-files).
The summary still covers the project. Use `--all` for every matching group,
`--verbose` for details and `briarpatch explain` for rule names. Use `--quiet`
alone for errors only. Redirected output is plain text. Set `NO_COLOR` to
disable terminal colours.

In development builds after beta.4, combine `--top`, `--path` and `--rule`
with `--format json` for a [focused overview](#read-the-overview).
JSON includes every matching group unless you set `--top`. The options
`--all`, `--verbose` and `--quiet` apply only to text.

```sh
briarpatch --format json --top 5
briarpatch --format json --path src --rule cognitive-complexity --top 3
```

In development builds after beta.4, use `briarpatch --verbose --top 1`
to see the leading finding with its `explain` command. Filtering by path
or rule down to one displayed group also shows the hint. For a unique
named function or method you may see a [defer command](#defer-a-finding).
Replace `"reason"` with your rationale. Add `--dry-run` to preview the
change. The hint is omitted for existing exceptions, projects with a
baseline, temporary exclusions and paths that need shell quoting.

### Adopt limits

```sh
briarpatch config show
briarpatch init --dry-run
briarpatch init --functions-only
briarpatch config validate
briarpatch check --report-only
```

`config show` lists effective limits, including disabled rules, or the
suggested limits if the file is absent. `config validate` requires a project
file with at least one limit. It does not scan source. `init --dry-run` prints
the starter file and accepts `--functions-only` too. Omit `--functions-only`
to include duplication. [Baselines](ci.md#baselines) cover function rules only.

### Upgrade settings

In development builds after beta.4, preview new starter settings from the
project root. Run the second command only if you want all proposed changes.

```sh
briarpatch config upgrade
briarpatch config upgrade --apply
```

The preview lists missing options for enabled rules. It covers parameter
and length checks on property-only constructors, length checks on nested
callables and Laravel route registrations, and length and duplication
checks on [Laravel migration methods](#laravel-registrations-and-migrations).
To adopt individual options, copy the desired assignments into the top
level of `briarpatch.toml` before any table headers. Set an option to
`false` to keep it disabled and stop suggesting it.

Applying adds the missing settings at the top of the file. Existing values,
comments, thresholds, exclusions and reviewed exceptions stay intact.
Repeating the command makes no further changes. Both commands require
a valid configuration with at least one limit. Use `briarpatch init` for
a new project. Neither upgrade command scans PHP or rewrites a baseline.

Use a compatible Briarpatch build in CI before committing the change.
Beta.4 rejects unknown keys. Review the diff and run
`briarpatch check --report-only` to see which findings remain.
Some baseline entries or exceptions may have become stale.

### Read the overview

**For automation**, read the exit code and `status` first. Exit 2 and
`incomplete` mean the errors need attention. Partial function findings
can appear, but the review withholds its candidates. Exit 0 and `complete`
mean the analysis finished, even if it found problems. In schema version 1
the `overview` object includes these fields.

- `configuration` identifies suggested limits, a project file or invalid input.
  `settings` lists the limits, with null for disabled rules.
- `parsed` and `ignored` count files. `callables` counts checked bodies
  and `lines` counts physical source lines in the health scan.
- `selection` appears only in focused JSON overviews after beta.4. It records
  `path`, `rule` and `top` (null when omitted). `matching_groups` counts ranked
  groups after path and rule filters and before the top limit. `total_findings`
  and `total_review_findings` count the two original finding arrays before
  filtering. Scan counts, coverage, uncertainty, exceptions and errors still
  describe the full scan. An incomplete focused scan returns empty finding
  arrays and no priorities. Check status before interpreting any counts.
- `priorities` gives the reading order for the returned groups. Each group contains either
  `{"findings":[1,2]}` pointing into `findings`, or `{"review":0}` pointing into
  `review.findings`. Indexes are zero-based and local to this report. An
  optional `source` label identifies `test`, `generated`, `composer`, `migration`
  or `route_registration` groups. In development builds after beta.4 the
  first index of a multi-rule group identifies its leading rule. The
  top-level `findings` array stays in source order.
  In development builds after beta.4, a callback group can include
  `enclosing_symbol`, the nearest named method or function, as in
  `{closure} in Invoice::save`. Nested callbacks inherit the same name.
  Top-level callbacks omit it. This short display name is for navigation
  only. Keep using the finding's symbol and location for identification.
  For method parameter findings, optional [`parameter_usage`](#method-arguments)
  contains a linked call count (`calls`), independent `min` and `max` counts
  for `positional` and `named` arguments, and an `example` with `path`, `line`
  and `column` for one call with the most positional arguments.
  Groups with labelled cognitive findings include `cognitive_priority`
  (`high`, `review` or `critical`). The thresholds are available under
  `settings.cognitive_priority`. Both `review` and `critical` receive priority.
  The optional [`cognitive_hotspot`](cognitive-complexity.md#inspect-a-finding)
  identifies one control structure by `kind`, `points` and a source range.
  The range starts at `line`, `column` and ends just before `end_line`,
  `end_column`. Lines and byte columns are one-based.
  An optional [`loop_guard`](cognitive-complexity.md#flatten-a-loop) gives the
  one-based `line` and byte `column` of a final `if` in a loop and the number
  of `nested_decisions` that an early `continue` could move up one level.
  [`early_return`](cognitive-complexity.md#return-early) uses the same fields
  for a final `if` in a callable where a bare `return` could reduce nesting.
  [`redundant_else`](cognitive-complexity.md#remove-an-unnecessary-else)
  locates the `else` keyword by `line` and `column`, identifies the preceding
  `exit` (`return` or `throw`) and counts `nested_decisions` in the body.
  Removing the keyword itself saves one additional point. A group can carry
  one of these suggestions independently of a hotspot.
  A complexity group may also carry one `related_duplication` link when
  two distinct callables with complexity findings contain copies from the
  same duplicate group. The terminal points to the other copy, even when
  a path filter hides its group. Both ends of each copy must belong to the
  same body. A copy can contain a complete nested callback.
  Within the link, `finding` indexes the duplication finding and
  `other_finding` indexes the other callable's complexity finding. Both
  refer to `findings`. The zero-based `copy` and `other_copy` indexes refer
  to the duplication finding's `evidence`. The link leaves ranking and
  scores unchanged.
  In a focused overview the linked findings remain available even across
  path and rule filters. Follow `priorities` to distinguish selected groups
  from supporting evidence. All indexes refer to this response only.
  For duplicate groups, `primary_copy` is the zero-based index into that
  finding's `evidence` when the selected copy differs from the first one.
  When `shared_block` is present, read its own `score` and `evidence` for
  the common token count and exact locations. Its optional `primary_copy`
  indexes that evidence. The group's `findings` indexes still refer to the
  original longer matches, largest first.
  The original evidence always stays in source order. An
  incomplete scan returns no priorities. See [agent and editor workflows](agents.md).
- `findings` holds the returned function and duplication evidence. `start_here` is a
  zero-based index into that array, or null. `exceptions` reports reviewed limits.
- `review` has the same [advisory JSON](#give-a-review-to-a-coding-agent)
  as `briarpatch review --format json`, with `review.findings` limited to
  selected groups in a focused overview. Read both finding arrays. Verify
  callers before proposing a deletion. Run `review --with-vendor` separately
  when you need installed Composer dependencies.

## Compare changes

```sh
briarpatch audit
briarpatch audit --base origin/main --format json
```

Compare the current directory, including untracked PHP, to the same directory
at a local Git commit. The default is HEAD. Select the actual comparison
commit for a pull request. A clean Git status can still leave generated
PHP in scope. If an audit against HEAD reports unexpected changes,
[check the scan scope](#exclude-files) before enabling a CI gate.

The command reads Git blobs without checking
out files. It applies the current function limits to both sides, using
suggested limits if there is no configuration. It requires a function rule.

The [check exit codes](#check-results) apply. The report names the resolved
base commit in `audit.base`. A new violation or an increased score fails.
Unique named functions retain their scores across moves. Renames, changed
anonymous functions and ambiguous identities may surface as new findings.
An exceeded or expired exception fails the audit even if the score is unchanged. Missing revisions and parse failures
return 2. No saved baseline is read or written. Run the overview separately
for project-wide duplication and advisory review.

In development builds after beta.4, Git audits can also compare an edited
PHP closure when both revisions have one direct closure in the same unique
named function or method. Briarpatch fingerprints the source from the
enclosing name through the end of its body, omitting only the closure
body and normalising CRLF. This includes the call site, signature and
captured variables. Moving the file preserves the match. Replacing a
closure body at the same site counts as editing that site, so inspect the
diff and test the behaviour.

Top-level closures, closures inside callbacks, arrow functions and multiple
direct closures keep exact matching. An unmatched violation can still fail
the audit. [Saved baselines](ci.md#baselines) always use the original
source fingerprint.

In development builds after beta.4, a complete audit also reports lower
scores for previously over-limit functions in `audit.improvements`. Each
entry gives the current `path`, `line`, `column`, `symbol` and `rule`, along
with `previous_score`, `score`, `limit` and `resolved`. For example, with a
limit of 15, a drop from 24 to 18 is improved (`resolved: false`). A drop
to 15 is resolved (`resolved: true`). The first still counts as a baseline
match. The second leaves the baseline without a stale warning. Neither
changes the exit code.

Both revisions must have a unique matching declaration measured under the
same rule. Reviewed exceptions are handled separately. Deleting a function,
renaming it or moving it outside a rule's scope can leave a stale entry.
Reusing a symbol name can match a different implementation. An incomplete
audit omits improvements.

## Check results

Run `briarpatch check /path/to/project` with at least
one configured rule. Add `--baseline` to apply a previously recorded
[baseline](ci.md#baselines).

| Exit | Meaning |
| --- | --- |
| 0 | Analysis completed with no remaining violations. |
| 1 | Analysis completed with at least one remaining violation. |
| 2 | Configuration was invalid, the scan was incomplete or no PHP files were selected. Findings from successfully checked files are still shown. |

Use `--format json` after the directory to get a [machine-readable report](ci.md#json-report).
The exit codes are the same in both formats. Add `--report-only` to return
0 for a completed scan with findings. Incomplete scans still return 2.

To record existing function findings, run
`briarpatch baseline /path/to/project` once.
Review the generated `briarpatch.baseline.json`.
Commit it with the configuration. Use `check` with `--baseline` locally and
in CI. New function findings and scores above the recorded ceilings fail the
check. Ambiguous matches remain visible. Duplication is always checked in full
when enabled.

A [reviewed exception](ci.md#reviewed-exceptions) in `briarpatch.toml`
can allow one named function or method to exceed one project limit. It needs
a reason and an explicit score ceiling. A higher score still fails the check.

Configure at least one limit for `check` and `baseline`. Each limit must
be an integer from 0 to 4,294,967,295.
Omitting a rule disables it. A score equal to the limit passes.
Missing files, symlinks in place of the configuration file, unknown keys and
duplicate settings fail the check. File selection follows the rules below.
Very deep expression trees can exceed the visitor's 512-level recursion
budget and produce an incomplete result. Configuration and rule names may
change during the beta. [Compare results before upgrading](compatibility.md#upgrading-from-beta2-to-beta3).

### Defer a finding

In development builds after beta.4, copy the declaration location from
a function finding and give a short reason from the project root.
The location can include the column printed by `check`.

```sh
briarpatch defer src/Reader.php:12 "Required by the interface"
```

Briarpatch measures the current score and saves it as the ceiling for that
symbol and rule in [a reviewed exception](ci.md#reviewed-exceptions).
The decision follows the symbol if it moves. A higher score fails the check.
If there is no `briarpatch.toml`, the command creates one with starter limits.
Add `--dry-run` to preview exactly what would be written.

- You can use a fully qualified name such as `'App\Reader::read'` in place of
  the location. If several rules match, add `--rule parameters` or another
  rule listed by the command.
- Add `--until 2030-06-01` to bring the finding back at midnight UTC at the
  start of that date. Omit the date to keep the ceiling indefinitely.
- To undo a decision, remove its `[[exceptions]]` block. Repeating the
  command never raises a ceiling or extends a date.

Only uniquely named functions and methods qualify. Incomplete function
scans and overlapping baseline entries prevent the write. Duplication
and advisory review findings are outside this command's scope.

## Function health

Choose any combination of these settings in `briarpatch.toml`. These starting
points come from [testing three PHP projects](../research/calibration/README.md).
The enforcing `check` command requires explicit thresholds.

```toml
max_cognitive_complexity = 15
max_function_lines = 80
max_parameters = 7
max_nesting = 4
max_cyclomatic_complexity = 15
```

| Setting | What counts |
| --- | --- |
| `max_cognitive_complexity` | [Control flow, nesting, logical sequences and direct recursion](cognitive-complexity.md). Each function starts at zero. |
| `max_function_lines` | Physical lines from the name through the closing brace, inclusive. For anonymous functions the range starts at the expression and for arrows ends at the last byte of the body expression. Blank lines and comments count. See [nested callables](#nested-callables) for the optional deduction. |
| `max_parameters` | Each declared parameter counts once, including optional, promoted and variadic parameters. Closure captures are excluded. |
| `max_nesting` | Maximum depth of control structures. A flat body starts at zero. Each conditional chain, loop, switch, match, ternary or try/catch/finally group adds one level. Sibling branches share a depth. |
| `max_cyclomatic_complexity` | One entry point plus one per decision, independent of nesting. The report lists each contribution. |

Each function, concrete method, closure and arrow function has its own score.
Nested functions start at depth zero. Decisions in a callback do not affect
the enclosing function. Top-level code, property hooks, abstract declarations
and parameter defaults are outside the body checks.

If you used the experimental `max_if_complexity` setting, replace it with
`max_cognitive_complexity` and review the limit. The new rule counts more
constructs. Using the old key returns exit 2 with migration instructions.

### Method arguments

In development builds after beta.4, try `briarpatch --rule parameters --verbose`
to see how callers use a method with a long signature.

```text
  Parameters 10/7
  ↳ 4 linked calls · 3–6 positional · 0–2 named
    6 positional at src/Checkout.php:42:18
```

Here, four call sites have between three and six positional arguments each.
The named argument range is separate. The two maxima may come from different
calls. Start at the example to see whether a reader can tell what each
value means. The score still counts declared parameters.

The overview uses [method lookup](symbols.md) to link instance, nullsafe
and scoped calls to a candidate declaration. A path filter can still show
an example from another scanned file. Calls from excluded files and files
classified as tests, fixtures, migrations, generated code or Composer support
files do not contribute. This filter affects only the argument summary.
Test references still count in unused-code review.
Dynamic or ambiguous targets, unpacked arguments, first-class callable
references and `new` expressions do not contribute. The counts describe
source locations and cannot establish runtime dispatch or frequency.
Without a countable link, the overview omits the summary. An absent
summary says nothing about whether the method is used.

### Nested callables

**Development builds after beta.4.** Suggested settings and new `init` files
enable `ignore_nested_callable_lines = true`. Existing configurations that omit
the key retain inclusive counting. A nested callable still has its own score.
For the enclosing function, subtract only lines strictly between the nested
declaration’s first and last lines. Both boundary lines may contain outer code.

```php
function save() {
    return transaction(function () {
        validate();
        persist();
    });
}
```

Here the closure spans lines 2–5 and scores 4. The outer function scores
6 − 2 = 4. A single-line callback removes no lines. A child containing
another closure is subtracted once. The original source range stays in
the evidence, alongside `nested_lines` when a deduction applies.

### Allow constructors that only store their arguments

If a data object has many fields, you can keep a parameter limit for
ordinary functions and skip constructors that only declare properties.

```toml
max_parameters = 7
ignore_promoted_constructor_parameters = true
ignore_promoted_constructor_lines = true
```

Development builds after beta.4 enable both options in suggested settings
and new `init` files. Existing configurations can opt into each separately.
These skip the parameter and length checks respectively when the constructor
has at least one parameter, the body is empty apart from comments
and every parameter declares a property without hooks or references.
This applies to any class, including services that store their dependencies.
One ordinary parameter or a call to `parent::__construct()` restores the
full count. All other rules still apply. Review any baseline entries or
exceptions that become stale after enabling the option.

### Laravel registrations and migrations

Development builds after beta.4 use these top-level options in suggested
settings and new `init` files. Existing projects keep their current checks
unless they enable the options. Use `briarpatch config show` to see them.

```toml
ignore_route_registration_lines = true
ignore_laravel_migration_boilerplate = true
```

- The first option skips length for nonempty closures consisting entirely
  of recognised registrations on `Illuminate\Support\Facades\Route`, including
  aliases. An extra statement or an unknown chain keeps the length check.
  Handler closures are checked separately. No routes directory is excluded.
- The second skips length and duplicate matching for parameterless `up` and
  `down` methods of a directly returned anonymous class extending
  `Illuminate\Database\Migrations\Migration`. Its file must be directly inside
  `database/migrations`, including in a nested application. Duplicate matches
  cannot span a skipped method. The method body, including nested callbacks,
  is outside duplication scope. Helper methods remain in scope. To exclude
  the whole directory from a rule, use [path exclusions](#exclude-paths-from-one-rule).

Both options retain complexity, nesting, parsing and caller evidence.
Check for stale baselines and exceptions when adopting these settings.

### Counting cyclomatic decisions

Count each `if`, `elseif`, loop, `catch` clause, non-default switch case,
individual match condition and ternary (including `?:`). A multi-catch
counts once. Each `&&`, `||`, `and`, `or`, `??` and `??=` adds one.
For these operators the report points to the right-hand operand. An `else`,
`default`, `finally`, `xor` or nullsafe member access adds no point.

```php
function selectRows($rows, ...$filters) {
    foreach ($rows as $row) {
        if ($row) { return $row; }
    }
}
```

This function has five lines and two parameters. The loop gives depth one
and the conditional reaches depth two. Cyclomatic complexity is three
(one entry, one loop and one conditional). Cognitive complexity is also three
(one for the loop and two for the nested conditional).

## Duplication

To flag repeated blocks of **100 or more PHP tokens**, put this setting at
the top level of `briarpatch.toml`, before any `[[exceptions]]` tables.

```toml
max_duplicate_tokens = 99
```

This is an [example threshold](../research/duplication.md). The enforcing check skips duplication
unless configured. Try `check <directory> --report-only` first. **Baselines
and exceptions cover function rules only.** An enabled duplication check
enforces all matches even with `--baseline`.

A token can be a variable, operator, literal or punctuation mark. For example,
`$x = trim($s);` contains seven tokens. Comments and whitespace between
tokens are ignored. Names, case and literal spellings must match. HTML,
PHP tags and namespace imports separate blocks. Repeated `use` imports
of classes, functions or constants do not count toward the limit. Trait
composition and closure captures such as `use ($item)` still count.
Matches can begin mid-expression and span several functions in the same
PHP block.

Briarpatch prefers longer matches and reports each selected block once,
with the locations of its disjoint copies within or across files. It omits
overlapping alternatives. Use the ranges to review whether the copies
should change together. Shared syntax alone can be intentional boilerplate.

### Shared duplicate blocks

Development builds after beta.4 can show several exact matches together
in the overview. For example, four pairs might share a shorter sequence
with a ninth file. Use `briarpatch --rule duplication --all --verbose` to
see the common range in all nine locations followed by the longer matches.
A path filter can select any of the nine copies.

The shared block must exceed the configured token limit and account for
more than half of each longer match. Every copy must contain the same
exact tokens. Briarpatch skips partial overlaps and keeps competing matches
separate. It favours more copies, then longer shared sequences. A block
shared by A and B and a different block shared by B and C do not make a
three-way match.

The overview ranks the row by its strongest original finding. The duplicate
group total, `findings` array and `check` retain the original matches.
An additional location in a shared block creates no new CI violation.

### Similar bodies

**Experimental in development builds after beta.4.** Use this advisory
view to find related code when changing a function or method.

```sh
briarpatch --similar
briarpatch --similar --path src/Orders.php --verbose
briarpatch --similar --all
briarpatch --similar --format json
```

Read the changed names before deciding whether both implementations
should change together. For example, two methods may have the same control
flow and select opposite predicates. A comparison is a navigation aid.
It has no effect on the default overview, scores, baselines or CI.

The first five comparisons are ordered by the shorter body length, longest
first. Use `--top N` or `--all` for more. Each pair shows both declarations,
token counts and up to four distinct changes. `--verbose` shows every
distinct change. `--path` focuses on a relative file or directory and keeps
the other side visible across the scanned project. Use `--exclude` to
remove a path from both sides. Project exclusions and
`exclude_from_duplication` also apply.

The search considers named functions and methods outside other callables,
with at least 100 body tokens each. It ignores signatures, comments,
whitespace and the outer braces. Nested callbacks stay in the enclosing
body. It looks for either of these patterns.

- Consistent substitutions of identifiers, variables other than `$this`,
  or simple strings and numbers of the same token kind. The report shows
  the first location for each substitution. Literal changes are labelled
  without printing their values.
- One contiguous insertion of at most one fifth of the shorter body.
  Both ends must share eight exact tokens each. If more than two distinct
  bodies share those ends, the insertion comparison is skipped.

These are experimental search limits. Multiple edits, reordered branches,
short helpers and partial copies may be missed. The scan uses one
representative per identical body and compares each spelling variant
to the first representative of its pattern. It skips pairs already
connected by an exact duplicate group or a shared block. For this
overlap check it uses `max_duplicate_tokens` or 99 if omitted. The
comparison does not enable duplication in project settings.

JSON returns all comparisons in scope with `kind` set to `similar`,
`advisory` set to true and `schema_version` 1. Each entry in `comparisons`
contains `left` and `right` declarations and a `changes` list.
`substitution` entries include `from` and `to`. Both `substitution` and
`literal` include `left_line` and `right_line`. An `insertion` gives
`line`, `end_line` and `tokens` in the longer, right-hand body.
JSON accepts `--exclude` and omits display filters. A complete scan
exits 0 even with matches. An incomplete scan withholds comparisons
and exits 2.

## Check project discovery and parsing

Run the development command against a directory. Add `--list` to see each
project-relative path and why an entry was ignored.

```sh
briarpatch parse /path/to/project --list
```

- The scanner reads regular `.php` files, including hidden files.
  Extension matching is case-insensitive. It uses the PHP 8.5 grammar
  offline without running PHP or loading the application.
- PHP names can contain bytes outside UTF-8. Reports spell each such byte
  in hexadecimal, for example `⟦A9⟧`. A literal `⟦` in source doubles to
  `⟦⟦` so distinct names stay separate. Use the reported spelling in
  exceptions. Columns count bytes in the original file.
  A non-UTF-8 file with a NUL byte or without a recognised PHP opening
  tag still makes the scan incomplete.
- Inside the supplied directory, it skips symlinks, `.blade.php` templates
  and directories named `.git`, `vendor` or `node_modules`. Development builds after beta.4
  also skip `storage/framework/cache/phpstan` directly under the scan root
  in both the working tree and the Git revision used by `audit`. Other PHPStan
  cache locations require an explicit exclusion. Each skipped
  directory counts once. Git ignore rules do not affect selection.
  [Opt-in class review](#laravel-and-blade) also reads Laravel views
  for possible callers. They remain outside the PHP file counts.
  [Optional dependency review](#check-methods-inherited-from-composer-packages)
  keeps the configured dependency directory separate from project source.
- The symbol scans (`review`, `parse --symbols` and `parse --private-methods`)
  also recognise [extensionless PHP commands](symbols.md#scope) and
  read the root `composer.json`. Its mappings never change file selection.
- Plain `parse` and `--list` print the summary to standard output and
  errors to standard error. The first parser diagnostic for each failed
  file includes a one-based line and source byte column when available.
  Other files are still checked.
- Exit `0` means the parser accepted every selected file. Exit `2` means
  discovery, reading or parsing failed, or no PHP files were selected.
  Successful parsing alone cannot establish that PHP will execute the
  program or that it meets any code health limits.

### Exclude paths from one rule

**Development builds after beta.4.** To keep files available for other
checks, add either top-level setting alongside the corresponding limit.
Neither list excludes paths by default.

```toml
max_duplicate_tokens = 99
exclude_from_duplication = ["database/migrations"]
max_function_lines = 80
exclude_from_function_lines = ["routes/web.php"]
```

Paths follow the [same exact matching rules](#exclude-files) as `exclude`.
The parser still checks these files and keeps their declarations and
references. Duplication ignores the selected files before matching copies.
The length exclusion applies to every callable in the selected files,
including handlers, on both sides of an audit. Review the ranking first
if you only want to deprioritise route registrations.

Use `config show` or the overview JSON `settings` to see these lists.
Review baselines and exceptions after changing the scope or scoring options.

### Exclude files

In beta.4, if a project includes tooling stubs with alternative declarations,
inspect the files before deciding whether they belong in the scan. The default
scan still reports any parse errors. To try a narrower scope without writing
settings, run the following from the project root.

```sh
briarpatch --exclude build/stubs
briarpatch --exclude build/stubs --format json
```

Repeat `--exclude` to skip additional files or directories. The overview adds
these paths to any saved exclusions for this run only. By contrast,
`--path src` still scans the selected project and filters the display.

Git ignore rules do not control discovery. For example, compiled views and
cached PHP can dominate a local report even when CI starts from a clean
checkout. Inspect those directories for source files first. From a Laravel
project root, compare the default overview with this run.

```sh
briarpatch --exclude storage/framework/views --exclude storage/framework/cache
```

If both directories contain only generated files, save those project-relative
paths in `exclude` to apply the same scope to local checks and CI. The
`audit` command reads the saved paths for both sides of the comparison.
New PHP files outside the exclusions still count.

On a new project, preview with `briarpatch init --exclude build/stubs --dry-run`.
Remove `--dry-run` to create the file. If you already have a
`briarpatch.toml`, add this top-level setting alongside the limits, before
any TOML tables.

```toml
exclude = ["build/stubs"]
```

Use exact, case-sensitive project-relative paths with forward slashes.
Omit trailing slashes, wildcards, drive names and `.` or `..` segments.
`build/stubs` leaves `build/stubs-live` and `other/build/stubs` in scope.
Paths can be absent, for example on another branch. An explicit entry point
inside an exclusion is a configuration error. Selecting no PHP files still
fails analysis.

- Run `briarpatch config show` for the configured list and `briarpatch parse . --list`
  for actual matches. Each skipped directory counts once.
- Overview JSON has the requested paths in `settings.exclude` and matched paths
  in `review.excluded`. Check, audit, symbol and review JSON list matches under
  `excluded`. Empty arrays are omitted. Audit reports working-tree matches and
  applies the current exclusions to both revisions.
- Saved exclusions affect PHP discovery for every command, including
  baseline creation. Plain parse and review now validate a present settings
  file too. They still work without one. The root Composer manifest and the
  optional dependency lookup remain separate from PHP source selection.
- An excluded file cannot contribute a caller, declaration or duplicate copy.
  Inspect excluded paths before acting on missing or unused code. Review
  scope changes alongside limit changes before enabling them in CI.

### Review functions and private methods

Run from the package root so that the scan can see Composer's autoload
settings as well as callers in other files.

```sh
briarpatch review /path/to/project
```

After renaming a method, look for missing
[named static](symbols.md#missing-named-static-references),
[`self::`](symbols.md#missing-self-references),
[`parent::`](symbols.md#missing-parent-references),
[`$this->`](symbols.md#missing-instance-references),
[local instance](symbols.md#locally-constructed-objects) (beta.4+),
[literal callback array](symbols.md#literal-callback-arrays) and
[private static instance callback](symbols.md#callbacks-on-a-private-static-instance)
references at the top of the report. Check the caller before removing
the renamed method. A direct expression such as `(new Cart())->price()`
falls outside the local variable analysis. A clean report cannot establish
that every runtime call resolves. The report then lists [named functions](symbols.md#named-function-review) with no
recognised reference in the scan. Where possible, it shows which other
files include their declarations. The private method review follows.
Check for callers outside the project, in templates and in dynamic code.
The [review is advisory in CI](ci.md#dead-code-review). It exits `0` on a
complete scan or `2` with diagnostics and no candidates on an incomplete
one. No configuration is required.

### Read unused-code coverage

Zero candidates only describes the declarations Briarpatch reviewed.
A class can have a reviewed private method while the class itself, its public
API and other methods remain outside the unused-code check.

**Development builds after beta.4** show counts in the overview and
`briarpatch review`. Read `review.coverage` in overview JSON or `coverage`
in review JSON. Older reports omit the field. An incomplete scan sets it to
`null`. In either case, coverage is unknown.

For each of `functions` (named functions) and `private_methods`, add these
three counts to get the number reviewed.

- `referenced` counts recognised references to functions or possible entry
  paths to private methods. Runtime use is still unproven.
- `uncertain` counts possible uses, such as dynamic calls, that keep a
  declaration off the candidate list.
- `candidates` counts declarations with no recognised reference and private
  methods with no recognised entry path, including cycles. Verify each one.

`unreviewed` counts whole types (classes including anonymous classes,
interfaces, traits and enums) separately from methods. Methods with bodies
are grouped by visibility, including private methods outside the analysis.
`methods_without_body` counts declarations such as interface signatures
separately. Counts cover included project declarations only. Excluded files
and dependency types loaded for inheritance lookup do not contribute.

### Review internal classes

**Experimental in development builds after beta.4.** Use this only for an
application directory whose classes have no external consumers, automatic
discovery or registration outside the scanned PHP. For example, from a
Composer application root with a private `src/Internal` directory, run

```sh
briarpatch review . --internal-classes src/Internal
```

The directory limits candidates. Briarpatch searches the whole project for
callers. Use one exact project-relative directory with forward slashes.
The root package must declare `"type": "project"` and production PSR-4
autoloading. A missing scope or invalid setup makes the review incomplete.

Briarpatch considers concrete namespaced classes, including non-final
classes, with a matching production PSR-4 path and no parent, interface
or trait. It skips abstract classes, entry files, recognised
generated files, attributes, multiple type declarations in one file,
named functions in the same file, magic methods other than constructors
and common framework conventions such as jobs and listeners.

Read `coverage.classes` in review JSON. It includes the requested `directory`,
`referenced`, `uncertain`, `candidates` and an array of `withheld` reasons.
The `non_final` count is a subset of the three outcomes. For example, a
non-final class extended by an anonymous class outside the requested
directory counts once as `referenced` and also contributes to `non_final`.
Other classes stay in `coverage.unreviewed.classes`. The usual `uncertain`
object still covers functions and private methods only.

- A recognised class reference anywhere in scanned PHP counts as referenced.
  Even an import, string, comment or unrelated variable matching the short
  name can keep a class off the candidate list.
- A missing application entry point, matched exclusion, symlink, unsupported
  Blade template or evidence of dynamic lookup can withhold **all** class
  candidates. Check `withheld` before interpreting a zero. Keep the full
  caller scope.
- A `class` finding gives the qualified name and declaration location.
  For a non-final class the finding includes `"non_final": true`. Check
  for subclasses outside the scanned project, including generated proxies.
  Verify configuration, templates, reflection and external callers. The
  scan cannot see runtime data, vendor callers, custom loaders or arbitrary
  non-PHP configuration. Never delete a class solely on this evidence.

#### Public method name evidence

In development builds after beta.4, the same option adds
`coverage.classes.public_methods`. This measures how often a name appears.
Public methods remain in `coverage.unreviewed.public_methods` for dead-code
analysis. This evidence never produces findings or changes the exit code.

For eligible classes with references outside ordinary tests, `examined`
counts public methods with bodies and ASCII names other than `__*`.
Each contributes to one group.

- `other_mentions` counts names seen again anywhere in the scanned text,
  ignoring case. This includes tests, comments and unrelated methods.
  A second mention does not establish a call.
- `locations` lists declarations with no other spelling observed. Only
  instance methods on final classes with one explicit construction outside
  tests, no other indexed class references and exactly two short class
  name occurrences qualify. The terminal shows the first five.
- `uncertain` counts the remaining names. Check `withheld` for project-wide
  reasons. Class review blockers, possible callbacks, array literals,
  computed strings and reflection can suppress all locations, even when
  unrelated to the class.

Check configuration, runtime dispatch and external consumers independently.
A method listed here can still be live.

#### Public method calls under tests/

`coverage.classes.public_methods.test_only_references` is a subset of
`other_mentions`. Each row includes the declaration and a `references`
list of call locations. For example, a test may still call
`(new OldRate())->cost()` after the application switched to another method.

The class must still have a single explicit construction in production.
Every other occurrence of the method name must be an instance call on
that class under the project-root `tests/` directory, either directly
on a new object or through a stable local variable. Configured entry
points and generated files cannot supply those calls. Another spelling
anywhere, even in a comment or on a different receiver, suppresses the
row. The same public method blockers apply. An application include or
require also suppresses the list because it could load test code.

The terminal shows up to five methods and the first call in each of
up to three files per method. JSON includes every matched call. The path
tells you where the call was written. It cannot prove a test ran or rule
out production use. Verify the caller and any external registration.

#### Direct references under tests/

Development builds after beta.4 include a separate list in
`coverage.classes.test_only_references`. These classes have direct PHP
references only under the project-root `tests/` directory. A reference
can be a type hint, an inheritance relationship or a class constant.
It does not prove a method ran. A script such as `tests/uat/run.php` may
be an intentional consumer. Check the listed files and any runtime
registration before concluding that a production integration is missing.

The terminal shows up to five declarations and the first reference in
each of up to three files per class. Use `--format json` for every
declaration and its `references`, each with `path`, `line` and `column`.

These classes already count as referenced. The list adds no unused-class
findings and leaves the exit status unchanged.
Project entry points under `tests/` count as other callers. Excluded files,
symlinks, competing test declarations or a matching short name outside
tests can suppress a hint. Dynamic calls and unsupported Blade expressions
can still hide callers even when direct references are listed. Read
`withheld` alongside the locations.

#### How lookups affect class review

`coverage.classes.container_calls` counts possible container calls throughout
the scan. Briarpatch recognises the functions `app` and `resolve` and methods
named `get`, `make`, `makeWith` and `resolve`. A matching name alone cannot
establish that the receiver is a container.

- `bounded` counts calls with no arguments, a single positional named
  class constant such as `app(Invoice::class)`, or one positional string
  spelling a namespaced class. The class reference or decoded string
  protects the possible target. An unrelated `$query->get()` no longer
  holds back every candidate.
- `unresolved` includes variables, service keys such as `'billing'`,
  named arguments, unpacking and multiple arguments. Any unresolved
  call still withholds candidates across the project.

Other dynamic expressions are separate from these counts. For example,
`new ('App\\Reports\\' . $type)()` keeps matching report classes uncertain
while allowing review elsewhere. Briarpatch checks fixed prefixes and
suffixes case-insensitively. A bare `new $type()` leaves every class possible.
An anonymous class such as `new class {}` declares its type inline and
does not block unrelated candidates. Review still checks its constructor
arguments, attributes, inheritance and body for references and dynamic
lookups. Reflection, skipped callers and missing entry points can still prevent
findings even when `unresolved` is zero.

The default overview, ordinary review and CI checks leave this search off.
A complete review exits `0` even with candidates or withheld class results.

#### Laravel and Blade

When the root package requires `laravel/framework`, internal class review
can distinguish some framework operations from container calls. For
example, `$items->get($key)` on a known Laravel collection reads a value.
The same call on an unknown receiver still withholds candidates.

`coverage.classes.framework_calls` counts calls that would otherwise be
unresolved. These include recognised query builder and collection reads,
factory and validation calls, cache reads and route registrations with
explicit controllers or closures. Literal `RateController@index` actions
also qualify, including a literal `uses` array with an optional string
`as` key. The controller suffix already places the type outside review.
Eloquent `Attribute::make` accepts named `get` and `set` closures here.

For example, `DB::table('items')->whereNull('deleted_at')->get(['id'])`
reads columns. Review follows selected query builder methods from Laravel’s
imported `DB` facade (`table` or `query`) or a known
`Illuminate\Database\Query\Builder`. Arguments must be positional.
A custom scope, `when()`, or an arbitrary model’s `query()` leaves the
receiver uncertain. A local subclass, replacement or mock such as
`DB::swap($custom)` or `DB::shouldReceive('table')` can invalidate facade
matches across the scan, including when it appears in a test.
`lookup_blockers.database_override` counts the reads still unresolved.

If all database overrides are recognised test mocks, a query with an
explicit column list such as `get(['items.id', 'name'])` counts as a
bounded lookup. Review checks the decoded names for possible references.
A variable column list still blocks findings. The mock must be a direct
facade call in a public `test*` instance method of a recognised `*Test`
case with a development-only Composer PSR-4 match. A `tests/` directory
alone is insufficient. Test callers still count as usage evidence.

Runtime configuration can still change the database service outside the
scanned code.

Collection and cache reads can include a positional default such as
`Cache::get($key, false)` or `$items->get($key, fn () => [])`. An unknown
default variable still blocks candidates.

When the root package also requires `filament/filament`, selected factories
qualify, including `TextColumn::make('price')`, `Group::make([])` and
`Livewire::make(Widget::class, [])`. The two-argument Livewire form needs
an explicit class constant and an array. A dynamic component name still
blocks candidates. Briarpatch checks the resolved type and arguments. Local
definitions or subclasses can invalidate a match. A nested `app($id)`
still counts as unresolved even inside a recognised framework call.

`coverage.classes.blade_templates` reports views read as text. Briarpatch
never compiles or runs them. They still count as ignored in the PHP scan.

- `bounded` covers plain markup and a small set of expressions, including
  `{{ $title }}`, `{{ \App\Billing\Rate::class }}`,
  `{{ app(\App\Billing\Rate::class) }}` and
  `@inject('rate', 'App\Billing\Rate')`. A matching class name keeps that
  class uncertain. These text matches cannot establish runtime use.
  Simple property paths, nullsafe reads, integer offsets and single-quoted
  identifier keys are supported, including `{{ $item['owner']?->name }}`.
- Supported blocks include balanced `@if`, `@elseif`, `@else`, `@unless`,
  `@isset` and `@foreach` with simple variable paths. Conditions can use
  a single negation except in `@isset`. Loops can bind a key and value.
  Simple comments and literal layout names in `@extends`, `@section`
  and `@yield` are recognised. An inline section can contain a plain
  single-quoted title or a variable path.
- `unresolved` includes other directives, component tags, raw PHP, dynamic
  expressions, malformed echoes and non-UTF-8 views. One such file can
  withhold all class candidates. Excluded files and symlinks remain unread
  and can independently withhold results. A read error makes the scan
  incomplete.

#### Why class candidates were withheld

Read `coverage.classes.withheld` first. The terminal shows up to three
common categories per group. Review JSON includes the full breakdown.

| Field in `coverage.classes` | What it counts |
| --- | --- |
| `lookup_blockers` | Each unresolved possible container call once. Groups distinguish helper calls, instance and static methods, and unconfirmed framework matches. The sum equals `container_calls.unresolved`. |
| `blade_blockers` | The first unsupported construct per unresolved view. The sum equals `blade_templates.unresolved`. Resolving one construct can reveal another in the same file. |
| `known_callable_calls` | Invocations traced to a known callable. These do not count as dynamic function blockers. |
| `bounded_method_calls` | Calls limited to literal method names by a full ternary or a short `foreach` list. Possible container and reflection lookups still count as blockers. |
| `dynamic_blockers` | Unbounded class operands, dynamic functions and unresolved method calls. A single expression can contribute multiple kinds of evidence. |
| `indirect_markers` | Distinct words such as `class_exists` that suggest indirect use. Strings and comments can match. The list gives no invocation counts. |

For a [literal method list](symbols.md#private-method-review),
class review accepts a call with no arguments or a registration like
`static::$event(fn ($row) => $row->refresh())`. The latter requires one
positional arrow function. Its body can still block class candidates.
Other arguments keep the broader safeguard. A bounded name says nothing
about which implementation runs.

Class review recognises immediately invoked closures and arrow functions.
It also follows a single direct local assignment in a function, method or
closure, including one level of capture by value. Supported targets include
literal closures, arrow functions, `[Handler::class, 'run']` and
`Handler::run(...)`. The class reference, body and arguments still count
as evidence. An anonymous class has its own local scope. Its presence
alone does not interrupt tracking of a surrounding callback. Passing the
callback to its constructor can still invalidate the binding, and calls
inside the class are checked independently.

Reassignment, reference captures, unknown parameters (even
`Closure` or `callable`) and possible container callbacks such as
`[Container::class, 'make']` can still block candidates.

A large group like `instance_get` describes what the analyser could not
resolve. It does not measure unused classes or require application changes.
Keep possible callers in scope when investigating.

### Give a review to a coding agent

For complexity, duplication and advisory findings together, use the
[overview](#read-the-overview) with beta.4 or later. The `review` command
below covers missing references and potential removals only.

**Requires beta.3 or later.** Run from the project root. Add `--with-vendor`
if you have installed Composer dependencies.

```sh
briarpatch review . --format json > review.json
```

To keep the terminal summary and save JSON from the same scan, run
`briarpatch review . --json-report review.json`. Choose a new file each
time. This option refuses to overwrite an existing file and works only
with text output.

Check the exit code and `status` first. Exit `0` with `complete` means the
scan finished. Exit `2` with `incomplete` means you need to address `errors`
and rerun. Briarpatch withholds findings and hints and sets `uncertain`
to `null` on incomplete scans.

The report has `schema_version: 1` and `advisory: true`. Each item in
`findings` has a `kind`, a `name`, a project-relative `path`, a one-based
`line` and a one-based byte `column`.

- For `missing_method`, check the call or callback described by `origin`.
  For `laravel_action`, distinguish a `missing` method from `unresolved`
  inheritance. Check `unindexed_parents` for files to inspect.
- For `function`, check `possible_file_loads` whose `target` matches the
  declaration path. For `private_method`, follow `private_callers` in the
  same class and inspect any `possible_wrapper` before proposing a change.

The report counts uncertain functions and private methods separately in
`uncertain`. Ask the agent to verify callers and explain its evidence before
removing anything.

### Check methods inherited from Composer packages

**Requires beta.3 or later.** Run this from a project with its Composer 2
dependencies installed.

```sh
briarpatch review . --with-vendor
```

If your class extends a package class, a missing method might be inherited.
This option reads the parent and its traits so review can distinguish an
inherited method from a broken call. It prints the number of dependency
types loaded. Only your project's call sites appear in the report.

By default this reads `vendor/composer/installed.json`. If your root
`composer.json` sets `config.vendor-dir` to a directory inside the project
(such as `libraries/vendor`), this option skips that directory during the
project scan and reads package metadata and selected source there instead.
It never falls back to another install or follows symlinks.

Briarpatch never runs Composer or application code. Use the same installed
versions locally and in CI. Missing or invalid metadata and failures reading
or parsing a selected file withhold the review and return exit `2`.

This covers conventional PSR-4 packages with one directory for the matching
namespace prefix. Shared prefixes, custom package paths, symlinks, missing
files and uncertain declarations can leave a call unresolved. Classmaps and
generated loaders are outside this lookup. Dependency types only inform method lookup.
Ordinary `review` and `check` keep their usual file selection.

### Review private methods

Find private methods with no recognised reference and groups of private
methods that only reference each other. No configuration is required.

```sh
briarpatch parse /path/to/project --private-methods
```

The [advisory report](symbols.md#private-method-review) shows where each
candidate is declared and which private methods reference it. Check for
misspelled calls, framework hooks and uses outside the scan before removing
code. Uncertain methods are counted separately. A complete review exits
`0` even with candidates. An incomplete scan withholds the review and exits
`2`. This option leaves `check` and baselines unchanged.

### Inspect PHP type relationships

Run `parse` with `--symbols` to see which declarations match each direct
`extends`, `implements` or trait `use`. This optional [JSON report](symbols.md)
works without a `briarpatch.toml`. Follow [class references](symbols.md#class-references)
such as `new Invoice()` and type hints to the files that declare those types.
For projects with a root `composer.json`,
inspect [PSR-4 lookups](symbols.md#composer-psr-4-lookups),
[classmap candidates and explicitly loaded files](symbols.md#classmaps-and-explicit-files)
in production and development. Follow [PHP includes](symbols.md#file-includes)
from each call site to its target file when the path is known.
[File reachability](symbols.md#file-reachability) shows one possible
route from a web entry point, command or Composer startup file to each
file reached. The [Laravel support matrix](laravel.md) covers provider files,
route registrations, Artisan commands and authorization policies.
For other loading patterns, list the route files as
[additional entry points](symbols.md#configured-entry-points)
in `briarpatch.toml`. The report also traces
[scoped calls](symbols.md#method-lookup) and
[instance calls](symbols.md#instance-calls) to candidate declarations
in classes, traits and parents.

For [function calls](symbols.md#function-calls), inspect which names
PHP can look up across files and namespaces. The report lists
[first-class callable references](symbols.md#first-class-callable-references)
and [callback arguments](symbols.md#string-and-array-callbacks)
separately. The [private method review](symbols.md#private-method-review)
traces private calls back to possible entry points. It highlights isolated
chains and cycles for manual review and leaves CI checks unchanged.

```sh
briarpatch parse /path/to/project --symbols
```
