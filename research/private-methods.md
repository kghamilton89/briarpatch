# M11 · Private method review

The [first diagnostic](../docs/symbols.md#private-method-review) asks which
private methods have a recognised reference. It makes no claim about which
code runs.

## Labelled cases

The [fixture](../tests/fixtures/private-methods.php) covers 15 methods.

| Expected use | Referenced | Uncertain | No reference found |
| --- | ---: | ---: | ---: |
| Six direct or callable references | 6 | 0 | 0 |
| Six indirect or uncertain uses | 0 | 6 | 0 |
| Three unused methods | 0 | 1 | 2 |

Both review candidates are unused. A call to `Other::discarded` does
not hide `Formatter::discarded`. The one miss is `Coincidence::archive`.
The class returns the unrelated string `'archive'`. Ignoring such strings
would also risk missing a callback name passed through a variable.

## Paths through private callers

The [path tests](../tests/parse.rs) cover a self-call and a chain leading
into a cycle. The first scan finds no entry path to any of them. Adding
one call from a public method gives the four linked methods an entry path
while leaving the separate self-call isolated.

An attribute on a method in a second cycle makes that cycle and its
downstream helpers uncertain. A protected caller gives one shared helper
an entry path even though another caller remains uncertain.

## Indirect calls

The [dispatch tests](../tests/parse.rs) check five exact references including
a reversed pair of numeric keys. A braced self-call still has no entry path.
Seven unresolved examples keep a private method uncertain. Two controls
keep an unrelated private method available for review when another class
owns the stored pair or a project function shadows a builtin.

## Public source check

On the [pinned projects](calibration/README.md#what-we-measured), the M10
resolver found references for 364 of 365 eligible methods. The remaining
method, [Composer's `formatHtml`](https://github.com/composer/composer/blob/3e38919bc9a2c3c026f2151b5e56d04084ce8f0b/src/Composer/Console/HtmlOutputFormatter.php#L74-L80),
is passed to `Closure::fromCallable`. Recognising that callback leaves all
365 referenced across BookStack (7), Laravel (26) and Composer (332).
Of those, 113 have at least one private caller in the same class,
including self-calls. All 365 have a possible entry path. This sample
has no independently labelled unused methods, so it cannot measure
how many we missed.

[Laravel's `Collection::zip`](https://github.com/laravel/framework/blob/bd8aeb64d3f9fa4b11690d702bdf289f5f32ae97/src/Illuminate/Collections/Collection.php#L1799-L1805)
supplies the callback to `array_map` through `...$params`. The scan records
the unpack without following assignments. Reading the source shows a
closure in the first position. No private method target is inferred.

## Controlled changes

The [calibration script](calibration/private_methods.py) inserts a uniquely
named private helper and a public entry method in each of 1,747 named class
declarations. It uses temporary copies of the three pinned source trees.
Every scenario starts from the original files. The script checks the file
and class counts, locates each inserted helper and scores only those helpers.
It never executes PHP.

A review candidate has `no_reference_found` or `no_entry_path`. An uncertain
result counts as a miss for an isolated helper. For a helper with a caller
it counts as withheld, separately from a resolved entry path.

### Reflection guard

These results compare the original seven scenarios before and after the
reflection guard, prior to narrowing trait uncertainty.

| Scenario | Review candidates before | Review candidates after | Entry path after | Uncertain after |
| --- | ---: | ---: | ---: | ---: |
| No calls | 1,220 | 1,220 | 0 | 527 |
| Self-call only | 1,220 | 1,220 | 0 | 527 |
| Direct public caller | 0 | 0 | 1,745 | 2 |
| Indexed callback | 0 | 0 | 1,745 | 2 |
| Variable method name | 0 | 0 | 0 | 1,747 |
| `ReflectionMethod` with a computed name | 1,220 | 0 | 0 | 1,747 |
| Inline `ReflectionClass::getMethod` with a computed name | 1,220 | 0 | 0 | 1,747 |

Briarpatch surfaced **2,440 of 3,494 isolated helpers (69.8%)**. In each
isolated scenario it caught 403 of 487 in BookStack, 623 of 1,014 in Laravel
and 194 of 246 in Composer. The 527 misses per scenario split into 291
trait uses, 233 dynamic dispatch hints, two ambiguous declarations and one
reflection hint. Each method reports one reason even if several apply.

The [previous build](https://github.com/kghamilton89/briarpatch/commit/625614ab0ef4fe00e2f2f21cfb51851c7e9012fa)
put 2,440 of the 8,735 connected helpers on the review list. Both reflection
scenarios built the method name from two strings. The class was known
but there was no matching literal. The [reflection guard](../docs/symbols.md#reflection)
reduced those false alarms to **0 of 8,735**. Of these, 3,490 had an entry
path and 5,245 remained uncertain.

These are paired source changes in the same classes. The labels describe
the calls the script introduced. They cannot establish production accuracy,
runtime reachability or whether a framework can discover an injected method.
The reflection examples also informed the fix. Keep the results advisory
and test additional patterns independently.

### Trait consumers

Previously, any trait import could hide every private helper in its class.
With [name-specific hints](../docs/symbols.md#private-method-review), the
same two isolated scenarios surfaced **2,582 of 3,494 helpers (73.9%)**,
up 142. Each scenario found 408 in BookStack, 687 in Laravel and 196 in
Composer. Of the 456 misses per scenario, 272 reported dynamic dispatch,
181 trait use, two ambiguous declarations and one reflection.

Two additional controls move the public method into a separate trait for
each class. The only difference between the two controls is a call to the
private helper inside that trait.

| Scenario | Candidates before | Candidates after | Total helpers |
| --- | ---: | ---: | ---: |
| No calls | 1,220 | 1,291 | 1,747 |
| Self-call only | 1,220 | 1,291 | 1,747 |
| Five original connected scenarios | 0 | 0 | 8,735 |
| Empty trait entry method | 0 | 1,291 | 1,747 |
| Trait is the only caller | 0 | 0 | 1,747 |

All 1,747 trait-only calls remained uncertain. Across the six connected
scenarios, **0 of 10,482** helpers appeared on the review list. The empty
trait scenario is a separate control and is excluded from the 73.9% figure
to keep the original comparison consistent. These are synthetic changes
to public projects. They provide no estimate of real-world precision.

### Direct closure calls

Middleware often calls a parameter such as `$next($request)`. Treating
every such call as a potential reference to every private method hid
unrelated helpers. The [updated review](../docs/symbols.md#private-method-review)
recognises a parameter typed as `\Closure` when it is only invoked directly.

| Scenario | Candidates before | Candidates after | Total helpers |
| --- | ---: | ---: | ---: |
| No calls | 1,291 | 1,328 | 1,747 |
| Self-call only | 1,291 | 1,328 | 1,747 |
| Empty trait entry method | 1,291 | 1,328 | 1,747 |
| Six previous connected scenarios | 0 | 0 | 10,482 |
| Direct invocation of a closure parameter | 0 | 1,328 | 1,747 |
| Parameter replaced by a private callback | 0 | 0 | 1,747 |

The two original isolated scenarios now surface **2,656 of 3,494 helpers
(76.0%)**, up 74. Each found 424 in BookStack, 708 in Laravel and 196 in
Composer. Of the 419 remaining misses per scenario, 235 reported dynamic
dispatch, 181 trait use, two ambiguous declarations and one reflection.

The new pair uses the same parameter and invocation in both cases. In the
second case, the caller first builds a method pair in two steps, assigning
`[$this]` to the parameter and appending a computed private method name.
This avoids giving the analyser a complete literal pair or method name.
All 1,747 replacements remained uncertain. Across seven connected scenarios,
**0 of 12,229** helpers appeared on the review list. These results describe
the controlled changes only. A closure can still wrap code from outside
the scan, and the report makes no claim about which code it executes.

### Computed method names

A dynamic call can still rule out some names. For instance, Laravel
builds method names with a fixed beginning and ending in
[`DbCommand`](https://github.com/laravel/framework/blob/bd8aeb64d3f9fa4b11690d702bdf289f5f32ae97/src/Illuminate/Database/Console/DbCommand.php#L111-L116).
The [review](../docs/symbols.md#private-method-review) checks whether a
private name could match both parts.

| Scenario | Candidates before | Candidates after | Total helpers |
| --- | ---: | ---: | ---: |
| No calls | 1,328 | 1,336 | 1,747 |
| Self-call only | 1,328 | 1,336 | 1,747 |
| Seven previous connected scenarios | 0 | 0 | 12,229 |
| Concatenation with a fixed prefix | 0 | 0 | 1,747 |
| Interpolation with a fixed suffix | 0 | 0 | 1,747 |

The two original isolated scenarios surfaced **2,672 of 3,494 helpers
(76.5%)**, up 16. Each found 424 in BookStack, 715 in Laravel and 197 in
Composer. Of the 411 misses per scenario, 227 reported dynamic dispatch,
181 trait use, two ambiguous declarations and one reflection.

Both new controls build the helper name at the call site. One uses
an uppercase prefix and the other interpolates the beginning of the name.
All 3,494 remained uncertain. Across the nine connected scenarios,
**0 of 15,723** helpers appeared on the review list. Repeated changes
in the same classes test specific behaviours. The [historical review](private-history.md)
tests the same rules against independently labelled upstream changes.

### Listing methods through reflection

A script can [list methods](https://www.php.net/manual/en/reflectionclass.getmethods.php)
and invoke one without spelling out its name. In PHP 8.1 and later,
[private methods can be invoked through reflection](https://www.php.net/manual/en/reflectionmethod.setaccessible.php)
without a separate step to change access.

The `getMethods` scenario lists private methods on the current class,
compares each name with the probe name built from two strings and invokes
the match. The paired `publicMethods` scenario lists only public methods
and leaves the private helper unused.

| Scenario | Candidates before | Candidates after | Total helpers |
| --- | ---: | ---: | ---: |
| Private method selected from the list | 1,336 | 0 | 1,747 |
| Public methods only | 1,336 | 1,336 | 1,747 |

All private probes in the first scenario are now uncertain. A list can
also be used for inspection alone. In that case this precaution can hide
a genuinely unused method. Across the ten connected scenarios, **0 of
17,470** probes surfaced. These are repeated edits to the same classes.

### Local closure calls

The `localClosure` scenario assigns a local arrow function and calls it.
The private helper has no callers. In `localRebound`, the same variable
is replaced with a method pair before the call. The method name is built
from two strings so the scan cannot rely on a matching literal.

| Scenario | Candidates before | Candidates after | Total helpers |
| --- | ---: | ---: | ---: |
| No calls | 1,336 | 1,344 | 1,747 |
| Direct call to a local closure | 0 | 1,344 | 1,747 |
| Local closure replaced by a private callback | 0 | 0 | 1,747 |

The first row measures the change in the original classes. The second
deliberately adds the same closure pattern to every class. Across the
eleven connected scenarios, **0 of 19,217** probes surfaced. These
controlled changes do not estimate how often real methods go unused.

## Stored reflectors

The same reflection lookup can appear inline or on the next line.
Save this example as `report.php` in an empty directory and run
`briarpatch review` there.

```php
<?php
final class Report {
    private function entry() { $this->detail(); }
    private function detail() {}
}
$reader = new ReflectionClass(Report::class);
$reader->getMethod('entry')->invoke(new Report());
```

At `5600899`, the review listed both methods. Briarpatch now records
the lookup at line 7, column 1. It marks `entry` uncertain and follows
the call to `detail`. Removing the last line brings both methods back
onto the review list.

We also ran the same controlled change in each of 1,747 classes across
BookStack, Laravel and Composer. The public caller constructs a reflector,
then looks up a computed name and invokes the private helper. The paired
control asks only for public methods.

| Private helpers listed for review | `5600899` | After tracing adjacent lookups |
| --- | ---: | ---: |
| Invoked through a stored reflector | 1,355 | 0 |
| Only public methods inspected | 1,355 | 1,355 |
| No calls | 1,355 | 1,355 |

These counts measure one planted pattern. They cannot tell us how often
it occurs in applications.

## Inline closure calls

Replace the last two lines of the [stored reflector example](#stored-reflectors)
with `(function () { $this->entry(); })->call(new Report());`. At
`cd4a579`, both methods appeared on the review list. Briarpatch now
records a possible use of `entry` on `Report` and follows its call to
`detail`. The method call inside the closure stays dynamic.

In the same 1,747 classes, we also added a function in a separate file
for each class. It takes an object of that class by type declaration and
uses an inline arrow function with [`Closure::call`](https://www.php.net/manual/en/closure.call.php).
One version names the private helper. The control names the public entry
method instead. Neither version runs the PHP.

| Private helpers listed for review | `cd4a579` | After tracing inline closure calls |
| --- | ---: | ---: |
| Closure calls the helper | 1,355 | 0 |
| Closure calls only the public entry | 1,355 | 1,355 |

These are separate runs on the same classes as the reflection experiment.
The two counts of 1,355 overlap.

## Stored closure calls

Replace the inline call above with two statements.

```php
$run = function () { $this->entry(); };
$run->call(new Report());
```

At `6b537a2`, the review listed both `entry` and `detail`. Pairing the
assignment with the next statement keeps both off the list. We repeated
the [inline experiment](#inline-closure-calls) with the arrow function
stored in a variable. The same 1,747 classes appear in both experiments,
so the counts overlap.

| Private helpers listed for review | `6b537a2` | After tracing stored closure calls |
| --- | ---: | ---: |
| Stored closure calls the helper | 1,355 | 0 |
| Stored closure calls only the public entry | 1,355 | 1,355 |

## Enforcement decision

Keep every current dead-code category advisory. Even a private method on
a final class can have a caller the scan misses. In the [reflection example](#stored-reflectors),
insert `$reader->getName();` before the lookup. The assignment is no
longer adjacent and both methods return to the review list.

Briarpatch now follows consecutive local copies of a stored closure or
reflector. For example, replacing the second statement above with
`$copy = $run; $copy->call(new Report());` still protects both helpers.
Inserting another statement before the call can still hide the caller.

Named functions have a similar limit. The scan can follow a
[literal namespace suffix](file-paths.md#namespaced-callbacks-in-wp-cli),
but a suffix supplied at runtime can still hide a caller. A package can
also have callers outside its source tree.
Even a [missing file path](file-paths.md#called-and-dormant-helpers) can
mean the loader is unknown.

Before promoting a category to a failing check, define which callers
the scan can rule out, withhold findings whenever that evidence is
incomplete and test the rule against both live and unused examples.
Candidate counts alone cannot meet this standard.

## Reproduce

Follow the [calibration setup](calibration/README.md#reproduce) through
the archive downloads. Run from the repository root in the same shell.

```sh
cargo test --locked --test parse private_
cargo build --locked --release
python3 research/calibration/private_methods.py "$corpus"
export corpus
python3 - <<'PY'
from collections import Counter
import json, os, subprocess

for path in ("bookstack/app", "laravel/src", "composer/src"):
    source = os.path.join(os.environ["corpus"], path)
    cmd = ["target/release/briarpatch", "parse", source, "--symbols"]
    report = json.loads(subprocess.check_output(cmd))
    for site in report.get("callback_arguments", []):
        if site["form"] == "unpack":
            print(site["path"], site["line"], site["builtin"], site["kind"])
    reviews = [m["private_review"] for t in report["symbols"]
               for m in t.get("methods", []) if "private_review" in m]
    print(path, Counter(r.get("reachability", r["status"]) for r in reviews),
          sum("private_callers" in r for r in reviews), "with private callers")
PY
```

To compare release builds, run the same script with
`--binary /path/to/previous/briarpatch`. Use `625614a` for the original
seven scenarios before the reflection guard and `af61bb0` for the build
after that guard and before the trait change. Use `506e371` for the
comparison immediately before the closure change and `e5236b8` for the
build before computed method names. Use `a279c2d` for the build before
method enumeration and `67c0601` for the build before local closure calls.
Use `5600899` for the build before adjacent reflection lookups,
`cd4a579` before inline closure calls and `6b537a2` before stored closure
calls. Run each binary with the current script to include all cases.
The experiment needs Python 3.9 or later and runs outside CI.
