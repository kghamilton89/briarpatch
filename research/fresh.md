# Fresh PHP reviews before beta.3

We compared [beta.2](https://github.com/kghamilton89/briarpatch/releases/tag/v0.9.0-beta.2)
with [cbb4741](https://github.com/kghamilton89/briarpatch/commit/cbb4741f2762368357765ce57e63ba4972d3ba48)
using ordinary `review`, without installed dependencies. **The main gain was
named static calls.** The new build found 24 more of those and one more
`self::` reference. Private method results stayed the same.

## What a developer sees on first use

We selected 14 [library and tool source trees](calibration/fresh.txt)
outside the previous studies. Both builds parsed 3,851 PHP files, skipped
two entries and produced identical text. A fifteenth archive,
[Laravel Pint](https://github.com/laravel/pint/tree/01ef65697165b50749f4b0c080716eddd940b4c9),
omitted its application source from the archive. We excluded it.

There were no missing method warnings or private method candidates.
The one named function was
[Deployer's indent](https://github.com/deployphp/deployer/blob/c08d1367d8f1688e5ee66ba5c3821a12743125f4/src/Documentation/DocGen.php#L357).
We found the declaration alone in the selected source. We cannot rule
out external callers. The quiet reports offer little evidence about how
often real warnings are correct.

## Controlled renames

We collected 150 distinct targets with known references. None of the
150 originals was flagged at the selected site or declaration. We renamed
one declaration at a time, leaving the caller unchanged. In one case,
[CorePlugin](https://github.com/sabre-io/dav/blob/ba7f020fd8314ec915e40533cc4a72f1e22dc73b/lib/DAV/CorePlugin.php#L59)
inherited [getPluginName](https://github.com/sabre-io/dav/blob/ba7f020fd8314ec915e40533cc4a72f1e22dc73b/lib/DAV/ServerPlugin.php#L63)
after the edit. Both builds correctly kept that control clear. For the
other 149 edits we counted two kinds of evidence separately.

| Evidence | beta.2 | cbb4741 |
| --- | ---: | ---: |
| Warning at a named static reference | 0/26 | 24/26 |
| Warning at a self reference | 36/40 | 37/40 |
| Warning at an instance reference on `$this` | 36/83 | 36/83 |
| **Any warning at the selected reference** | **72/149** | **97/149** |
| Renamed private declaration flagged for review | 46/76 | 46/76 |
| **Either signal, counting each edit once** | **87/149** | **112/149** |

No previously detected edit lost either signal. A declaration warning
can help someone find a mistake even when the broken call itself goes
unreported. A missing reference alone does not establish that the
renamed declaration can safely be deleted.

The 149 edits deliberately include uncertain cases. After the edit the
symbol lookup found no method in 116 cases and could not resolve a
relationship in 33. The new build warned at 94 and 3 of those sites
respectively. The latter three cross built-in PHP boundaries that the
review checks separately. A parent or trait outside the selection could
still supply a method. These are counts of edits surfaced, not estimates
of runtime failures or overall recall.

### Selection and matching

We used PHP's tokenizer to mask comments and strings without loading any
application. In files with a single named class we matched literal method
names with declarations using the class, namespace and simple imports.
We skipped anonymous classes and files declaring magic call handlers.
For each project, receiver form and visibility group (private or other),
we sorted candidates by the SHA-256 of their pipe-separated fields through
`column` in the [case list](calibration/fresh.csv). We kept at most two
distinct targets per group, or four for private instance calls. Projects
and forms have different sample sizes. This deliberately favours direct,
traceable references and includes first-class callable creation.

The replay checks that each original site resolves to the recorded
declaration. It adds `bpAudit` to the method name and checks the edited
lookup. A call hit must match the path, line, byte column, class and old
method. A declaration hit must match the path, line, class and new method.
Each edit is undone before the next one. We compare the restored reports
with the originals. The CSV records each build's two signals and the
edited lookup on cbb4741.

## What historical fixes exposed

We separately searched for public PHP commits describing undefined methods
in 2025 and 2026. We selected seven changes where we could identify the
affected code from the diff. We counted a fix once if a warning identified
an affected call before the change and cleared afterwards. This is a small
purposive sample. A hit can cover just part of a fix.

| Upstream change | Result |
| --- | --- |
| [Hamishop](https://github.com/calllmeangel75-rgb/hamishop-elementor-widgets/commit/2512b5e4c981e367fe7f8a9971adfdd94582c06f) | Only cbb4741 flagged `HSW_Composite::is_active` at `widgets/class-hsw-widget-blog-grid.php:238`. The warning cleared after the change. Both missed `$this->is_demo()` in the abstract blog base with an external ancestor. |
| [Dixlase Menus](https://github.com/Dixlase/plugin-dixlase-menus/commit/46a150c2919f5220e7f0b95742485707b98a3271) | Both missed calls to `all` through a promoted property and `getLabel` on a loop variable in `AdminMenuItemController`. |
| [Society Management System](https://github.com/Maulik-Dawda/society_management_system/commit/a708c601c2b10f7d4c79641508a896c179f68541) | Both missed `$userModel->getDb()` in `ApiController`. The fix added the method to the parent. |
| [InfoCalendar](https://github.com/janrobas/infocalendarphp/commit/d3d5921bc70ee20b5c0d0d7fc042a8ac3b690881) | Both missed `$mail->check()` on a factory result in `public_html/index.php`. |
| [MultiFlexi](https://github.com/VitexSoftware/multiflexi-common/commit/7e08c7b767760aab27d32d9d23879a56fd23e5c0) | Both missed the old interval and seconds helpers. The source selection lacks the dependency classes that would settle the lookup. |
| [MakerBundle](https://github.com/symfony/maker-bundle/commit/dd7818d7287cd81a5a4ec442f14185ba225b291b) | Excluded. The archive omits the affected `_docs_build/build.php`. |
| [TestLink](https://github.com/sebiboga/testlink-upgraded/commit/1c16bd7bfcb3cac18fcb8d4bea3743849f4aa442) | Excluded. Six third-party files failed to parse in each revision. Both reviews correctly withheld results. |

That is **0/5 fixes for beta.2 and 1/5 for cbb4741**, with no remaining
missing method warnings on the five repaired selections. Two Hamishop
private methods and three MultiFlexi helper functions appeared before and
after their respective fixes. They are unrelated leads. We found no
direct callers of the two private methods in the selection. The functions
are guarded helpers that external code can call. None was labelled safe
to delete.

## Follow-up on locally constructed objects

We reran both revisions of the five included projects against `f3aeaf0`
and a build with [local instance review](../docs/symbols.md#locally-constructed-objects).
All ten selections passed the digest check and both builds completed
every scan. The new build also flagged `User::getDb` in
`controllers/ApiController.php` at 111:34 and 419:29. Both warnings
cleared when the parent gained the method. The Hamishop result held
and neither build flagged a missing method on any repaired selection.

That raises coverage from **1/5 to 2/5 fixes** on the same sample.
The two calls count as one fix. We selected this change after inspecting
the misses, so the result measures recovery on known cases. Factory
results, loop variables and missing dependencies still limit coverage.

## Replay offline

Build both commits separately with `cargo build --locked --release`.
For each row of [fresh.txt](calibration/fresh.txt), save
`https://codeload.github.com/OWNER/REPO/tar.gz/REVISION` as
`REVISION.tar.gz` in the archive directory. Columns two and three
give the repository and revision. Run from this repository's root.

```sh
python3.12 research/calibration/fresh.py "$ARCHIVES" "$BETA_BINARY" "$HEAD_BINARY"
```

For the historical fixes, use the [paired replay](beta-history.md#reproduce)
with [fresh-history.txt](calibration/fresh-history.txt) for each build.
Both studies verify a digest of the selected files, including the root
Composer manifest when present. The [filter](calibration/validation.py)
skips test, tests, fixtures, vendor, node_modules and .git directories.
The historical scans start at the archive root. The rename scans use
the source directory specified for each project.
