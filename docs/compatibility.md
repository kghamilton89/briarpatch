# Compatibility and upgrades

## Can I scan my PHP project?

Briarpatch reads source with PHP 8.5 grammar. The native binary
and [GitHub Action](ci.md#github-action) need no PHP installation. The
[Composer launcher](composer.md) requires PHP CLI 8.0 or later.

From the project root, check which files Briarpatch can read. No
configuration is needed.

```sh
briarpatch parse . --list
```

Exit `0` means the parser accepted every selected file. Check the
[skipped paths](reference.md#check-project-discovery-and-parsing) before
drawing conclusions. Exit `2` means the scan was incomplete.

The grammar stays the same even if your project targets an older PHP
version. For example, a function named `match` fails to parse because
[PHP 8.0 reserved that name](https://www.php.net/manual/en/migration80.incompatible.php).
Briarpatch also accepts [PHP 8.5 pipe expressions](https://www.php.net/manual/en/migration85.new-features.php)
even in a project targeting PHP 8.3. Keep testing on the PHP versions you deploy.

Parsing a feature doesn't guarantee every rule covers it. For example,
Briarpatch reads property hooks, but [function limits](reference.md#function-health)
don't score the hooks themselves. For framework-specific coverage, see
the [Laravel examples](laravel.md#verified-applications).

## Which build should I use?

| Environment | Install |
| --- | --- |
| Linux x64 with glibc or macOS on Apple silicon | [Verified binary](verify.md), [Composer](composer.md) or [local Homebrew tap](homebrew.md) |
| Windows x64 | [Verified binary](verify.md) or [Composer](composer.md) |
| GitHub Actions | [Pin the Action](ci.md#github-action) on a runner with rustup and network access for the build |

For other platforms, try a [source build](../README.md#build-locally).
The release workflow tests the three native targets above.

## Preparing to upgrade from beta.4 to beta.5

Keep your existing configuration and version 1 baseline. The first findings
can change order as the overview gives more weight to nested decisions.
Compare scores with the same configuration on both builds. New starter
settings can change which constructors, callbacks and Laravel files
contribute to findings.

1. With the beta.5 candidate, run `briarpatch config upgrade` to
   [preview missing settings](reference.md#upgrade-settings). The preview
   leaves your files untouched. Beta.4 rejects the new keys, so upgrade local
   and CI binaries before committing them.
2. Run `briarpatch check --baseline --report-only --format json` before and
   after adopting settings. Omit `--baseline` if you have no saved baseline.
   Review stale entries before refreshing it.
3. If you consume [focused JSON](reference.md#read-the-overview), check
   `status` first and iterate over `priorities`. The finding arrays can
   contain extra evidence for the selected groups. Indexes belong to the
   current response.

## Upgrading from beta.3 to beta.4

Running `briarpatch` without arguments now scans the current directory.
Use `briarpatch --help` for usage. Keep your configuration and version 1
baseline. The [first run](reference.md#first-run) uses the configured rules
and exceptions but shows existing work regardless of baseline.
The enforcing `check` command still needs explicit limits.
`check`, `review` and `baseline` now default to the current directory.

Review can report a new `local instance call` or `local instance callable`
when a method is missing on a [locally constructed object](symbols.md#locally-constructed-objects).
The diagnostic receiver kind is `local`. These findings remain advisory.

## Upgrading from beta.2 to beta.3

Keep your `briarpatch.toml` and existing baseline. Run `briarpatch --version`
to confirm `0.9.0-beta.3`. If you use the [GitHub Action](ci.md#github-action),
pin it to the same release commit as your local install.

- **Review a rename.** Run `briarpatch review .` again. You may see new
  warnings for named static calls, `parent::` calls and
  [Laravel controller actions](symbols.md#laravel-controller-actions).
  If a package might supply a missing method, try
  [`--with-vendor`](reference.md#check-methods-inherited-from-composer-packages)
  with your Composer 2 dependencies installed.
- **Compare CI results.** Run `briarpatch check . --baseline --report-only --format json`
  on the same checkout with both versions. Omit `--baseline` if you don't use one.
  Review findings remain advisory. Incomplete scans still fail.

Across [14 PHP source trees](../research/fresh.md), both versions produced
identical JSON check reports for 3,851 files, with and without beta.2
baselines. In a separate test on those trees, we renamed methods without
updating their callers. Beta.3 flagged the call site in 97 of 149 cases,
up from 72. Dynamic calls and incomplete inheritance information can still
hide broken references.

## Upgrading from beta.1 to beta.2

If you only run `briarpatch review .`, update the binary and rerun the
review. You can skip the configuration and baseline steps.

For `check`, keep your existing `briarpatch.toml` and any `briarpatch.baseline.json`.
Both releases use baseline version 1. Regenerating the baseline during
an upgrade could hide a regression.

1. Run the command below on a clean checkout with beta.1.
2. [Install beta.2](https://github.com/kghamilton89/briarpatch/releases/tag/v0.9.0-beta.2), confirm the version with
   `briarpatch --version` and rerun the command on the same checkout.
3. Compare the findings before [updating the Action](ci.md#github-action).
   Keep the same limits and scan directory in both places.

```sh
briarpatch check . --baseline --report-only --format json
```

Omit `--baseline` if you don't use one. With `--report-only`, findings
still appear in the [JSON report](ci.md#json-report) and a complete scan
exits `0`. Treat exit `2` as a failed check. For automation, read the
JSON `schema_version` (currently `1`) and `status` fields.

In our [nine-project upgrade check](../research/pull-requests.md#upgrading-from-beta1-to-beta2),
both versions produced the same function findings. Duplicate checks
can change because beta.2 skips namespace imports. The optional
[advisory review](ci.md#dead-code-review) also recognises more callers
and can flag stale method names.
