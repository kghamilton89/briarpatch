# Verify a Briarpatch download

Use this guide for signed [Briarpatch releases](https://github.com/kghamilton89/briarpatch/releases).
Temporary pull request and rehearsal downloads are unsigned.

Before you unpack or run a download, check that GitHub has a signed record
linking that exact file to Briarpatch's release workflow and the version
you chose. A checksum alone can detect a damaged download, but someone who
replaces the archive could replace the checksum too.

## Check the download

1. Choose the release tag in `kghamilton89/briarpatch`. Open the tagged
   commit and copy its full 40-character ID. Use the repository to get the
   expected ID independently of the downloaded files.
2. Download the file for your system. Leave archives compressed.
3. Use a recent [GitHub CLI](https://cli.github.com/) with `gh auth login`.
   Replace `FILE`, `TAG` (including the leading `v`) and `COMMIT` in
   the following command.

```sh
gh attestation verify FILE --repo kghamilton89/briarpatch --signer-workflow kghamilton89/briarpatch/.github/workflows/binaries.yml --source-ref refs/tags/TAG --source-digest COMMIT --deny-self-hosted-runners
```

| Your system | Filename ending |
| --- | --- |
| Linux x64 | `x86_64-unknown-linux-gnu.tar.gz` |
| macOS on Apple silicon | `aarch64-apple-darwin.tar.gz` |
| Windows x64 | `x86_64-pc-windows-msvc.zip` |
| [Composer](composer.md) on any of the above | `composer.zip` |
| [Homebrew](homebrew.md) on macOS or Linux | `briarpatch.rb` |

**Stop if verification fails** or no matching record exists. Check your
tag, commit and filename, then retry with a fresh download. Keep all the
verification flags. You can use the same command with `SHA256SUMS` in
place of the archive to verify the checksum list.

A successful [verification](https://cli.github.com/manual/gh_attestation_verify)
ties the file to the selected source and workflow on a GitHub-hosted runner.
It cannot tell you whether the code itself is safe.
