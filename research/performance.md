# M13 · Performance and reliability

On five public projects, the five function checks took **25–72 ms** on
repeat runs (median per project). Adding duplicate detection raised those
medians to **114–492 ms**. All 28 project and command combinations produced
identical output and exit codes across six runs each.

The largest generated case put a repeated block in 10,000 files. With
duplication enabled the median was **768 ms** and peak resident memory was
**105 MiB**. The generated classes are small and deliberately similar.
Use the public projects to judge more varied code.

## Measurements

Times are wall-clock milliseconds. **First** is the first fresh process
for each row and mode. **Median** covers the next five fresh processes.
**Peak** is the largest child process resident set in MiB across all six.
The operating system could cache the inputs, which had just been copied or
generated. These measurements cover cold process starts with no persisted
analysis cache. They do not measure cold disk reads or incremental analysis.

### Checks

Both modes run `check --format json`. Health uses the
[five calibration limits](calibration/initial.toml). Combined adds
`max_duplicate_tokens = 99` and includes the cost of printing every copy.

| Project | PHP files | Health first | Median | Peak | Combined first | Median | Peak |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Composer | 278 | 29.0 | 25.3 | 7.3 | 138.6 | 136.8 | 31.3 |
| BookStack | 1,534 | 70.9 | 69.6 | 7.2 | 510.6 | 491.7 | 72.5 |
| phpMyAdmin | 721 | 55.4 | 54.2 | 10.0 | 402.4 | 395.0 | 69.7 |
| LinkAce | 801 | 29.8 | 29.2 | 5.6 | 113.7 | 114.2 | 24.1 |
| Koel | 1,762 | 72.0 | 72.0 | 7.1 | 275.7 | 267.9 | 49.9 |
| Generated | 1,000 | 24.9 | 24.1 | 3.5 | 57.9 | 55.6 | 15.1 |
| Generated | 10,000 | 254.1 | 257.7 | 7.6 | 721.9 | 768.3 | 104.9 |

### Reviews and symbols

`review` prints advisory candidates. `parse --symbols` writes the full JSON
report, including file paths and evidence. Both also scan
[extensionless PHP commands](../docs/symbols.md#scope), which accounts for
the difference in file counts.

| Project | PHP files | Review first | Median | Peak | Symbols first | Median | Peak |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Composer | 280 | 34.0 | 34.2 | 16.6 | 41.4 | 41.8 | 18.8 |
| BookStack | 1,537 | 105.8 | 108.2 | 32.7 | 124.6 | 124.6 | 32.7 |
| phpMyAdmin | 722 | 78.2 | 79.2 | 32.7 | 98.1 | 95.4 | 33.2 |
| LinkAce | 802 | 39.9 | 40.4 | 14.5 | 47.7 | 47.5 | 15.8 |
| Koel | 1,763 | 100.3 | 100.3 | 44.6 | 132.5 | 124.1 | 45.5 |
| Generated | 1,000 | 27.7 | 26.1 | 8.3 | 28.2 | 28.2 | 8.4 |
| Generated | 10,000 | 358.1 | 283.4 | 54.5 | 315.7 | 348.4 | 55.3 |

## Reliability checks

The [runner](calibration/performance.py) checks parsed file counts and
compares standard output and standard error byte for byte, along with
exit codes. A separate report-only run for each of the 14 checks must
produce the same JSON as enforcement and exit successfully. Each
generated project must report one duplicate group covering every file.

A second fixture pairs a syntax error with a valid file that exceeds a
parameter limit. All eight invocations below returned exit code `2`
twice, with identical diagnostics identifying the broken file.

- `check` and `check --format json --report-only`. The JSON retained the
  violation from the valid file.
- `baseline` left no snapshot behind.
- `parse`, `parse --list` and `parse --symbols`. The symbol report withheld
  the file trace.
- `review` and `parse --private-methods` withheld the candidate lists.

## Reproduce

Use Python 3.9 or later on macOS or Linux. From the repository root,
follow the [archive setup](file-paths.md#reproduce) for the first two
studies through the Koel extraction. You can skip the two `file_paths.py`
invocations. Keep the same shell and `corpus` directory.

```sh
cargo build --locked --release
python3 -B research/calibration/performance.py "$corpus"
```

The runner checks the [pinned source digests](calibration/file_paths.py)
and uses temporary copies of PHP files, extensionless files and each root
Composer manifest. It generates one uniquely named class per synthetic file
with a shared public method and private helper. It needs no PHP runtime or
network access after setup. Run it outside CI. Timing varies by machine.

Measured on an Apple M1 Pro with 16 GiB RAM, macOS 26.7.3, Python 3.15.2
and Rust 1.100.0 using the [locked release build](https://github.com/kghamilton89/briarpatch/commit/9cca3b5bada8f4c12a8aef77eab090e2bb022abe).
Timing starts immediately before process creation and ends when the process
exits. It includes discovery, parsing, analysis and writing output to
temporary files. Setup and verification are outside the timed interval.
