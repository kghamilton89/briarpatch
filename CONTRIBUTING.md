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
research. You can also run it manually from the Actions tab.

```sh
rustc -vV
cargo run --locked --release -- --version
cargo run --locked --release -- check examples/php
cargo test --locked --release --test check --test parse
```

The sample should pass with one PHP file and zero violations. The tests
also check that a violation exits 1 and an incomplete scan exits 2.
