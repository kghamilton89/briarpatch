# Private methods before and after a broken link

## Plan recorded before scoring

Freeze the analyser at `3f6a48f`. Use the default branches of
[eight projects](calibration/linked.txt) outside the previous studies,
pinned by revision. Select regular PHP files with the
[same exclusions and root Composer metadata](removals.md#reproduce)
as the removal study. Never run the projects.

The [64 source labels](calibration/linked.csv) each identify one private
method and a line showing its use. We selected them by reading source,
independently of the analyser. The sample deliberately includes callbacks.

- **40 direct calls.** Take five per project. Look for an explicit private
  declaration and one other spelling of the name in the file, a direct
  call from a public or protected method. Order eligible examples by the
  SHA-256 of `path#method`, taking each method name once per project.
- **24 callback cases.** Hand-pick five first-class callables, nine
  callback arrays passed directly to builtins, nine stored or conditional
  callbacks and one method with both direct and callback uses. Include
  repeated names in different classes and a case difference between
  declaration and reference.

Scan each tree twice. In a temporary copy, give each labelled declaration
a fresh name, leaving the original callers untouched. Make all changes
for a project together. Check the same file, line and enclosing class
in both scans. Keep incomplete scans out of the scores and report them.

| Input | Expected result | Count separately |
| --- | --- | --- |
| Original declaration | A visible use should keep it off the review list. | Recognised entry paths, uncertain uses and false alarms |
| Renamed declaration | The old reference should no longer protect it. | Candidates, uncertainty and any surviving entry path |

Review any other changes to the candidate lists. The renames simulate
broken links. Keep their results separate from [actual upstream
removals](removals.md). An uncertain result can be appropriate when a
method name is computed at runtime.

## Results

Briarpatch flagged **none of the 64 original methods**. It traced an
entry path to 55 and withheld nine because it saw a possible name.
After the renames it flagged **37 of 64**. No renamed method retained an
entry path. The remaining 27 stayed uncertain, 25 due to dynamic dispatch
and two due to traits.

| Source selection | Files | Labels | Original entry paths | Renames flagged | Other helpers flagged after renames |
| --- | ---: | ---: | ---: | ---: | ---: |
| PhpSpreadsheet | 552 | 17 | 15 | 11 | 13 |
| Dompdf | 79 | 6 | 6 | 1 | 1 |
| CommonMark | 312 | 6 | 6 | 6 | 1 |
| PHP_CodeSniffer | 264 | 5 | 5 | 5 | 3 |
| PHPMailer | 7 | 5 | 5 | 2 | 2 |
| mPDF | 243 | 5 | 5 | 4 | 5 |
| WP-CLI | 99 | 6 | 6 | 2 | 1 |
| PHP CS Fixer | 684 | 14 | 7 | 6 | 1 |
| **Total** | **2,240** | **64** | **55** | **37** | **27** |

All eight source selections parsed completely. The original trees had
no private method candidates, so this study cannot estimate precision
on a natural review list. The labels favour visible calls and include
related examples from the same classes. The renames test sensitivity to
one kind of change. They cannot establish an overall detection rate.

### Which links did Briarpatch miss?

| Use | Original entry paths | Renames flagged |
| --- | ---: | ---: |
| Direct call | 40/40 | 25/40 |
| First-class callable | 5/5 | 4/5 |
| Callback array passed directly to a builtin | 9/9 | 8/9 |
| Stored or conditional callback | 0/9 | 0/9 |
| Both direct and callback uses | 1/1 | 0/1 |

The clearest case is a [choice between two callbacks](https://github.com/PHP-CS-Fixer/PHP-CS-Fixer/blob/5c1575b1c3f6bab713c1a47dbae72e80b91782be/src/Fixer/PhpUnit/PhpUnitConstructFixer.php#L120-L125).
Both branches name a specific method on `$this`. The original scan
counted the entire expression as dynamic. In a separate check, replacing the choice
with either branch alone gave that method an entry path and surfaced the
other for review. The other seven indirect examples store callbacks
in variables or maps.

### What else changed?

We repeated each rename individually. All 64 labelled results matched
the combined runs. The 27 additional candidates were downstream helpers
whose private caller chains led back to a renamed method. They are
excluded from the 37 hits.

Two helpers surfaced only when both their callers were disconnected.
[One handles empty tags](https://github.com/PHPCSStandards/PHP_CodeSniffer/blob/bb83abc76a350a1c6c9d518b16f30d6ac51545a4/src/Standards/Squiz/Sniffs/PHP/EmbeddedPhpSniff.php#L442)
in both inline and multiline PHP. The other [prepares namespaces](https://github.com/PHP-CS-Fixer/PHP-CS-Fixer/blob/5c1575b1c3f6bab713c1a47dbae72e80b91782be/src/Fixer/Import/OrderedImportsFixer.php#L347-L383)
for two sort orders. In each case one surviving caller was enough to
keep the helper off the list.

## Follow-up after tracing conditional callbacks

On the same 64 labels the scan now traces **57 entry paths**, up from
55. All 64 original methods stayed off the review list. Renaming the
declarations surfaced **39 of 64**, up from 37. The two gains were
`fixAssertPositive` and `fixAssertNegative`. The seven stored callbacks
remain uncertain.

The individual and combined runs still agreed on every label. The combined
runs surfaced one more downstream helper, `fixAssert`, because both
branches call it. Disconnecting either branch alone left it reachable.

## Follow-up after tracing local callbacks

The same scan traced **59 of 64** original methods and flagged none.
After the renames it flagged **40 of 64**. Individual and combined runs
agreed on all labels. Five callbacks stored in a lookup table still
lack an entry path.

Both new paths came from PhpSpreadsheet. The scan traced `replaceR1C1`
through two uses of `$pregCallback` and `columnDimensionCompare` through
`uasort`. After the renames only the first surfaced. In the second class,
[`getBreaks` reuses a variable for two different callbacks](https://github.com/PHPOffice/PhpSpreadsheet/blob/fd6fd8d7d191784006caa454d02573b7bc15a9e6/src/PhpSpreadsheet/Worksheet/Worksheet.php#L1827-L1835).
That reassignment keeps those calls dynamic and protects the class's
private methods. Giving the second assignment and its use a separate
variable in a temporary copy surfaced the renamed method. The reported
score excludes that extra change.

## Follow-up after tracing callback tables

The scan now traces possible entry paths to **64 of 64** original methods.
None appeared on the review list. All five additional paths came from
[one class in PHP CS Fixer](https://github.com/PHP-CS-Fixer/PHP-CS-Fixer/blob/5c1575b1c3f6bab713c1a47dbae72e80b91782be/src/Fixer/Whitespace/NoExtraBlankLinesFixer.php#L276-L370).
It builds two lookup tables during configuration and selects a callback
by token ID or content in a different method. The scan found eight links
across the two calls. Some methods appear in both tables.

The rename result stayed at **40 of 64**. Both calls still accept a
runtime key. The report retains that uncertainty for methods without
a known path. Individual and combined runs agreed on every label.
These five examples share a single implementation, so they give limited
evidence about how other projects use callback tables.

## Follow-up after tracing reused callback variables

Renaming the declarations now surfaced **42 of 64**, up from 40.
All 64 original methods retained entry paths and stayed off the review
list. Individual and combined runs agreed on every label. Dynamic
dispatch still left 20 renames uncertain and trait use left two.

Both gains came from the same class. In PhpSpreadsheet's `getBreaks`,
the two calls to `uksort` now point to `compareRowBreaks` and
`compareColumnBreaks` respectively. This rules out those calls as
possible uses of the renamed `columnDimensionCompare` and `comparePriority`.
The private review lists stayed unchanged on the eight original projects
and the [ten additional projects](callback-holdout.md).

## Follow-up after tracing captured closures

The scan now surfaces **43 of 64** renamed declarations. All 64 originals
retained entry paths. Individual and combined runs agreed on every label.
The full symbol reports on all 18 unmodified projects stayed unchanged.

In [OrderedTraitsFixer](https://github.com/PHP-CS-Fixer/PHP-CS-Fixer/blob/5c1575b1c3f6bab713c1a47dbae72e80b91782be/src/Fixer/ClassNotation/OrderedTraitsFixer.php#L186-L210),
an arrow calls the local `$toTraitName` closure four times. Once those
calls could be ruled out as possible private method calls, the renamed
`sortUseStatements` surfaced. Its two helpers, `sortMultipleTraitsInStatement`
and `sort`, also lost their paths from an entry point. Neither counts as
a separate label.

The [validation replay](calibration/validation.py) on 13 projects
surfaced 994 of 1,172 planted unused methods, up from 993. The extra
case came from [Composer's FileDownloader](https://github.com/composer/composer/blob/3e38919bc9a2c3c026f2151b5e56d04084ce8f0b/src/Composer/Downloader/FileDownloader.php#L128-L168).
That example uses an explicit `use ($output, $cacheKeyGenerator, ...)`
to capture a closure by value. All 3,516 active controls stayed clear.

## Follow-up after tracing closure factories

The scan surfaced **44 of 64** renamed declarations. Individual and
combined runs agreed. All 64 originals retained entry paths. Of the 20
remaining uncertain renames, 18 involve dynamic dispatch and two involve
traits.

In WP-CLI, [`restart`](https://github.com/wp-cli/wp-cli/blob/bd726eb36f91c108c2bf205504713d497ce5fb06/php/WP_CLI/OpcacheRestarter.php#L128-L160)
calls `write_tmp_ini` and later invokes `$restore_signals` in two places.
[Every return from `handle_signals`](https://github.com/wp-cli/wp-cli/blob/bd726eb36f91c108c2bf205504713d497ce5fb06/php/WP_CLI/OpcacheRestarter.php#L301-L359)
supplies a closure. Neither invocation can call the renamed helper by
name. The original `write_tmp_ini` still has a direct caller.

## Follow-up after checking private callback table writes

The same 64 original methods retained entry paths. The scan surfaced
**49 of 64** renamed declarations, up from 44 at `4615eb9`. Individual
and combined runs agreed on every label. Of the 15 remaining uncertain
renames, 13 involved dynamic dispatch and two involved traits.

All five gains came from the [two tables in one class](#follow-up-after-tracing-callback-tables)
already examined in this study. One stores literal pairs directly.
The other copies the second column of a local array. The runtime keys
still vary, but neither table has a visible source of other callbacks.
The helper `containsLinebreak` also lost its entry path when its caller
was renamed. It is outside the 64 labels and does not count as a hit.

These examples exercise one implementation. The gain on this replay
does not estimate detection rates across PHP projects.

## Follow-up after checking paths to dynamic callbacks

The scan surfaced **51 of 64** renamed declarations, up from 49 at
`daf4e14`. All 64 originals retained entry paths. Individual and combined
renames agreed on every label. Dynamic dispatch still accounts for 11
uncertain results and traits for two.

Both gains came from simulated changes in WP-CLI. In the first case,
[`load_composer_autoloader`](https://github.com/wp-cli/wp-cli/blob/bd726eb36f91c108c2bf205504713d497ce5fb06/php/WP_CLI/Bootstrap/IncludeFallbackAutoloader.php#L223-L316)
invokes a variable inside its own body. In the second,
[`select_update_offer`](https://github.com/wp-cli/wp-cli/blob/bd726eb36f91c108c2bf205504713d497ce5fb06/php/commands/src/CLI_Command.php#L1147-L1203)
calls a private helper that invokes a callback. After each rename the
old caller can no longer reach the callback. The helper `array_find`
still has a reference but loses its entry path. It falls outside the
64 labels and contributes nothing to the score.

## Follow-up at the original call sites

The declaration review still surfaced **51 of 64** simulated renames.
The new [reference review](../docs/symbols.md#missing-self-references)
pointed to the original `self::` call or first-class callable in **11**
cases. Five overlapped with the declaration review. The other six brought
the combined result to **57 of 64**. No missing `self::` references appeared
in the eight original trees. Single and combined renames agreed on every
label.

For example, after renaming `replaceUnexpected` in PhpSpreadsheet, the
[callback still uses the old name](https://github.com/PHPOffice/PhpSpreadsheet/blob/fd6fd8d7d191784006caa454d02573b7bc15a9e6/src/PhpSpreadsheet/Writer/Html.php#L1315).
A configurable callback elsewhere in the class keeps the new declaration
uncertain. The old name can still be checked at the point of use.

The scorer requires the recorded file, evidence line, class and original
method name. Each label counts once even if both signals match. We used
the misses to design this check. These figures describe a replay of
known examples and cannot estimate accuracy on a new project.

## Follow-up at instance call sites

At `9f6937d` the combined result was 57/64. Adding [instance reference
review](../docs/symbols.md#missing-instance-references) brought it to
**62/64** on the same labels. The 51 declaration findings and 38 matching
reference locations overlapped on 27 labels. The five additional matches
came from Dompdf and PHPMailer. Individual and combined runs agreed.
No missing references appeared in the original eight trees.

Two labels remain outside the count.

- Dompdf's `parse_var` has a [direct call and a callback](https://github.com/dompdf/dompdf/blob/6a326d263af203d474f081520cc34eff108f2d87/src/Css/Style.php#L1650-L1660).
  The review reports line 1650. The label requires the array callback
  on line 1660, so that warning earns no credit.
- The [mPDF call](https://github.com/mpdf/mpdf/blob/239c2a9c8f4edcaa767fff5c45075f6b02c633f7/src/Mpdf.php#L1068)
  has an unresolved trait dependency. Its class also imports
  [magic handlers](https://github.com/mpdf/mpdf/blob/239c2a9c8f4edcaa767fff5c45075f6b02c633f7/src/Strict.php#L12-L22).

We investigated the original misses before making this change. These
counts measure the replay and do not predict performance on new projects.

## Follow-up on literal callback arrays

Reporting [literal callback arrays](../docs/symbols.md#literal-callback-arrays)
raised the replay from 62/64 to **63/64**. The report now points to
the selected Dompdf callback on line 1660. Exact matches rose from 38
to 46, including seven cases already flagged at their declarations.
The declaration count stayed at 51. The eight original review reports
were unchanged. The mPDF case remains uncertain.

## Reproduce

From the repository root with the pinned commit in local history, use
the project Rust toolchain and Python 3.12. Download the archives once.
The [scorer](calibration/linked.py) verifies the input hashes, checks the
source lines and works offline in temporary directories. It runs the
original and combined scans plus one scan per individual rename.

```sh
set -eu
mkdir -p target
study=$(mktemp -d target/linked.XXXXXX)
mkdir "$study/source"
git archive 3f6a48f34dc7c91f0c2c8cbda9450ea7f9e2ceca | tar -x -C "$study/source"
cargo build --locked --release --manifest-path "$study/source/Cargo.toml" --target-dir "$study/build"
while read -r sample repo revision source digest; do
  curl -fsSL --retry 2 "https://codeload.github.com/$repo/tar.gz/$revision" \
    -o "$study/$revision.tar.gz"
done < research/calibration/linked.txt
python3.12 -B research/calibration/linked.py "$study" --binary "$study/build/release/briarpatch"
```

Use `1a32d1a` for conditional callbacks, `68b1f27` for local callbacks
and `c513a80` for callback tables. Use `482454b` for reused callback
variables, `bb7ee95` for captured closures, `fe14dab` for closure
factories, `daf4e14` for private table writes and `1dc219c` for paths to
dynamic callbacks. In each checkout build with
`cargo build --locked --release` and repeat
`python3.12 -B research/calibration/linked.py "$study"` using the same archives.

To include the original call sites, build the current revision and run
`python3.12 -B research/calibration/linked.py "$study" --review`.
