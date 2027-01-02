# Install Briarpatch with Homebrew

The release workflow prepares a Homebrew formula for Apple silicon Macs
and Linux x64. The install command requires a local tap, a directory
where Homebrew finds the formula. Choose a version with `briarpatch.rb` on
the [releases page](https://github.com/kghamilton89/briarpatch/releases).
If there is no signed release yet, [build from source](../README.md#build-locally).

## Try a signed release

After publication, download `briarpatch.rb` from the chosen release.
[Verify the formula](verify.md) against the tag and commit before letting
Homebrew read it. A formula is executable Ruby. Review the file and
check that its download URLs point to that same release.

From the directory containing the verified file, create a local
[Homebrew tap](https://docs.brew.sh/How-to-Create-and-Maintain-a-Tap).
Use a recent Homebrew version that supports `brew trust`.

```sh
brew tap-new --no-git briarpatch/local
cp briarpatch.rb "$(brew --repository briarpatch/local)/Formula/"
brew trust --formula briarpatch/local/briarpatch
brew install briarpatch/local/briarpatch
brew test briarpatch/local/briarpatch
```

Homebrew checks the archive against the SHA-256 digest in the verified
formula. With beta.4 or later, run `briarpatch` from your PHP project
root for a [first scan](../README.md#try-the-first-check). No settings
file is required. To enforce limits, run `briarpatch init` if you have
no configuration, [review the settings](../README.md#function-health),
then run `briarpatch check .`.

The local tap stays on the version you downloaded. To upgrade, verify
the newer formula, replace the local copy and run
`brew upgrade briarpatch/local/briarpatch`. To remove the installation,
run the following if you created the tap just for this project.

```sh
brew uninstall briarpatch/local/briarpatch
brew untrust --formula briarpatch/local/briarpatch
brew untap briarpatch/local
```

## Before publication

Use the [release rehearsal](../CONTRIBUTING.md#prepare-a-release).
It installs the formula on fresh runners using the exact candidate
archives in Homebrew's cache. The rehearsal checks the selected binary
version and the exit codes for a passing check, a violation and an
incomplete scan. It cannot test the public download until publication.
