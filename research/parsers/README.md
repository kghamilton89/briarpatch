# Reproduce the M1 comparison

This standalone Cargo project records the [parser decision](../../docs/parser-decision.md).
It does not participate in the product build or normal CI. Run the commands
from this directory with the repository's Rust toolchain and a C compiler.

## Check syntax and locations

```sh
cargo build --locked --release
for parser in mago php-rs tree-sitter; do
  target/release/parser-evaluation "$parser"
done
```

Compare the output with the decision record. The harness prints mismatches
and diagnostic ranges for inspection. Its exit code does not grade candidates.
A zero-width diagnostic can indicate a missing token at end of file.

## Measure full parses

Download these exact public source archives into the ignored build directory.
The benchmark reads regular `.php` files below `src` in sorted order, excludes
`.blade.php` templates and skips symlinks. Use fresh extraction directories.

```sh
set -eu
corpus=$(mktemp -d target/corpus.XXXXXX)
fetch() {
  mkdir "$corpus/$1"
  curl -fsSL "https://codeload.github.com/$2/tar.gz/$3" -o "$corpus/$1.tar.gz"
  tar -xzf "$corpus/$1.tar.gz" -C "$corpus/$1" --strip-components=1
}
fetch laravel laravel/framework bd8aeb64d3f9fa4b11690d702bdf289f5f32ae97
fetch composer composer/composer 3e38919bc9a2c3c026f2151b5e56d04084ce8f0b

for project in laravel composer; do
  for parser in mago php-rs tree-sitter; do
    python3 - "$parser" "$corpus/$project/src" <<'PY'
import resource, subprocess, sys
subprocess.run(["target/release/parser-evaluation", *sys.argv[1:]], check=True)
rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
print("Peak RSS (MiB)", rss / (1048576 if sys.platform == "darwin" else 1024))
PY
  done
done
```

Check the totals before comparing timings. Laravel v12.0.0 has 1,358 files
(6,140,365 bytes). Composer 2.8.12 has 278 files (2,442,917 bytes).
Python 3 only measures process memory on macOS or Linux. For timings alone,
run the binary with the parser name and a source directory.

Pass 0 starts with a fresh parser after setup and file loading. Take the
median of passes 1–5. Each pass parses the same bytes from scratch using a
reusable parser context or arena. Tree-sitter gets no previous tree. Timing
includes checking for errors and releasing each result. It excludes the
fixture visitors, scoring and reporting. These numbers cannot predict
end-to-end CI time.

## Inspect the dependency footprint

```sh
packages() {
  cargo tree --locked -e normal,build -p "$1" --prefix none --format '{p}' |
    sed 's/ (\*)$//'
}
packages mago-syntax | sort -u | wc -l
packages php-rs-parser | sort -u | wc -l
{ packages tree-sitter; packages tree-sitter-php; } | sort -u | wc -l
```
