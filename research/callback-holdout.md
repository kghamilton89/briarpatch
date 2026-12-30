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
methods. None of the 12 labelled methods appeared on either list. We
haven't established whether those seven other candidates are unused.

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
