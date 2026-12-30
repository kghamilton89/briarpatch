# Checking callback detection on fresh PHP projects

## Plan recorded before scoring

Compare `c28cc9c` with `ad2e18b` on [ten projects](calibration/holdout.txt)
outside the [previous rename study](linked.md). Keep the same
[source selection and hash checks](removals.md#reproduce). Parse PHP as
data. Exclude incomplete pairs from scores and report them separately.

### Unchanged source

Check every change in reported callback arguments and private method
candidates across the ten selections. Count projects with no relevant
change separately. An unchanged result says little about a rule if the
project never uses the pattern.

We [labelled 12 private methods](calibration/holdout.csv) by reading
source before running either build. We looked for a quoted private method
name following a receiver on the same line in the declaration file.
Four projects supplied examples. This search misses other spellings,
multiline arrays and first-class callable syntax.

All 12 have a use and should stay off the review list. Record how often
the scan explains a path to the method and how often it stays uncertain.
Eight methods appear in callbacks passed to builtins, including two with
other direct calls and one static method. One more callback is stored in
a property and three start in a class constant. Check these last four
separately because the calls go through application code.

### Controlled changes

Use the five instance methods with no separate direct call. Change all
seven labelled arguments in temporary copies, keeping each declaration
and use on its original line. Score each variation independently.

| Variation | Expected evidence |
| --- | --- |
| Conditional choice between the array and a closure | The method remains a possible target. |
| Local variable holding the array | The same method is linked at the builtin call. |
| Local lookup table read through a variable key | Report the method and retain the dynamic lookup. |
| Same table read as data, with a closure passed to the builtin | No callback link or entry path to that method. Uncertainty is acceptable. |

Count links at the argument sites and paths at the declarations separately.
These variations test how the rules work in different surroundings.
They cannot tell us how often the patterns occur naturally.

## Results

Both builds parsed **9,233 files**. They flagged the same seven private
methods. None of the 12 labelled methods appeared on either list.
A [separate review](#reviewing-the-seven-candidates) found a test
caller for one of the seven candidates.

| Project | PHP files | Labelled methods | Private candidates in both builds |
| --- | ---: | ---: | ---: |
| Latte | 187 | 0 | 0 |
| Smarty | 166 | 0 | 0 |
| PHPWord | 346 | 0 | 0 |
| Roundcube | 181 | 1 | 0 |
| Matomo | 766 | 4 | 1 |
| MediaWiki | 3,118 | 4 | 4 |
| Nextcloud | 2,236 | 3 | 2 |
| Psalm | 1,592 | 0 | 0 |
| Drush | 99 | 0 | 0 |
| phpseclib | 542 | 0 | 0 |

Both builds traced all eight methods passed to builtins. The other four
stayed uncertain. [Matomo stores a fallback in a property](https://github.com/matomo-org/matomo/blob/d9520763eb1431ce9c62cf65edefba97747db925/core/Http/EgressHostValidator.php#L62-L116)
and calls it directly. [MediaWiki loads a table from a constant](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/includes/Parser/ParserOptions.php#L1337)
and [invokes the selected value](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/includes/Parser/ParserOptions.php#L215-L218)
without passing it to a builtin.

Of 376 callback records, just one changed. Briarpatch now follows a
[local variable passed to array_reduce](https://github.com/matomo-org/matomo/blob/d9520763eb1431ce9c62cf65edefba97747db925/core/Settings/Interfaces/Traits/PolicyComparisonTrait.php#L304-L318)
to the name `compareValuesHandleNull`. The trait leaves the class scope
unknown. Nine projects had no callback changes. The unchanged sources
give us no new example of the table rule recovering a link.

### Controlled results

The frozen CSV contains five eligible methods at seven sites across
three projects. The initial plan miscounted these as six and eight.
The labels and selection criteria stayed unchanged.

| Input | Earlier links / 7 | Current links / 7 | Current methods with paths / 5 |
| --- | ---: | ---: | ---: |
| Original arguments | 7 | 7 | 5 |
| Conditional | 0 | 7 | 5 |
| Local variable | 0 | 3 | 3 |
| Table | 0 | 7 | 5 |
| Data only | 0 | 0 | 0 |

All seven table links kept the dynamic lookup at the same argument
and pointed back to the stored pair. All five data-only methods stayed
uncertain. The changes exercise source analysis only. The generated
closures needn't reproduce the application's behaviour.

All four missed local links had assignments inside a branch or loop.
At `ad2e18b` the local rule only followed assignments at the top level
of a method. One Nextcloud method still had a path through a second use.

## Follow-up after tracing assignments inside blocks

The [local rule](../docs/symbols.md#string-and-array-callbacks) now links
**seven of seven** controlled local calls, up from three. Two calls in
Roundcube and one in Matomo gained links inside branches. Nextcloud
gained one in a loop. The five methods now all have paths, up from three.
Data-only controls still produced zero links.

Replaying the unchanged trees gave identical callback records and private
candidate lists. These results establish coverage of the controlled cases
only. They give no estimate of the frequency of this pattern. The
[earlier rename study](linked.md) still traced all 64 original methods
and flagged 40 after renaming.

## Reviewing the seven candidates

At `706e149`, six candidates look unused and **one has a test caller**.
We reran the ten pinned selections, searched the three full archives
with candidates for each method name, and checked which class each
reference could reach. We read the source without running the projects.
This retrospective review is separate from the 12 labels chosen before
scoring. Seven cases cannot establish a general accuracy rate.

### Four methods lost their callers

We scanned each declaring file alone at the linked change and its first
parent. In all four pairs, the method went from `entry_path` to
`no_reference_found`. The pinned trees still report the latter.

| Method in the pinned source | What changed upstream |
| --- | --- |
| Matomo [`Mysqli::prepare`](https://github.com/matomo-org/matomo/blob/d9520763eb1431ce9c62cf65edefba97747db925/core/Tracker/Db/Mysqli.php#L390-L401) | A [tracker change](https://github.com/matomo-org/matomo/commit/61317356e1eeeeac8361c97cb7dab778d9688c00) removed all three calls. The tracker now uses `prepareAndExecute`. Other adapters have their own `prepare` methods. |
| MediaWiki [`ComposerLaunchParallel::isDatabaseRun`](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/includes/Composer/ComposerLaunchParallel.php#L84-L91) | A [test grouping change](https://github.com/wikimedia/mediawiki/commit/369fec583f91e67cd78a96f32c8b737ccd215057) removed the constructor call. Other code still calls `isDatabaseRunForGroups` directly. |
| MediaWiki [`PhpUnitXml::getSplitGroupSuite`](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/includes/Composer/PhpUnitSplitter/PhpUnitXml.php#L60-L68) | [Removing a test suite workaround](https://github.com/wikimedia/mediawiki/commit/045d21efb38d7289675d38dafb0edf4dc30ed79c) removed the lookup of split group zero. |
| Nextcloud [`DIContainer::getUserId`](https://github.com/nextcloud/server/blob/0c9580f25902e7648c6cdeef5ff65211c96401c4/lib/private/AppFramework/DependencyInjection/DIContainer.php#L271-L273) | [Removing the old server container interface](https://github.com/nextcloud/server/commit/99586dab0d0435c376880061adbf87673b810414) removed the call in `isAdminUser`. The `userId` service reads the session directly. |

### Two methods with weaker evidence

- MediaWiki [made `MemcachedClient::_close_sock` private](https://github.com/wikimedia/mediawiki/commit/28b7b5d0523e753f6fc37b5e2df5c372aaf0958b).
  Its declaration is the only matching name in the archive.
  [`disconnect_all`](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/includes/libs/ObjectCache/Utils/MemcachedClient.php#L402-L408)
  closes sockets directly.
- Nextcloud [introduced `OutgoingSignedRequest::signString`](https://github.com/nextcloud/server/commit/4b0662005582e7a502b0de8e5e7e52f1675f3809)
  without a call in the declaring file.
  [`sign` does the work inline](https://github.com/nextcloud/server/blob/0c9580f25902e7648c6cdeef5ff65211c96401c4/lib/private/Security/Signature/Model/OutgoingSignedRequest.php#L181-L224).
  The two calls in `S3Signature` reach that class's own method.

### One test caller hidden by a wrapper

Keep MediaWiki's [`TrivialLanguageConverter::reloadTables`](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/includes/Language/TrivialLanguageConverter.php#L186-L192).
Its empty body is intentional. The test runner asks the selected converter
to reset its state even when there is nothing to reset.

1. A [German parser test](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/tests/parser/parserTests.txt#L2348-L2353)
   selects `de`. The [factory](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/includes/Language/LanguageConverterFactory.php#L44-L97)
   has no German override, so it [uses the default converter](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/includes/Language/LanguageConverterFactory.php#L148-L176).
2. During [teardown](https://github.com/wikimedia/mediawiki/blob/cf34ef1432e38e977a8b46178b1fd5d8706873d4/tests/Common/Parser/ParserTestRunner.php#L2602-L2610)
   the runner wraps the converter and calls `$wrapper->reloadTables()`.
3. [The wrapper](https://github.com/wikimedia/testing-access-wrapper/blob/7b4ddeb6242c175156538221b451a3ec981b5be9/src/TestingAccessWrapper.php#L92-L102)
   forwards the method name through [reflection](https://github.com/wikimedia/testing-access-wrapper/blob/7b4ddeb6242c175156538221b451a3ec981b5be9/src/TestingAccessWrapper.php#L156-L159)
   to the wrapped object.

The original 3,118 files excluded the runner. Adding the runner and
wrapper brought the scan to 3,120 files. Briarpatch recorded the call on
line 2609 as `dynamic` and still listed the private method. The name
alone cannot identify the receiver. MediaWiki's `LanguageConverter`
also declares a private `reloadTables` with its own direct caller.

To reproduce the false alarm at `706e149`, build with
`cargo build --locked --release` and run this four-file example.
It reports one candidate at line 191. Use `--symbols` in place of
`--private-methods` to inspect the unresolved call.

```sh
set -eu
mkdir -p target
sample=$(mktemp -d target/wrapper.XXXXXX)
wiki=https://raw.githubusercontent.com/wikimedia/mediawiki/cf34ef1432e38e977a8b46178b1fd5d8706873d4
wrapper=https://raw.githubusercontent.com/wikimedia/testing-access-wrapper/7b4ddeb6242c175156538221b451a3ec981b5be9
for file in includes/Language/TrivialLanguageConverter.php \
            includes/Language/LanguageConverterFactory.php \
            tests/Common/Parser/ParserTestRunner.php
do
  curl -fsSL "$wiki/$file" -o "$sample/${file##*/}"
done
curl -fsSL "$wrapper/src/TestingAccessWrapper.php" -o "$sample/TestingAccessWrapper.php"
target/release/briarpatch parse "$sample" --private-methods
```

### Follow-up after adding wrapper locations

The same four files now give a [review lead](../docs/symbols.md#calls-through-wrappers)
at `ParserTestRunner.php:2609:15`. In the expanded 3,120-file scan this
was the only possible wrapper call. All four candidates remained visible.
The runner obtains the converter from a factory, so the call still has
a dynamic receiver. Confirming the target requires tracing the factory.

Across the original 9,233 files, the symbol reports matched `b9bede5`.
That sample excludes both the runner and the wrapper.

## Reproduce

Run from the repository root with Python 3.12 and the pinned Rust
toolchain. The [scorer](calibration/holdout.py) works offline after the
builds and downloads. It checks each input hash, restores the original
bytes between variations and stops on incomplete scans. Build 0 is the
earlier revision and build 1 is the current study revision.

```sh
set -eu
mkdir -p target
study=$(mktemp -d target/holdout.XXXXXX)
before=c28cc9c2db9527d1143cfc0b5cff67e462fc4c62
after=ad2e18ba1996373013ea5053ba6fd399a6504562
for ref in "$before" "$after"
do
  mkdir "$study/$ref"
  git archive "$ref" | tar -x -C "$study/$ref"
  cargo build --locked --release --manifest-path "$study/$ref/Cargo.toml" --target-dir "$study/$ref/build"
done
while read -r sample repo revision source digest; do
  curl -fsSL --retry 2 "https://codeload.github.com/$repo/tar.gz/$revision" \
    -o "$study/$revision.tar.gz"
done < research/calibration/holdout.txt
python3.12 -B research/calibration/holdout.py "$study" "$study/$before/build/release/briarpatch" "$study/$after/build/release/briarpatch"
```

To repeat the follow-up, build this checkout with `cargo build --locked --release`.
Keep the same archives and run
`python3.12 -B research/calibration/holdout.py "$study" "$study/$after/build/release/briarpatch" target/release/briarpatch`.
