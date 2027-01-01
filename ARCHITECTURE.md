# Architecture proposal

Briarpatch can [check a PHP project](README.md#try-the-first-check) using a
project-local TOML file. The [roadmap](ROADMAP.md) covers the remaining
checks. Supported PHP versions and the long-term report contract remain open.

## First acceptance case

Set `max_cognitive_complexity = 2` for this example only. Both functions return the same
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

| Input | Expected result in CI and locally | Exit code |
| --- | --- | --- |
| Flat | Score 2 equals the limit. The check passes. | `0` |
| Nested | Report `src/Permission.php:2`, `canPublish`, score 3, limit 2 and contributions from lines 4 and 5. | `1` |
| Malformed | Identify the file and syntax error. Mark the analysis incomplete. | `2` |

If violations and an analysis error occur together, the error takes precedence.
CI should surface both. A valid report must distinguish a clean scan from one
that unexpectedly found no input files.

## Check engine

`check` and `parse` share discovery, the [parser adapter](src/parser.rs)
and diagnostics. Function checks and baselines require configured limits.
The [symbol report](docs/symbols.md) has its own visitor for declarations
and reads optional entry points from the same configuration file.
The [function visitor](src/parser/branches.rs) records decision locations and
nesting within each function. The [engine](src/engine.rs) scores those
decisions and applies the configured limit. Function findings belong to one
project-relative file. The CLI prints them in file and declaration order.

Use TOML with Serde to validate types and reject unknown fields. Both
libraries had releases in the last two months at the December 2026 review
and offer MIT or Apache-2.0 licences. The locked build adds eight compiled
packages for configuration, including derive support, with TOML formatting
disabled. The pinned `php-ast` was already part of the parser build.
The [integration tests](tests/check.rs) exercise all three exit codes using
the same binary on a developer machine and in the Rust checks job.

### Function health

The [function rules](README.md#function-health) share the same tree walk.
On entering a callable, the visitor saves the outer counters and begins a
fresh set. A `try` group adds one level to maximum nesting, while only its
`catch` clauses add [cognitive depth](docs/cognitive-complexity.md). The
visitor tracks both depths and walks logical expressions in source order so
a run of three `&&` operators counts once for cognitive complexity and
three times for cyclomatic complexity.
The engine compares each enabled limit independently. A score equal to its
limit passes. The CLI shows the measured line range, the first location at
maximum depth or the individual decisions contributing to complexity.

The [boundary tests](tests/check.rs) apply exact and one-lower limits to
the same PHP function and method. They also cover source order, independent
closure and arrow scores, and the difference between multiple match
conditions and one multi-catch clause.

### CI and reporting

The [report](src/report.rs) collects findings and diagnostics once. Its status
drives both the exit code and the [versioned JSON report](docs/ci.md#json-report).
Text and JSON share the same evidence, including nesting increments and
the entry point for cyclomatic complexity. Missing input and configuration
errors produce incomplete reports. A failed write or flush exits 2.

The [advisory review](src/report/review.rs) selects candidates once for
both formats. Text streams as candidates are found. The [JSON review](docs/reference.md#give-a-review-to-a-coding-agent)
retains their locations and hints, including caller declarations in place
of internal indices. Only `parse --symbols` requests entry-point tracing.
An incomplete review returns diagnostics and withholds all candidates.

Serde JSON writes directly to a buffered output stream and handles escaping
of paths, symbols and diagnostic messages. It reuses Serde and adds three
compiled packages in the locked build. The December 2026 review found
2026 releases for all three. `serde_json` and `itoa` offer MIT or Apache-2.0
licences and `zmij` uses MIT.

The [acceptance test](tests/check.rs) copies the [sample](examples/php)
into a temporary project and checks all three outcomes in both formats.
[Rust checks](.github/workflows/ci.yml) run those tests on Linux.
The [release binary workflow](.github/workflows/binaries.yml) runs both
integration suites against native release builds on Linux, macOS and Windows.
Each job logs the Rust host target. The [packaging script](scripts/package.py)
collects licence notices from the locked crates and the Rust toolchain.
It checks the archive digest, extracts the files, compares them with the
originals and runs the sample with the extracted binary. Successful jobs
keep [review downloads](CONTRIBUTING.md#verify-a-review-download) for seven days.

The [GitHub Action](action.yml) uses the runner's Node runtime and built-in
modules. It builds from its own checkout and invokes the same CLI as a local
check. The [adapter](scripts/action.cjs) translates the JSON report into
file and line annotations, prefixes paths for nested projects and preserves
the CLI exit code. The original report retains source byte columns and
evidence. An opt-in review reuses the binary for a second pass after
a complete check. The CLI writes a new JSON file with `--json-report`
and renders the same scan as text. Keep text and diagnostics together
and render a limited preview as literal code in the job summary.
Check the JSON status against the exit code before publishing its path.
Only a complete review supplies an advisory count.
Candidate names and paths can contain workflow commands or Markdown.
Review candidates stay advisory. Incomplete analysis fails either pass.
The native jobs exercise the Action against the sample project.

The [release assembly](scripts/assemble.py) combines the three verified
archives into one [Composer package](docs/composer.md). A single lockfile
works across the supported platforms at the cost of downloading all three
binaries. The [launcher](bin/briarpatch) selects a local
binary and passes arguments directly to it, preserving the working directory,
standard streams and check outcomes. There is no install hook or runtime download.

Release assembly also fills the [Homebrew formula](packaging/homebrew/briarpatch.rb.in)
with the native archive names and SHA-256 digests. Including it in the
signed release set binds the installer to the same commit as the binaries.
Rehearsals prime the Homebrew download cache on macOS and Linux so the
same formula can run before the release URLs are public.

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
5. **Report.** Sort findings deterministically. Render text, JSON and
   GitHub annotations from the same result. The CI adapter translates outcomes
   into job status. It must not recalculate scores or limits.

A finding needs a stable rule identifier, project-relative path, source range,
symbol when available, evidence and severity. A scored finding includes its
value and limit. Keep the explanation independent of the output format.

## Baseline matching

The [baseline](docs/ci.md#baselines) records version 1 entries with a qualified
symbol, rule, configured limit and observed score. The visitor counts all
concrete declarations when baselining, including those without violations.
An allowance applies only to a unique declaration with the same rule and
limit. Symbol matching folds ASCII case. A different body under the same
named symbol can retain its allowance up to the saved score.

For anonymous code the identity includes the enclosing callable or namespace
and an XXH3-128 fingerprint of the measured source span with CRLF normalised
to LF. This keeps source code out of the file and avoids relying on line
numbers or sibling order. Identical anonymous definitions in one scope are
ambiguous. The fingerprint is for matching only. Changes to the algorithm
or measured span require a baseline format review.

The locked build adds one Rust package, `xxhash-rust` 0.8.21, with the
`xxh3` feature and no additional dependencies. The December 2026 review
found a November 2026 release under the Boost Software License 1.0.
Scans collect identities when baselines or exceptions are in use.

## Reviewed exceptions

[Exceptions](docs/ci.md#reviewed-exceptions) are project configuration.
Only named functions and methods qualify. They share the baseline declaration
counts and ASCII case matching. Validate any requested baseline first and
reject overlaps before applying either policy. Snapshot creation excludes
reviewed keys even when the score exceeds the exception ceiling.

Keep the measured score and project limit intact. On a complete scan, move
a uniquely matched finding within its reviewed ceiling into the exception
record. Higher scores and ambiguous targets stay in the active findings.
Configuration order determines the order of review notices. The report
keeps the existing schema for projects without exceptions.

## Duplicate detection

When enabled, [the adapter](src/parser/tokens.rs) lexes the same source
buffer after a successful parse. The parser drops its token stream. A
second lexical pass lets us discard the tree after each file as before.
`php-lexer` 0.30.1 already ships in the locked parser dependency graph.
It shares the [parser's maintenance and BSD licence](docs/parser-decision.md)
and adds no new package to the build. Stop at the parser's
`__halt_compiler()` payload boundary.

Intern exact pairs of token kind and spelling. The dictionary resolves
hash collisions by equality. Give each PHP opening tag and
namespace import a unique ID. The statement visitor records import spans
in source order so the lexer can skip their contents without joining the
code on either side. Trait uses and closure captures retain their tokens.
Concatenate files in path order and retain one-based source spans.

[The detector](src/duplication.rs) sorts suffixes by doubling prefix
lengths. The first pass orders pairs of token IDs. After each pass,
equal prefix ranks occupy contiguous runs. Only those ties need sorting
by the next half of the prefix. A suffix ending before that half sorts
first. Kasai's algorithm then verifies adjacent common prefixes by
comparing token IDs. A stack groups contiguous suffixes sharing a
prefix. Cap its length by the distance between the outermost starts so a
single overlapping occurrence cannot count twice.

Consider longer candidates first, breaking ties by earliest source position
then widest interval. Reserve disjoint copies in source order. Each interval
can return at most one unused start for shorter matches. This greedy choice
limits redundant reports and can omit shorter alternatives. The index uses
linear storage and the comparison sorts cost O(n log² n) time for n tokens.
See the [measurements](research/duplication.md) for repetitive inputs.

## PHP type index

`parse --symbols` uses the parser's [type visitor](src/parser/types.rs) to
record direct relationships in each successfully parsed file. The visitor
observes namespace and import statements in source order. It retains a
declaration's namespace even when an import uses the same local spelling
elsewhere. Anonymous classes carry their own parent and trait references.
Restore the outer owner after visiting nested declarations.

After discovery and parsing, [index the declarations](src/symbols.rs) in
path and source order. Resolve direct names against all candidates before
checking their kind. File traversal order and duplicate names must never
select a winner. Target indices are local to the report. An incomplete
scan preserves the successful declarations and withholds all targets.

This stage records syntax. A unique name match can still depend on a
conditional declaration or an autoloader. Keep loading and reachability
decisions separate until their evidence is available.

[Class references](src/parser/types/classes.rs) share the declaration index
and ambiguity rules with direct relationships. Collect the class operand
independently of member lookup. In `Child::method()` the child can live in
one file and the inherited method in another. Keep the class reference
even when a dynamic member name prevents method lookup. Incomplete scans
preserve reference sites without linking them to declarations.

### Method lookup

[Resolve method calls](src/symbols/methods.rs) after linking the type graph.
Search for the requested name on demand. A local declaration wins, followed
by trait imports, then an inherited declaration. Only a definite
miss permits falling back to the next level. Preserve the original owner
when a method comes from a nested trait.

[Apply trait rules](src/symbols/methods/traits.rs) at the importing type.
The qualifier identifies a direct import even when the method body lives
in a nested trait. Resolve aliases against the original exports so a method
excluded by `insteadof` can still be aliased. Remove only the named losers.
Two remaining implementations stay ambiguous. Carry visibility changes on
the candidate so inheritance uses the local visibility and other consumers
still see the original declaration.

A single call can visit up to 128 declarations across the entire search.
This bounds recursion and repeated visits through diamonds without copying
whole method lists to each child. A budget exit leaves the target unknown.
The result describes a declaration candidate only. Assessing access, binding
and reachability requires more evidence.

[Collect instance calls](src/parser/types.rs) in the same pass as scoped calls.
Track the enclosing type and the availability of `$this` separately. A static
closure still has a lexical class scope for `self`, but it cannot borrow the
outer method's instance. Restore both values after nested expressions and
declarations. Only use the immediate receiver for each lookup. A method
returning an object can change the type halfway through a call chain.

The [binding visitor](src/parser/types/bindings.rs) checks parameter uses
across a whole callable before recording any receiver. Keep the expanded
type at each direct receiver offset. Nested functions, closures and arrows
run their own check. A write on a later loop iteration or a possible
by-reference argument invalidates the parameter throughout the body.
For a local assigned directly from a named `new`, reuse the whole-body
check and record the assignment span. Only seed these bindings in the
outer statement list of a named function or method. Reject receiver uses
before the assignment ends. This object has a fixed class even when
subclasses exist. Require an unambiguous concrete class and rule out
inherited methods and magic handlers before warning.

During the [class prepass](src/parser/types/classes.rs), index typed
instance properties and promoted constructor parameters by file-local
owner and case-sensitive property name. This covers calls before the
declaration. Only read the index for a direct property on an available
`$this`. Nested classes have distinct owners. Leave inherited properties
and hooks unresolved.

Use normal method lookup on the declared parameter or property type.
Keep a possible private name hint in the calling class because the
actual object can be a subclass.

### Function calls and first-class callable references

Expand each function name once at the call site. Use the same ordered names
for the function report and the builtin callback check so imports and
fallbacks agree. Record the location of computed calls and keep walking the
arguments. In `$handler(clean($value))`, the target of `$handler` is unknown
but the inner call still provides a name to look up.

[Callable creation](src/symbols/callables.rs) can refer to a declaration
without executing its body. Keep those sites separate from invocations.
Reuse the method resolver for `::` and `->`. Index named functions separately
so function targets cannot change the indices of existing type declarations.

An unqualified function name in a namespace can refer to a local function
or fall back to a global one. Record both lookups in order. A declaration
in a scanned file may be conditional or never loaded. Even a unique lookup
cannot tell us which function was available at runtime.

### File includes

Collect the include keyword and its position while walking expressions.
Keep literal suffixes anchored to `__DIR__` until the discovery snapshot is
complete. Resolve only against parsed and ignored paths. Discard unresolved
operands from the report so source strings and absolute paths stay local.

[Trace matched includes](src/symbols/includes.rs) iteratively from Composer's
production and development files. A path through conditional code or a
function body is sufficient to withhold an advisory candidate. It cannot
establish runtime execution. Keep direct references stronger than this hint.

### Named function review

Record incoming references on each unique function as its lookup resolves.
Both lookup paths count for conditional namespace fallbacks. Only interpret
callback arguments after checking for namespaced replacements of builtins.

For `__NAMESPACE__` concatenated with one literal string, join the two
values exactly as written. Use the resulting function name in recognised
callback positions and feed the same name to the ordinary string hints.
Skip the suffix as a separate hint so `'\escape'` inside the expression
does not hide an unrelated global function. In the global namespace the
prefix is empty and the resulting string may still name a private method.

Keep one set of case-folded fingerprints of possible function names across
the scan. A callback can be stored in a different file from its declaration.
A collision can only withhold a review candidate. Discard the set after
resolution. An explicitly autoloaded file can expose helpers to templates
or downstream packages, so keep its unreferenced functions uncertain.
See the [review limits](docs/symbols.md#named-function-review).

[Guarded strings](src/parser/types/guarded.rs) feed the same fingerprints.
Keep literal lists local to a statement sequence. Require a strict
`in_array` check, either alone or last in an `&&` chain. Match the same
variable and literal key in a prefixed argument to the first statement
of the positive branch. Only expand builtins resolved to global names.
Bound the list even when a merge repeats its inputs. Indirect writes can
invalidate a list at runtime, so never turn a generated name into a
resolved reference or treat its absence as proof of dead code.

Apply [Drupal conventions](src/symbols/drupal.rs) only after a complete
scan identifies the project through Composer or the core kernel declaration
at its expected path. Use the existing function hint so a matching call,
duplicate declaration, attribute or autoload hint keeps its precedence.
Documentation examples and hooks get distinct reasons. Neither adds a
call edge or makes the containing file reachable.

### Callback arguments

A pair of strings can describe ordinary data. Only interpret it as a
possible callback when the [builtin signature](src/parser/types/callbacks.rs)
identifies that argument. Resolve imports on the callee and on class
constants such as `Handler::class`. Use the decoded runtime spelling for
strings, even when a matching import is in scope.

A call like `array_map($fn, $rows)` inside a namespace may select a project
function with a different signature. Check for that declaration after
indexing all files. Skip the builtin interpretation on a match, even for
a conditional declaration. Otherwise preserve the namespace candidate so
consumers can see the assumption about PHP's global fallback.

Apply uncertainty from callback arguments after checking for local functions
that shadow builtins. Keep the enclosing type's source position so a dynamic
callback only affects its own class. A stored pair with a local receiver
and computed method name warrants caution independently of its consumer.

Follow literal array indices 0 and 1 even when written in reverse order.
An unpack can fill the callback slot, so keep its location and withhold a
target unless an explicit named callback supplies the value. Treat a literal
method name in braces as a single reference. Counting it again as an
unrelated string would hide isolated recursive calls.

For missing method warnings, keep the distinction between an array
written directly in a callback argument and one traced back to a
variable or table. Only the former gives a literal site in the calling
method. Exclude closures that can change scope. After removing shadowed
builtins, apply the same receiver, inheritance and magic method checks
as for direct calls. Leave declaration review independent of the warning.

For a literal `Closure::fromCallable([self::$one, 'run'])`, the
[instance collector](src/parser/types/instances.rs) keeps the callback
index until the whole file has been visited. Only consider a private
static slot on a named final class without trait imports or methods
returning by reference. Require an earlier `new self()` assignment in
the same method. Accept strict comparisons, access to the object's
properties, returns by value and recognised callback reads. Invalidate
the slot on an unrecognised use, even in a later method. Computed
static properties, includes and eval invalidate all slots in that class.
Resolve surviving receivers with the existing method and magic hook
lookup. This is local source evidence. External reflection and code
rebound to the class can still change a private property at runtime.

Keep the callback site even when the argument is computed. A method
array can provide a receiver while leaving the method name unknown.
Record both facts. For a local callback variable, collect literal
assignments from one statement list in source order. Named functions
and methods have their own locals. Skip file scope and closures, where
variables can already be shared by reference. A branch or loop can
supply its own block. Look up the last assignment before each argument.
Reject reads inside its right-hand side, before the first assignment or
past the end of the block. Each loop iteration must pass the assignment
before reaching the call, even if the call sits in a deeper branch.

An unrecorded write anywhere in the body invalidates all uses.
Apply the whole-body checks below before publishing any targets,
and key the result by the argument's source offset. Only
decode a string or pair of at most 512 source bytes per use. Keep the
original expression location and resolve the target in the normal pass.

A callback slot is a safe read only if every use shares the same
namespace fallback or all are explicit global calls. A local replacement
could otherwise take the variable by reference and change its value
before the next call. The existing shadowing check drops all uses with
the same replacement together.
See the [symbol resolution review](research/symbols.md) for examples.

[Callback tables](src/parser/types/tables.rs) supply possible targets
for indexed reads in recognised callback positions. Key local literals
by assignment offset and properties by declaration owner and name.
Defer linking until the file has been visited so the setup method can
appear after the caller. Keep the first source position for each distinct
method in a table and carry the caller's namespace fallback to every link.

Keep the dynamic site even when every visible row has a literal pair.
The [property checks](src/parser/types/tables/guards.rs) narrow its effect
on private review only for ordinary private array properties. Register
those before visiting methods. A recognised read or write marks the exact
property expression span. Any other access invalidates the property
throughout the class, including earlier reads. Require a global builtin
without a namespace fallback so a replacement cannot modify the argument.

Accumulate all possible names across assignments, regardless of key or
execution order. For a copied column, check every positional row for
references, spreads and explicit keys. Check the source variable across
the entire method before accepting a copy. Keep uncertainty if a table
reaches the target limit or a read exceeds the file link budget.
At review time check imported traits and bound scopes, which can share
private storage. A property fingerprint collision only withholds a finding.
This analysis cannot establish the contents of a deserialised object or
exclude reflective writes from elsewhere.

### Missing method references

Use the same method lookup for ordinary calls and first-class callables.
Record literal `self::`, `parent::` and `$this->` sites in methods outside
closures, since closures can be rebound. For an abstract caller, only
check `self::` and `parent::` inside static methods. Require evidence that
the target is absent and no magic handler can handle the call. The advisory review
prints the reference location independently of the private method graph.
It never infers a rename or changes reachability from a missing target.

Normally only `not_found` establishes absence. When lookup stops at an
unindexed parent, match its expanded name against PHP's [Exception](https://www.php.net/manual/en/class.exception.php),
[ErrorException](https://www.php.net/manual/en/class.errorexception.php)
and [SPL exceptions](https://www.php.net/manual/en/spl.exceptions.php).
These classes share the same method names except for `ErrorException::getSeverity`.

[stdClass](https://www.php.net/manual/en/class.stdclass.php) permits dynamic
properties but declares no methods. For [php_user_filter](https://www.php.net/manual/en/class.php-user-filter.php)
preserve all three [stream filter methods](https://github.com/php/php-src/blob/PHP-8.5/ext/standard/user_filters.stub.php).

For `DateTime`, `DateTimeImmutable` and `DateTimeZone`, use the union of methods
per class in PHP 8.0 through 8.5. Keep the two conversion factories separate.
When updating the list in `src/symbols/methods/parents.rs`, check the
[PHP date declarations](https://github.com/php/php-src/blob/PHP-8.5/ext/date/php_date.stub.php)
for additions. This keeps review independent of the installed PHP runtime
and can hide a version-specific incompatibility.

Check these lists for calls, callables, callback arrays and magic handlers.
Keep `unresolved_relation` in the source index and skip file hints for
these built-ins. An unknown parent or trait still withholds the finding.

For a literal static call on a named class, use the expanded class name
even at file scope or inside a closure. Rebinding cannot change that
name. Require one indexed class or enum and rule out `__callStatic`.
A known `__call` needs a compatible current object. Named functions and
static methods have no such object. For an instance method, check both
directions of inheritance because a base method can run on a child.
A recognised native parent ends the search for project ancestors.
Keep the warning suppressed for uncertain ancestry, rebindable closures,
instance methods on traits and file scope (an include can inherit `$this`).
Keep caller context internal to review. A named receiver on an instance call such as
`(new Item())->save()` is outside this rule.

Treat enums as final for instance review. Keep the backing type flag out
of the symbol report. When a method has no source declaration, exclude
PHP's [`cases`](https://www.php.net/manual/en/language.enumerations.listing.php)
on every enum and [`from` and `tryFrom`](https://www.php.net/manual/en/class.backedenum.php)
on backed enums. Apply this check to literal calls, first-class callables
and callback arrays without inventing method indices.

For `parent::`, start method lookup at the direct parent and check both
magic handlers from the calling class. Keep the parent index for the
diagnostic so a child method with the same name cannot hide the broken
reference. Keep this index out of the public symbol report.

For `$this`, require a final class or evidence of direct construction.
Record lexical `new self()` during parsing. Resolve named construction
and parent links across the complete index before reviewing any calls.
Even an anonymous subclass can supply a hook, so any known subclass
withholds the instance warning. This evidence stays out of the public
symbol report. External subclasses and conditional calls remain possible.

### Private method review

Collect the class's private method names before visiting its body so that
source order cannot hide an indirect reference. Match literal names within
that class and retain only the reason for uncertainty. Computed dispatch
can affect every private method in the class.

For computed method calls and first-class method references, inspect
the outer operands of concatenation and the ends of interpolated strings.
Only a literal there constrains the name. Keep the byte lengths and
fingerprints of the decoded prefix and suffix after folding ASCII case.
A matching method must fit both parts without overlap. The middle may be
empty. Keep the call target unknown. Apply patterns from nested traits
and propagate uncertainty to private methods called by a match. Other
string hints still apply independently.

A call with no fixed part, or more than 32 such patterns in one class or
trait, restores uncertainty for all names in that scope. This bounds
comparisons for generated code.

Apply the same matcher to a single local assignment in a method statement
list. Limit the right-hand side to 512 source bytes and store the pattern
once. Check the whole method for conflicting uses before associating the
pattern with each call offset. Reject dispatch before the assignment ends
or outside its block, where execution could skip the write. The ordinary
visitor still records the original dynamic call.

A read as an array key cannot change the name. Treat the second argument
of `method_exists` as a read when both arguments are positional. Check the first
argument for side effects. For unqualified calls, retain the namespace
candidate until the project function index can rule out a replacement
that takes the name by reference. A match restores uncertainty for all
private names before trait consumers are reviewed.

A [bounded pass](src/parser/types/bindings.rs) recognises by-value,
non-variadic `\Closure` parameters and local closures or arrows assigned
directly at method top level. Only record direct calls after the binding.
Check the entire method for other uses before trusting any call. A later
assignment could reach an earlier invocation through a loop.

[Closure factories](src/parser/types/factories.rs) can supply a local
binding through a direct `self::` static or `$this->` instance call.
Index private methods by declaring class and case-insensitive name before
visiting callers. Require a final literal closure return and check every
earlier return in that scope, including `finally` blocks. Skip nested
function bodies. Reject generators, returns by reference and walks that
exceed the depth limit. The regular visitor
still records the factory call and visits the returned closure body.

A nullable `\Closure` has only one callable alternative. Treat a bare
variable, its negation or a strict comparison to null in an `if` or
`elseif` condition as a read. Still check every branch for other uses.
A standalone `??=` with a literal closure or arrow preserves the binding.
Visit the default expression so a by-reference capture still invalidates it.

Discard a binding on other writes, argument passing, by-reference captures
or a matching catch variable. For one level of nested functions, check
by-value copies in an isolated scope. Arrows capture implicitly. Ordinary
closures require an explicit `use`. Only consider bindings completed
before the nested function, remove names shadowed by parameters and
attach surviving calls to the outer binding for final validation.
Limit repeated work to 32 eligible closure names of up to 512 bytes each
per method. Above the count limit skip capture analysis for that method.

Abandon the pass on indirect writes such as `extract`, jumps, unsupported
bindings or expression nesting beyond 128. The main visitor still scans
nested bodies, checks depth and records every dynamic call. Only file-local
offsets of qualifying calls can suppress the class-wide hint.

After a complete scan, use resolved declaration indices for targets and
the enclosing method's file, line and column for callers. Source positions
survive sorting the declarations. Closures inherit the enclosing method.
A nested class or named function starts a fresh scope.

For an [inline bound closure](src/parser/types/bound.rs), associate the
literal's file-local offset with the explicit class scope. Switch visibility
only while visiting that expression. Sibling arguments stay in the original
scope. Collect name fingerprints and bounded patterns under the resolved
class name until private review. A matching hint can protect a method and
its callees without assuming a receiver type or a real call. An unrelated
function variable supplies no method name for the bound class.

For `Closure::call`, only recognise a non-static closure or arrow literal.
Use the object supplied as `newThis` to identify a possible class. The
binding pass treats that argument as a receiver and still visits every
other argument for changes to the variable. A constructed object gives a
specific class. A typed parameter or property may hold an instance of the
enclosing class, so retain possible uses there too.

For a stored closure, the binding pass and the symbol collector use the
[same adjacent statements](src/parser/types/adjacent.rs) as stored
reflectors. Look ahead to the call so the temporary class is known
before visiting the closure body. Keep the original scope as well. A
later invocation of the variable can still use the original object.

[Reflection lookups](src/parser/types/reflection.rs) can cross files. Keep
the inspected class and any literal method name until the type index is
complete. Apply the hint to a unique class or to every indexed variant
of a trait within the visit budget. Larger groups already put all private
names in doubt, as does a computed method name. Metadata inspection alone
creates no call edge.

For stored closures, reflectors and wrapper leads, follow consecutive
plain assignments such as `$b = $a; $c = $b;` in the same statement list.
Track only the latest local. A copy cannot start a scan, so the walk stays
linear without a table of aliases. Stop at reference assignments, other
statements and block boundaries.

Follow the receiver of the next call back to that variable so a chained
reflection invocation keeps the position of the lookup. Never search
arguments or closure bodies for a matching variable. Reuse the inline
lookup rules for class names, method names and visibility filters.

[Wrapper leads](docs/symbols.md#calls-through-wrappers) stay outside
the call graph. Require a unique wrapper class that constructs a PHP
reflector and calls `invoke` or `invokeArgs` inside `__call`. For a
factory, check that the class declares the public static method. Keep
the lead only when normal method lookup finds no implementation.
These signals can come from unrelated objects. A shared method name
alone cannot establish which class receives a forwarded call.

Trait consumers may appear in other files. Collect case-insensitive
fingerprints of method declarations, calls and plausible literal names
per trait. This keeps arbitrary string contents out of the index. A hash
collision can only withhold a candidate. Resolve dynamic callback and
reflection hints before reviewing any consumer so file order has no effect.

Follow plain trait imports iteratively. Check each private name against
every indexed trait with the imported name, including nested imports in
each variant. Leave ambiguous links unresolved for method lookup. Count
each variant and repeated import towards a 128-visit budget. If traversal
exceeds the budget, encounters an adaptation or lacks a complete set of
names, retain class-wide uncertainty. A matching name adds uncertainty
to that method and its downstream calls without inventing a receiver.

Within each class, follow calls, first-class references and callbacks
from outside the reviewed methods. Then propagate uncertainty from methods
with indirect-use hints to any remaining methods they can reach. The
iterative traversal visits each method at most once and leaves isolated
cycles without an entry path. Even a public caller may never run, so keep
[these results](research/private-methods.md) out of enforced checks.

Keep the enclosing method position for unresolved function calls and
retained builtin callbacks. Check those positions after tracing entry
paths and indirect hints. If any caller has either kind of path or falls
outside the private graph, mark every remaining path uncertain. This
avoids adding an edge to every possible target or letting an isolated
callback supply its own entry path. Traits keep their broader hint
because consumers have a different method graph.

For a direct invocation of a `callable` parameter, the binding pass
records the variable use only if the parameter survives the whole
body unchanged. Mark incoming edges with a literal closure, a forwarded
parameter or an unknown input. After indirect hints are available,
one pass finds private methods with only literal inputs. A second
accepts forwarding from those methods. Both require observed callers
and no indirect hints. This bounds the work to two scans of the edges
and prevents cycles from supplying their own evidence. The result
only refines the dynamic dispatch precaution for that invocation.
It creates no new call edges.

### Composer mapping evidence

The [PSR-4 lookup](src/composer.rs) uses the regular `composer.json` at
the selected root and the same discovery snapshot as the type index.
Never follow paths from a manifest, execute project scripts or include
generated PHP. Preserve lookup order even when a directory is outside
the scan. An earlier unknown candidate prevents a confident later choice.

Keep the [mapping table](docs/symbols.md#composer-psr-4-lookups) separate
from declaration resolution. Two files can declare the same class while
a mapping selects only one of them. A declaration lookup can also succeed
when its spelling would miss the expected file on a case-sensitive disk.
The report stores one lookup per exact name so repeated references share
the same evidence. It leaves the original ambiguity visible in both cases.

[Classmap candidates and eager includes](src/composer/autoload.rs) use a
separate view for each applicable mode. Keep every distinct candidate path
for a name. Composer can pick a winner when generating a loader, but the
scan cannot establish that order or inspect generated replacements. Apply
exclusions only to classmap candidates. A file excluded from a classmap
can still run through an explicit include, even if it declares no types.

### Installed dependencies in method review

Only `review --with-vendor` requests [dependency lookup](src/composer/vendor.rs).
Finish the ordinary project scan, private method analysis and route checks
first. Keep the original type index for receivers. Append only declarations
needed by missing parent and trait links, then repeat method lookup on the
project's calls, first-class callables and callback arrays. Dependency calls
and function hints stay out of the project. The PHP file count still describes
the project scan. Report loaded dependency types separately.

Read the root manifest once. With the option enabled, exclude the exact
project-relative `config.vendor-dir` (default `vendor`) from discovery.
Use that same directory for Composer 2 `composer/installed.json` and package
sources. Never fall back to a potentially stale install at the default path.
Require a conventional package installation and an unambiguous directory for
the longest matching nonempty PSR-4 prefix. Match each component against
directory entries with exact spelling, refuse symlinks and require regular
files. Never execute a loader. Require the exact declaration and a compatible
kind. Follow parents and traits iteratively, visiting each requested name once.
Unresolved links still suppress findings. Invalid metadata or a failed read
or parse of selected source makes this review incomplete.

### File reachability

[Trace dependencies](src/symbols/files.rs) after resolving names against
the complete scan. Start a breadth-first search with all recognised entry
points in path order. Visit outgoing references in a fixed order and keep
one predecessor and source location per reached file. This gives a shortest
explanation even through cycles without storing every path. Withhold the
trace when lossy path conversion could merge two parsed files.

Match [configured entry points](docs/symbols.md#configured-entry-points)
against the project-relative paths of parsed files. Never read a file
because it appears in configuration. A stale path makes the symbol scan
incomplete before any references are resolved. Preserve automatic roots
and all reasons for selecting a file. A configured root supplies evidence
only for the file trace.

The trace deliberately combines production and development evidence.
Keep the named-function review's narrower include walk separate. A type
hint or a possible web entry point cannot establish that Composer loads a
helper at startup. Missing paths do not change review or enforcement.

[Laravel route discovery](docs/symbols.md#laravel-route-discovery) adds
possible references to this graph. The [parser](src/parser/types/laravel.rs)
records registration sites while names and imports are in scope. The
[resolver](src/symbols/laravel.rs) checks them after a complete scan so
a helper declared in a later file can rule out a match. Keep these links
separate from ordinary PHP includes. A framework convention cannot prove
that a helper runs at Composer startup.

Keep [controller actions](docs/symbols.md#laravel-controller-actions)
separate from both route file discovery and ordinary calls. Capture the
action argument while imports are in scope. Use the existing method
resolver after a complete Laravel scan so parent and trait lookup have
the same ambiguity checks and budget as direct calls. A registration
can name a method even when its route file has no traced entry point.

For [console commands](docs/symbols.md#laravel-console-commands), wait
until the type index and production Composer lookups are available.
[Command discovery](src/symbols/laravel/commands.rs) follows unique parent
links iteratively and caches ancestry within the scan. Link the loader to
each concrete command. Let ordinary type relations reach shared bases
and traits. A directory name alone adds no paths.

For [authorization policies](docs/symbols.md#laravel-authorization-policies),
match model and policy names against the resolved types and production
Composer paths. When both candidates and explicit registrations exist,
walk the graph once without inferred policy links to identify reachable
overrides. This keeps disconnected test providers from suppressing
application policies. Add the remaining links before choosing shortest
paths. Only the diagnostic file trace uses these links.

For [provider files](docs/symbols.md#laravel-provider-files), connect a
bootstrap call to the file containing the registrations. Ordinary class
references then lead to provider declarations. This preserves the source
of each step and avoids treating every class in the file as a registered
provider. A custom application must resolve to one direct subclass. If
its declared `configPath` override cannot be interpreted, leave the path
unknown. Falling back to the default directory could connect a stale copy
of the configuration.

## Performance targets

Initial targets for full analysis are under 2 seconds for 1,000 PHP files
and under 15 seconds for 10,000 files. Aim for under a second for a typical
incremental change. The [first full-project measurements](research/performance.md)
met the two file-count targets on generated classes. The largest public
sample had 1,763 files. Measure larger real projects before generalising
those results. The incremental target remains unverified. Compare any
future incremental results with a clean scan.

## Beyond the first check

- **Scoring.** Document branches, logical operator sequences, closures,
  recursion and PHP-specific constructs using hand-scored examples. Treat
  defaults as hypotheses until calibration.
- **Reachability.** Track known references and unresolved dynamic uses. Cover
  routes, container bindings, jobs, listeners, model conventions and templates
  incrementally. Unsupported patterns must lower confidence.

Keep the initial implementation small. Introduce a new crate, cache or
extension boundary when a real caller or benchmark justifies it.
