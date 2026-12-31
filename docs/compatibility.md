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
