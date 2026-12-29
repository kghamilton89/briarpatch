# M7 · Alpha calibration

Start with [report-only checks](../../docs/ci.md#report-only-checks). Keep
limits explicit. Based on this sample, try cognitive complexity 15, depth 4,
80 physical lines, cyclomatic complexity 15 and 7 parameters. These are review
prompts. The binary applies only the settings in the project's own file.

## What we measured

The release binary checked production source directories from three pinned
public projects. The sample covers a web application, a framework and a
command-line tool. Tests, migrations and templates would change the mix.

| Project | Source | PHP files | Findings | Distinct callables | First run | Repeat median | Peak RSS |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [BookStack v26.12.1](https://github.com/BookStackApp/BookStack/tree/e3198608d9f6c797ab31fec8b3fa38821ed45f33/app) | app | 530 | 45 | 33 | 398.4 ms | 22.9 ms | 4.9 MiB |
| [Laravel v12.0.0](https://github.com/laravel/framework/tree/bd8aeb64d3f9fa4b11690d702bdf289f5f32ae97/src) | src | 1,358 | 186 | 141 | 168.9 ms | 64.8 ms | 8.3 MiB |
| [Composer 2.8.12](https://github.com/composer/composer/tree/3e38919bc9a2c3c026f2151b5e56d04084ce8f0b/src) | src | 278 | 600 | 269 | 56.0 ms | 26.0 ms | 7.0 MiB |

The initial limits below produced 831 findings on 443 distinct declarations
(path, line and column), with zero analysis errors. Laravel had 52 ignored
entries. The other projects had none. Enforced and advisory JSON matched
byte for byte. Each finding records a threshold breach. Several can describe one function.

### How the limits affect review volume

Each row changes one threshold. A score equal to the threshold passes.

| Rule | Initial limit | Findings | Higher limit | Findings |
| --- | ---: | ---: | ---: | ---: |
| Cognitive complexity | 15 | 239 | 20 | 171 |
| Cyclomatic complexity | 10 | 310 | 15 | 142 |
| Physical lines | 80 | 107 | 100 | 66 |
| Nesting | 4 | 66 | 5 | 27 |
| Parameters | 5 | 109 | 7 | 39 |

Raising just the cyclomatic and parameter limits gave 593 findings on 302
declarations. Composer alone contributed 473 findings. A single combined
count would give its coding style disproportionate influence.

## Hand review

For each project and rule, inspect the smallest score above the initial
limit, breaking ties in report order. The script prints the file and line.
This deliberately samples borderline warnings, where a mechanical rewrite
can hurt readability. All 15 scores matched the documented rules. That
small, targeted sample cannot establish a false-positive rate or find
missed violations below the thresholds.

| Rule | BookStack | Laravel | Composer |
| --- | --- | --- | --- |
| Cognitive | `gatherDetails` 16, repeated nested prompts | `ApiInstallCommand::handle` 16, conditional installation and migrations | `Cache::write` 16, nested error handling and a self-call |
| Cyclomatic | `getConnection` 11, setup and error paths | `createTokenRepository` 11, seven null-coalescing defaults | `buildExclusionRegex` 11, compound filter and path decisions |
| Lines | `parseImageSources` 92, state machine | `flushOutputBuffer` 81, most logic in a callback | `ConfigCommand` closure at line 1037, 81 lines including nested callbacks |
| Depth | `downloadModuleFile` 5, redirect handling | `assertListening` 5, ternary under conditionals in a loop | `processAdvisories` 5, nested source matching |
| Parameters | `getPaginatedByType` 6, five optional | `CacheTokenRepository::__construct` 6, three defaults | `getIncludePathsFile` 6, several related paths |

- **Try 7 parameters and 15 cyclomatic paths.** Constructors accounted for
  42 of 109 parameter warnings. In Laravel's token factory the entry, two
  conditions and one logical operator account for only four of eleven
  points. The rest are defaults. Both patterns explain why a correct score
  can still prompt a low-value rewrite. The trade-off is missing some
  useful signals such as Composer's compound filter.
- **Keep cognitive 15 and depth 4 for review.** Each borderline example
  required tracking several decisions at once. In Composer's cache writer
  the outer condition and two logical sequences cost three, the catch two,
  two nested conditions six, recursion one and a nested ternary four.
- **Keep 80 lines as a prompt.** The state machine deserves inspection.
  Laravel's 81-line wrapper illustrates the opposite risk. Read the callback
  before splitting the outer method. Raising the threshold to 100 would
  hide both cases.

## Reproduce

Run from the repository root with Python 3 on macOS or Linux. Only download
public source archives into a fresh ignored directory. No PHP is executed.

```sh
set -eu
cargo build --locked --release
corpus=$(mktemp -d target/calibration.XXXXXX)
fetch() {
  mkdir "$corpus/$1"
  curl -fsSL "https://codeload.github.com/$2/tar.gz/$3" -o "$corpus/$1.tar.gz"
  tar -xzf "$corpus/$1.tar.gz" -C "$corpus/$1" --strip-components=1
}
fetch bookstack BookStackApp/BookStack e3198608d9f6c797ab31fec8b3fa38821ed45f33
fetch laravel laravel/framework bd8aeb64d3f9fa4b11690d702bdf289f5f32ae97
fetch composer composer/composer 3e38919bc9a2c3c026f2151b5e56d04084ce8f0b
for tree in bookstack/app laravel/src composer/src; do
  cp research/calibration/initial.toml "$corpus/$tree/briarpatch.toml"
  python3 research/calibration/measure.py "$corpus/$tree"
done
```

Measured on an Apple M1 Pro with 16 GiB RAM, macOS 26.7.3, Rust 1.100.0,
Python 3.15.2 and this revision's locked release build. Each invocation
starts a fresh process. Times include discovery, reads, parsing, all five
checks and JSON output to a pipe. The first run uses the existing OS cache.
The repeat column is the median of the next five runs. Peak resident
memory is the maximum across the six child processes. A separate enforced
run checks parity outside the measurements. Runner startup, toolchain
installation and building are excluded. Revisit wall time and memory on
larger projects and CI hardware before setting performance guarantees.
