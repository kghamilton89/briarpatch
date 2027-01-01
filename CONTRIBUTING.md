# Contributing to Briarpatch

The [README](README.md#build-locally) covers setup. You can run the CLI directly
from your checkout with `cargo run --locked -- --help`.

For a suspected vulnerability, follow the [security policy](SECURITY.md)
and [report it privately](https://github.com/kghamilton89/briarpatch/security/advisories/new).

## Suggest a rule or report a false positive

Open an issue with a minimal PHP example, the PHP version, and the result you
expect. For a scoring rule, show which lines should add points and why.
Include a similar example that should pass if it helps clarify the distinction.
Remove private code, personal data and credentials before posting.

## Submit a change

1. Fork the repository and create a branch from `main`.
2. Keep the change focused. For analysis changes, include a small PHP example
   that exercises the behaviour and a test that would catch a regression.
3. Run the [development checks](README.md#development-checks).
4. Open a pull request explaining the change and how you checked it.

If a change affects how a score is calculated, show the before and after scores
on the same example so reviewers can assess the trade-off.

## Reproduce the release binary checks

The [release binary workflow](.github/workflows/binaries.yml) runs on Linux,
macOS and Windows. It skips changes confined to Markdown, assets, docs and
research. You can also run it manually from the Actions tab. To build a
package locally, use the pinned Rust toolchain and Python 3.12 or later.
On Windows, use `python` if that is the name of your Python executable.

```sh
rustc -vV
cargo test --locked --release --test check --test parse
python3 scripts/package.py
```

The [packaging script](scripts/package.py) runs the extracted binary on the
sample and expects one PHP file and zero violations. The tests also check
that a violation exits 1 and an incomplete scan exits 2. Look in
`target/dist` for the archive and its checksum.

## Verify a review download

Choose a trusted commit in **Actions → Release binaries** and download
the artifact for your platform within seven days. Unzip the outer download
into an empty directory. You should see a versioned archive and its
`.sha256` file. From that directory, check the archive before unpacking it.

On Linux, run `sha256sum -c *.sha256`. On macOS, run `shasum -a 256 -c *.sha256`.
On Windows, use PowerShell.

```powershell
$archive = Get-Item .\briarpatch-*.zip
$expected = (Get-Content -Raw "$($archive.FullName).sha256").Split(' ')[0]
if ((Get-FileHash $archive.FullName -Algorithm SHA256).Hash -ne $expected) {
    throw "Archive checksum mismatch"
}
```

Stop if verification fails. These temporary CI builds are for review.
The checksum detects corruption. Anyone who can replace both files can also
replace the checksum, so verify the source of the build before running it.

## Prepare a release

Set the version in `Cargo.toml`, update `Cargo.lock` and change both version
strings in the root `composer.json` distribution URL. Run `composer validate --strict`.
Composer reads versions from Git tags. Only the standalone ZIP includes an
explicit version. Release assembly checks the URL against the archive name.

For each version
that does not end in `-dev`, add `releases/vVERSION.md` in the same PR.
The draft uses these notes from the tagged commit. Use absolute links so
they work on the release page.

Run **Release binaries** manually on the candidate branch with **draft** off
to rehearse. The `release-candidate` download contains three native archives, the
[Composer ZIP](docs/composer.md), the [Homebrew formula](docs/homebrew.md)
and `SHA256SUMS`.
Unzip it in an empty directory and run `sha256sum -c SHA256SUMS` on Linux
or `shasum -a 256 -c SHA256SUMS` on macOS. This creates no signatures,
tags or releases.

For a signed draft, review the workflow and the commit on `main` first.
Confirm CI passed and the existing tag is `v` followed by the version in
`Cargo.toml`. Development versions ending in `-dev` are ineligible.
Signing writes [public provenance records](https://docs.github.com/en/actions/concepts/security/artifact-attestations)
even if the draft is never published. Run this only for an approved tag.

```sh
gh workflow run binaries.yml --repo kghamilton89/briarpatch --ref "$TAG" -f draft=true
```

The workflow checks that the tag still points to a commit on `main`,
waits for the Windows Composer and both Homebrew installs to pass,
then signs the four archives, formula and checksum list. It verifies
each file before creating a draft. Versions with a prerelease suffix
are marked as prereleases.
Review the draft assets against the exact tagged commit using the
[verification guide](docs/verify.md). Confirm the tag still matches, check
the release notes and publish manually. A failed upload can leave a partial
draft. Inspect it before retrying and never publish an incomplete set.

## Register the Composer package

For the first release with a root `composer.json`, wait until its verified
Composer ZIP is public. Submit `https://github.com/kghamilton89/briarpatch`
at [Packagist](https://packagist.org/packages/submit) using the personal
maintainer account. Older tags lack this manifest. Leave automatic tag
updates off while tags precede the public assets. After each publication,
refresh the package on Packagist and check the version and distribution URL.

In a clean PHP project with no custom repositories, install the exact
published version and confirm the binary version and a sample scan.

```sh
composer require --dev "briarpatch/briarpatch:VERSION" --prefer-dist
vendor/bin/briarpatch --version
vendor/bin/briarpatch review .
```

## Update the installation guides

Publishing a release or prerelease starts [Update release guides](.github/workflows/release-guides.yml).
It checks the tag against the history of `main` and the tagged Cargo version,
verifies the signature on `SHA256SUMS` and matches every published download
against that list. It prepares a `docs/install-TAG` branch with the exact
commit for Cargo and the Action, the expected version, the release links and
the verified `site/SHA256SUMS` used to generate both website installers.
Write any upgrade notes separately in the release preparation PR.

Follow the link in the run summary to create the pull request. Review the
guides and checksums and merge after checks pass. The website deploys from `main`.
To retry, run **Update release guides** on `main` with the published tag.
A matching install needs no changes. The workflow refuses downgrades and
stops if an existing branch has different contents. Review that branch
before retrying.

## Preview the website

Edit a guide in `docs/` or the quickstart in the [README](README.md).
The [site builder](site/build.py) renders them from the checkout, checks
links between guides and links the homepage to the CI and local install guides.
Add new usage guides to `GUIDES`. Run from the repository root with Python 3.12.

```sh
python3 -m venv target/website
target/website/bin/pip install --require-hashes --only-binary=:all: -r site/requirements.txt
target/website/bin/python site/build.py
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/site
```

Open [the preview](http://127.0.0.1:8000). Rebuild after edits. The
[website workflow](.github/workflows/site.yml) builds changes on pull
requests and publishes from `main` to GitHub Pages. Only the generated
files in `target/site` are published.

The site uses [Pixelify Sans](site/static/Pixelify-LICENSE.txt) under
the SIL Open Font License. The woodland artwork and instrumental track
were generated for Briarpatch. Music loads on request.
