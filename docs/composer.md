# Install Briarpatch with Composer

The Composer ZIP includes binaries for Linux x64 (glibc), macOS on Apple
silicon and Windows x64. Developers on these systems can use the same
lockfile and run `vendor/bin/briarpatch` without building Rust.

## Packagist availability

The first version prepared for Packagist is beta.4. **Until the package is
indexed, use the ZIP instructions below.** After indexing, a project can
install the beta with `composer require --dev briarpatch/briarpatch:@beta`.
Keep the default distribution install. The source checkout omits compiled
executables.

From your project root, try these commands with beta.4 or later.

```sh
vendor/bin/briarpatch
vendor/bin/briarpatch --format json
```

The first command suggests where to start. The second keeps all evidence
for automation. Neither writes settings. When you want a team policy, run
`vendor/bin/briarpatch init`, review the limits and follow the
[baseline guide](ci.md#baselines).

## Install the release ZIP

This method uses a local [Composer artifact repository](https://getcomposer.org/doc/05-repositories.md#artifact).
Choose a signed ZIP on the [releases page](https://github.com/kghamilton89/briarpatch/releases).
For development, use a trusted
[release rehearsal](../CONTRIBUTING.md#prepare-a-release). Rehearsals are unsigned.

## Set up the project

Use Composer 2 with PHP CLI 8.0 or later, the ZIP extension and
`proc_open` enabled. Install `unzip` on Linux and macOS to preserve file
permissions.

1. Choose the file ending in `-composer.zip`. For signed releases,
   [verify the ZIP](verify.md) first.
2. Put just that ZIP, still compressed, in `tools/briarpatch` under the
   project root. Keep the platform archives out of this directory.
3. Replace `VERSION` below with the exact version from the filename,
   without a leading `v`. Run these commands from the project root.

```sh
composer config repositories.briarpatch artifact ./tools/briarpatch
composer require --dev "briarpatch/briarpatch:VERSION"
vendor/bin/briarpatch --version
vendor/bin/briarpatch review .
```

On Windows, use `vendor\bin\briarpatch.bat`. The check reads your
[briarpatch.toml](../README.md#function-health) and returns the same
[exit codes](ci.md#json-report) as the native command.

Keep the verified ZIP available at the same relative path on every machine
that runs Composer. Commit it alongside `composer.json` and `composer.lock`
or restore it from trusted storage before `composer install`. For an
upgrade, add the new verified ZIP and require its exact version.

If the binary lost its execute permission during extraction, install
`unzip` and run `composer reinstall briarpatch/briarpatch`.
