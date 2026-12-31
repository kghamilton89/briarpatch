# M11 · Private methods in historical releases

The original scan surfaced three of four historical removals in the complete
source trees. A [follow-up](#follow-up-after-tracing-private-callback-inputs)
surfaced the fourth. All 16 labelled methods with known callers had an entry
path. A separate set of three candidates needed a naming fix. **Review
the call sites before deciding what to remove.**

A [follow-up study](removals.md) checks both sides of seven changes
in six more projects.

## Independent labels

We chose projects outside the [initial calibration](private-methods.md)
and reviewed upstream changes and caller lines before running Briarpatch.
The [45 labels](calibration/private_labels.csv) were committed before
scoring. We used the analyser from `06a39c8` without changing the rules.

- `removed` records a declaration the maintainers removed as unused. We
  checked for other callers in the pinned source. A self-call alone does
  not provide an entry path.
- `called` records a concrete caller on a path from a public or protected
  method. The evidence line gives one call in the same file. A path can
  pass through other private methods.
- `renamed` records a broken link repaired upstream. As with removals,
  the evidence line points to the declaration.

The sample includes all eligible private methods in the selected classes.
The adjacent controls include a same-named method in another class, a
recursive helper with a public caller and a previously restored method.
Only the labelled methods enter the counts. We deliberately selected
historical changes. These numbers cannot predict accuracy across projects
or establish which methods execute at runtime.

## Results

A candidate has `no_reference_found` or `no_entry_path`. We count
`uncertain` as a miss for a removal. For called methods we report entry
paths separately from false alarms.

| Source tree | PHP files parsed | Removals surfaced | Called with entry path | Called flagged | Renames surfaced |
| --- | ---: | ---: | ---: | ---: | ---: |
| Doctrine DBAL | 306 | 2/3 | 12/12 | 0 | — |
| Twig | 198 | 1/1 | 1/1 | 0 | — |
| phpMyAdmin before the fix | 465 | — | — | — | 3/3 |
| phpMyAdmin after the fix | 465 | — | 3/3 | 0 | — |
| **Complete trees** | **1,434** | **3/4** | **16/16** | **0** | **3/3** |

**Doctrine DBAL.** The [removal](https://github.com/doctrine/dbal/commit/c62a3e6182f0f2fc8c2f6b8106e12a5521524af0)
covered two implementations of `getTableWhereClause` and one
`generateIdentifierName`. Both SQL Server platform helpers surfaced.
The [schema manager](https://github.com/doctrine/dbal/blob/0e8256ea457f7100cccd2eb53b91c13552b332e4/src/Schema/SQLServerSchemaManager.php#L337)
kept its own called implementation of `getTableWhereClause`.

The PostgreSQL version remained uncertain because
[`convertSingleBooleanValue`](https://github.com/doctrine/dbal/blob/0e8256ea457f7100cccd2eb53b91c13552b332e4/src/Platforms/PostgreSQLPlatform.php#L441-L463)
invokes a general `callable`. In a separate temporary copy, changing only
that parameter type to `\Closure` made the missed method surface.
The original analysis could not follow the callback through another
private method.

**Twig.** The [removed helper](https://github.com/twigphp/Twig/commit/28dc912c0e2b3dfec22ee0d92c334fee21599873)
`ModuleNode::hasNodeOutputNodes` called itself and had no entry path.
The recursive `Parser::filterBodyNodes` had a
[public caller](https://github.com/twigphp/Twig/blob/bf6b7ae53dbb5253f0b965cd0f9b54110150bd8a/src/Parser.php#L85).

**phpMyAdmin.** The three declarations in `Response` had leading
underscores. Their callers used names without those underscores.
Briarpatch reported the three declarations as unreferenced. After the
[upstream rename](https://github.com/phpmyadmin/phpmyadmin/commit/195c11d928ae2066a769ba0f718dede7121f80fa)
all three had entry paths. The review alone could not diagnose the typo.

### Incomplete PHPUnit snapshot

The full PHPUnit `src` scan parsed 279 of 281 files. The pinned revision
uses [`Match` as an interface name](https://github.com/sebastianbergmann/phpunit/blob/d82113b58e7e585ebf7dd6f90676be861ad2bd7c/src/Framework/MockObject/Builder/Match.php#L15).
The PHP 8.5 parser rejected that declaration and its use in
`ParametersMatch.php`. The command exited with code 2 and emitted no
private reviews. **All 22 PHPUnit labels are unscored in the full scan.**

After observing this failure we scanned two intact directories separately.
These narrower scopes can miss cross-directory references and stay out
of the totals above.

| PHPUnit subtree | PHP files parsed | Removals surfaced | Called with entry path | Called flagged |
| --- | ---: | ---: | ---: | ---: |
| `src/Util/Annotation` | 2 | 1/1 | 5/5 | 0 |
| `src/Runner` | 30 | — | 16/16 | 0 |

The first scan surfaced [`DocBlock::parseAnnotationContent`](https://github.com/sebastianbergmann/phpunit/commit/94d2910fcb342fe6c8ad7863d6f76bd6c4534384).
The second preserved [`PhptTestCase::cleanupForCoverage`](https://github.com/sebastianbergmann/phpunit/blob/d82113b58e7e585ebf7dd6f90676be861ad2bd7c/src/Runner/PhptTestCase.php#L176),
a useful control because PHPUnit had previously
[reverted its removal](https://github.com/sebastianbergmann/phpunit/commit/763d23786d9827ea55fcaeea90182768454a7f75).

## Follow-up after tracing private callback inputs

At `77f02ae`, the PostgreSQL helper still appeared as uncertain. Both
[callers of `doConvertBooleans`](https://github.com/doctrine/dbal/blob/0e8256ea457f7100cccd2eb53b91c13552b332e4/src/Platforms/PostgreSQLPlatform.php#L482-L531)
supply inline closures. That private method passes the same callback
unchanged to `convertSingleBooleanValue`. Following that one step let
Briarpatch surface `getTableWhereClause` in the original source. Adding
one caller with an unknown callback in a temporary copy restored the
`dynamic_dispatch` precaution.

Replaying the complete trees surfaced **4/4 removals**. All 16 called
methods retained their entry paths and all three renames remained
candidates. The incomplete PHPUnit tree stays excluded. The original
miss guided this change, so this replay measures a specific correction
on the same labels. The table above preserves the independent result.

## Reproduce

Run from the repository root with Python 3.9 or later on macOS or Linux.
Download the pinned public snapshots into a fresh ignored directory.
The [scorer](calibration/private_history.py) works offline, verifies PHP
paths and contents, checks the evidence lines and runs no PHP.
No upstream source is redistributed. Keep this experiment outside CI.

```sh
set -eu
cargo build --locked --release
corpus=$(mktemp -d target/independent.XXXXXX)
fetch() {
  mkdir "$corpus/$1"
  curl -fsSL "https://codeload.github.com/$2/tar.gz/$3" -o "$corpus/$1.tar.gz"
  tar -xzf "$corpus/$1.tar.gz" -C "$corpus/$1" --strip-components=1
}
fetch dbal doctrine/dbal 0e8256ea457f7100cccd2eb53b91c13552b332e4
fetch twig twigphp/Twig bf6b7ae53dbb5253f0b965cd0f9b54110150bd8a
fetch phpunit sebastianbergmann/phpunit d82113b58e7e585ebf7dd6f90676be861ad2bd7c
fetch admin phpmyadmin/phpmyadmin ca3c5e17b041690d585794d4595f2e7250cdd589
fetch fixed phpmyadmin/phpmyadmin 195c11d928ae2066a769ba0f718dede7121f80fa
python3 research/calibration/private_history.py "$corpus"
```
