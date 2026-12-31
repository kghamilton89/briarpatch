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
  Both scans failed to parse a namespace declaration in
  [a separate script](https://github.com/management-euph/Vacante/blob/dc1fa33ae3ec918064f547e77797d5931a4d0a5a/addon-novoton-holidays/scripts/test_price_change_detector.php#L20).
  Exclude this pair from scoring and keep the error visible.

Run beta.2 with `briarpatch review .` on the [pinned selections](calibration/beta-calls.txt).
A hit must name the right file, line, class and method before the fix and
clear afterwards. Count class and method pairs separately from call sites
so six calls to the same method cannot dominate both measures. Check both
known valid calls on each side.
