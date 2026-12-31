# PHP validation outside the calibration projects

Freeze the analyser at [659e6cf](https://github.com/kghamilton89/briarpatch/commit/659e6cff3dd432d19a617f69aabfbbb260406968).
Use [ten pinned source selections](calibration/validation.txt) with no rule
changes between runs. Nine projects are new to these studies. An older
PHPUnit revision appeared in the [historical study](private-history.md).
Reserve other projects for a fresh test after this round.

## Protocol

- Use the listed source directories, excluding test, tests, fixtures,
  vendor, node_modules and .git directories case-insensitively. Copy only
  regular PHP files to a temporary directory. Count files containing PHP
  opening tags in common additional extensions separately. No dependency
  installation, project bootstrap, source execution or root Composer metadata.
- Run the five health checks at 80 lines, 7 parameters, depth 4 and 15 for
  both complexity scores, plus duplicate detection at 99 tokens. Verify
  repeatability and enforcement parity. Count incomplete scans separately.
  Never drop a failing file to obtain a score.
- Check [preselected references](calibration/validation-labels.txt) before
  interpreting unlabelled findings. Each row gives the sample, declaration
  kind, declaration path, name and line, then evidence path and line.
  Select the first two files in path order with simple private calls per
  project where available. Add examples of functions, hooks and an event
  subscriber. A review candidate for a connected declaration is a false
  alarm. Separate uncertain results from recognised links. For public
  methods measure reference coverage only.
- On complete symbol scans, rank named classes by SHA-256 of relative path,
  a newline and qualified class name. Take up to 100 per project. Use the
  [existing probes](calibration/private_methods.py) to insert an isolated
  private method, then separately connect it by a direct call, a literal
  callback and a computed method name. Count a withheld isolated method
  as a miss. Count a connected method listed for review as a false alarm.
  Report each project separately. Repeat the same sampling on the three
  calibration trees for context.
- Inspect unmodified private candidates and a sample of named functions
  for missed references. A warning count alone cannot establish accuracy.

## Results

The eight new projects that completed surfaced **556 of 672** planted
unused private methods (82.7%). The same test on the three original
projects surfaced **247 of 300** (82.3%). This gives some evidence that
the private method rules transfer to other codebases. Performance varied
widely by project, and the same synthetic calls appear throughout.
These percentages cannot predict how many real findings are correct.

The last two columns count review candidates in the original files before
inserting any probes. A dash means the scan was incomplete.

| Project | Parsed / selected PHP files | Planted unused surfaced | Private candidates | Function candidates |
| --- | ---: | ---: | ---: | ---: |
| Symfony | 5,061 / 5,062 | — | — | — |
| WordPress | 1,051 / 1,051 | 88/100 | 2 | 661 |
| Drupal | 4,877 / 4,877 | 91/100 | 0 | 356 |
| Magento | 10,496 / 10,496 | 100/100 | 0 | 0 |
| CakePHP | 645 / 645 | 79/100 | 0 | 3 |
| PHPUnit (returning project) | 841 / 841 | 99/100 | 0 | 0 |
| Monolog | 119 / 119 | 86/100 | 0 | 0 |
| Guzzle | 41 / 41 | 21/32 | 0 | 9 |
| PHPStan | 1,327 / 1,327 | 87/100 | 0 | 0 |
| Adminer | 95 / 95 | 4/40 | 0 | 5 |
| **Ten snapshots** | **24,553 / 24,554** | **655/772** | **2** | **1,034** |

The original samples scored 86/100 for BookStack, 75/100 for Laravel
and 86/100 for Composer. Laravel excluded 52 Blade templates as expected.
All 900 connected probes on these three projects stayed off the review list.

### When the analyser held back

Across the nine complete validation scans, 117 isolated methods stayed
off the list. Dynamic calls accounted for 64, ambiguous declarations for
37 and trait use for 16. Adminer alone had 35 ambiguous cases. Several
database drivers define classes with the same names, such as `Min_DB`.

None of the 2,316 connected probes appeared on the review list.
For direct calls and literal callbacks the analyser found an entry path
in 735 of 772 cases each and withheld 37 ambiguous cases each. It marked
all 772 computed calls uncertain. Recognising uncertainty avoids a false
alarm but leaves the actual call unresolved.

Of 21 preselected references, 14 private calls had entry paths, two
function calls had recognised links and two WordPress hooks were uncertain.
The remaining three references were in Symfony, including the only public
method control. This run gives no evidence for enabling unused public
method warnings.

### Coverage and repeatability

- PHP 8.5.11 accepted Symfony's [ValueWrapper.php](https://github.com/symfony/symfony/blob/25f2d564c9b8e93f1bfc1afa59c373e0409b599c/src/Symfony/Component/Cache/Traits/ValueWrapper.php#L19)
  with `php -n -l`. Its class name contains byte `0xA9` on line 19.
  Briarpatch requires UTF-8 and returned exit code 2 in both modes.
- The extension inventory found 134 more files in Drupal and 952 in
  Magento with PHP opening tags. The scanner skips extensions such as
  `.module` and `.phtml`. These files sit outside the PHP totals above.
  An opening tag alone cannot establish that the file is a standalone
  PHP program.
- Repeated symbol output matched byte for byte. Enforced and advisory
  checks returned identical JSON, with the expected exit codes. This
  checks consistency only. We did not independently score the accuracy
  of complexity or duplication findings.

### Follow-up on real declarations

We inspected these examples after seeing the results. They show where the
simple connected controls missed problems.

- **WordPress** builds callback names from [registered AJAX actions](https://github.com/WordPress/WordPress/blob/7a06b8b559b6979e66c3d52307c29fc036d262b4/wp-admin/admin-ajax.php#L47-L167).
  Of 92 matching declarations in [ajax-actions.php](https://github.com/WordPress/WordPress/blob/7a06b8b559b6979e66c3d52307c29fc036d262b4/wp-admin/includes/ajax-actions.php#L83),
  86 were incorrectly listed for review, four were uncertain and two
  were referenced. Registration is evidence of a possible caller.
  The two private candidates, `_dispatch_request` and
  `_check_headers_property_has_correct_type`, had no other exact-name
  references in the selection. Their removal would need separate review.
- **Drupal** had 294 candidates in `.api.php` examples, 61 in
  `.post_update.php` files and one in theme settings. The
  [update registry](https://github.com/drupal/drupal/blob/338d58439d5b59d92ac9519ad81ffd916b673841/core/lib/Drupal/Core/Update/UpdateRegistry.php#L83-L111)
  constructs names and enumerates functions at runtime. We have no
  individual verdict for all 356.
- **CakePHP and Guzzle** lost important context when we selected source
  directories alone. Restoring just the pinned root `composer.json`
  moved all three and all nine candidates respectively to uncertain.
  Keep autoload metadata when assessing real projects.

These snapshots can now serve as regression cases. Use fresh projects and
independently verified callers or historical removals for the next estimate.

### Drupal follow-up after the frozen study

Using the same `core` source selection, we checked the new
[Drupal function hints](../docs/symbols.md#drupal-examples-and-hooks)
on two releases. These are regression checks. We used the 11.2.0
findings to design the rules.

| Drupal | PHP files | Example hints | Hook hints | Functions left for review |
| --- | ---: | ---: | ---: | ---: |
| [10.4.0](https://github.com/drupal/drupal/tree/efaa2a46341068974ec6927416ac58f1bed84cbb) | 4,710 | 289 | 105 | 1 |
| [11.2.0](https://github.com/drupal/drupal/tree/338d58439d5b59d92ac9519ad81ffd916b673841) | 4,877 | 295 | 61 | 1 |

One example per release already had a possible name match. On 11.2.0,
294 examples and 61 hooks therefore moved off the list. Both releases
retained the same spelling mismatch for review. The
[registry](https://github.com/drupal/drupal/blob/338d58439d5b59d92ac9519ad81ffd916b673841/core/lib/Drupal/Core/Update/UpdateRegistry.php#L82-L89)
looks for `update_removed_post_updates` while the
[implementation](https://github.com/drupal/drupal/blob/338d58439d5b59d92ac9519ad81ffd916b673841/core/modules/update/update.post_update.php#L10-L18)
declares `update_remove_post_updates`. Correcting the spelling in a
temporary copy changed that candidate to `drupal_hook`.

### Optional closure parameters

Replaying all 13 projects with the same samples as `fe14dab` surfaced
**996 of 1,172** planted unused methods, up from 994. None of the 3,516
active controls were flagged. Both gains came from Laravel, one of the
three original calibration projects.

- [PasswordBroker](https://github.com/laravel/framework/blob/bd8aeb64d3f9fa4b11690d702bdf289f5f32ae97/src/Illuminate/Auth/Passwords/PasswordBroker.php#L59-L78)
  checks whether a closure was supplied before calling it.
- [DeferredCallbackCollection](https://github.com/laravel/framework/blob/bd8aeb64d3f9fa4b11690d702bdf289f5f32ae97/src/Illuminate/Support/Defer/DeferredCallbackCollection.php#L45-L52)
  supplies a default arrow function when the parameter is null.

To repeat this comparison, run the script below with release binaries
from `fe14dab` and `0d79ed9` against the same archives.

### Method names assembled in local variables

Replaying the same 13 projects surfaced **998 of 1,172** planted unused
methods, up from 996 at `0d79ed9`. All 3,516 active controls stayed clear.
Both gains came from the original calibration projects.

- [Laravel's query grammar](https://github.com/laravel/framework/blob/bd8aeb64d3f9fa4b11690d702bdf289f5f32ae97/src/Illuminate/Database/Query/Grammars/Grammar.php#L108-L117)
  builds a method name starting with `compile` inside a loop.
- [Composer's ArrayDumper](https://github.com/composer/composer/blob/3e38919bc9a2c3c026f2151b5e56d04084ce8f0b/src/Composer/Package/Dumper/ArrayDumper.php#L155-L164)
  builds a getter name starting with `get`.

Adding the corresponding prefix to each planted method restored
`dynamic_dispatch` uncertainty in both classes. In CakePHP, one probe
remained uncertain with the reason changing from `trait_use` to
`reflection`. The [rename study](linked.md) stayed at 44 of 64.

To repeat the comparison, use the same archives with release binaries
from `0d79ed9` and this revision.

## Reproduce

From the repository root with Python 3.12, build the frozen revision in
a separate directory. Keep the validation script from this branch. The
last three archive rows are the original calibration projects. The script
works offline once the binary and archives are available.

```sh
set -eu
mkdir -p target/validation/source
git archive 659e6cff3dd432d19a617f69aabfbbb260406968 | tar -x -C target/validation/source
cargo build --release --locked --manifest-path target/validation/source/Cargo.toml \
  --target-dir target/validation/build
while read -r name repo revision roots; do
  curl -fsSL "https://codeload.github.com/$repo/tar.gz/$revision" \
    -o "target/validation/$name.tar.gz"
done < research/calibration/validation.txt
python3.12 -B research/calibration/validation.py target/validation \
  --binary target/validation/build/release/briarpatch
```
