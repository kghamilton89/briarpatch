# Contributing to Briarpatch

The [README](README.md#build-locally) covers setup. You can run the CLI directly
from your checkout with `cargo run --locked -- --help`.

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
