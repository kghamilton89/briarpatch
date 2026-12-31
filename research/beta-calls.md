# Broken calls in recent PHP projects

The [earlier replay](beta-history.md) could not score any broken calls.
For this follow-up we chose four public fixes from 2025 and 2026 where
the upstream commit described a missing method on `self` or `$this`.
We ran `briarpatch parse .` on both revisions before checking findings.
We used the [same file filter](calibration/validation.py) from the root of
each repository and kept every selected file.

## What to check

- [BuddyNext](https://github.com/buddynext/buddynext/commit/17ace54cabcef83390ba9338333b302cf388a7b7) removed an obsolete
  [`Installer::install_mu_plugin` call](https://github.com/buddynext/buddynext/blob/511184e5233a8bc2cf21dfad526c2debee34649a/includes/Core/Installer.php#L89).
  The [`create_hub_pages` call](https://github.com/buddynext/buddynext/blob/511184e5233a8bc2cf21dfad526c2debee34649a/includes/Core/Installer.php#L88)
  immediately above it has a declaration in both revisions.
- [Y-Not Radio](https://github.com/ynotradio/site/commit/50da90d798e8580a62eda0def042118adc971a94) imported a trait to fix calls in
  [`PostgresCustomText` on line 207](https://github.com/ynotradio/site/blob/cb594d93e0b24bdff798fb5bb089e343f25ffc93/src/models/implementations/PostgresCustomText.php#L207) and
  [`PostgresSchedule` on line 454](https://github.com/ynotradio/site/blob/cb594d93e0b24bdff798fb5bb089e343f25ffc93/src/models/implementations/PostgresSchedule.php#L454).
  Both calls to `$this->wrapInBlock()` remain after the fix.
  [`PostgresStory` on line 301](https://github.com/ynotradio/site/blob/cb594d93e0b24bdff798fb5bb089e343f25ffc93/src/models/implementations/PostgresStory.php#L301)
  already used the trait and should stay clear.
- [SGS](https://github.com/hassane-dev/SGS/commit/01674719a4a008c2cf7368a7a63f3162be1622f3) removed six calls to
  [`PaiementController::redirect`](https://github.com/hassane-dev/SGS/blob/ea08ac8743ed40a833b6ee4c4fbe2812b074c886/src/controllers/PaiementController.php#L31)
  on lines 31, 41, 111, 175, 189 and 229. The fix also removed a parent
  class reference. The original source tree lacks the parent file.
- [Vacante](https://github.com/management-euph/Vacante/commit/b022c2c8ad164970d04e76f67005cff3dc82a988) restored `ConfigProvider::getSetting`.
  Both scans rejected code before the first namespace declaration in
  [a separate script](https://github.com/management-euph/Vacante/blob/dc1fa33ae3ec918064f547e77797d5931a4d0a5a/addon-novoton-holidays/scripts/test_price_change_detector.php#L20-L33).
  Exclude this pair from scoring and keep the error visible.

Run beta.2 with `briarpatch review .` on the [pinned selections](calibration/beta-calls.txt).
A hit must name the right file, line, class and method before the fix and
clear afterwards. Count class and method pairs separately from call sites
so six calls to the same method cannot dominate both measures. Check both
known valid calls on each side.

## Results

Three projects completed both reviews, covering 866 PHP files per
revision. Beta.2 flagged **three of four distinct broken methods** and
**three of nine calls**. Both known valid calls stayed clear.

| Project | PHP files per revision | Before the fix | After the fix |
| --- | ---: | --- | --- |
| BuddyNext | 458 | One obsolete call flagged | Cleared |
| Y-Not Radio | 205 | Both calls flagged | Both cleared with the trait in place |
| SGS | 203 | Six calls to one method missed | Calls removed |
| Vacante | 311 | Review withheld, exit 2 | Review withheld, exit 2 |

Y-Not Radio is particularly useful. Three classes made the same call.
Briarpatch singled out the two that lacked the trait and accepted all
three once the trait was available. This small sample tells us about
these specific fixes. It cannot establish a general detection rate.

### Why all six SGS calls stayed quiet

The [original controller](https://github.com/hassane-dev/SGS/blob/ea08ac8743ed40a833b6ee4c4fbe2812b074c886/src/controllers/PaiementController.php#L3-L16)
requires `src/core/Controller.php` on line 3 and extends `Controller`.
The file is absent from the source archive. Without the parent declaration,
Briarpatch cannot tell whether the class inherits `redirect`.

In two temporary copies of the original selection, we added just the
parent file. With `<?php class Controller {}` all six calls were flagged.
With `<?php class Controller { public static function redirect($url) {} }`
all six stayed clear. Neither experiment contributes to the score.

There was a clue in the original scan. Running `briarpatch parse . --symbols`
showed the line 3 `require_once` as [`not_indexed`](../docs/symbols.md#file-includes).
The review did not surface that clue. Showing an unresolved dependency
once could help explain several missed calls. The status alone cannot
prove the file is absent at runtime.

## Reproduce

Use the [replay example](beta-history.md#reproduce) with
`research/calibration/beta-calls.txt` in place of
`research/calibration/beta-history.txt`. The dot in the directory column
selects the repository root. To repeat the parser check, replace
`"review"` with `"parse"` in the command list. No application PHP was run.
