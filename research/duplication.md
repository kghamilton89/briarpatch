# M9 · Exact PHP duplication

With only `max_duplicate_tokens = 99` enabled, Briarpatch reported 35
groups in 2,166 PHP files. Every group had two copies. As a separate
cross-check, we sliced the 70 reported byte ranges and compared each
pair with PHP's `token_get_all` after adding an opening tag and removing
comments and whitespace tokens. All 35 pairs matched. This checks the
reported ranges. It cannot establish how many duplicates the scan missed
or which ones justify a refactor.

The longest match was 400 tokens in Laravel's `PendingResourceRegistration`
and `PendingSingletonResourceRegistration`. The match starts and ends
inside methods. Token boundaries preserve the exact extent of a match,
which may differ from the code a developer would extract.

See the [six-project duplication benchmark](../benchmarks/duplication/README.md)
for beta.5 measurements of copies crossing function and method boundaries.

## Measurements

| Source | Files | Groups | Copies | Longest in tokens | First | Repeat median | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| BookStack app | 530 | 3 | 6 | 147 | 461.2 ms | 93.0 ms | 22.0 MiB |
| Laravel src | 1,358 | 26 | 52 | 400 | 362.9 ms | 344.7 ms | 55.9 MiB |
| Composer src | 278 | 6 | 12 | 168 | 136.5 ms | 135.9 ms | 30.8 MiB |
| One repetitive file | 1 | 1 | 2 | 80,000 | 70.0 ms | 71.8 ms | 35.7 MiB |
| Identical files | 100 | 1 | 100 | 1,600 | 57.7 ms | 57.9 ms | 18.1 MiB |
| Different lengths | 100 | 50 | 100 | 1,992 | 62.5 ms | 64.4 ms | 19.5 MiB |

Each synthetic line has four tokens. A file with 40,000 identical lines
splits into two disjoint halves. The 100 identical files produce one group
instead of 4,950 pairs. With 400 through 499 repetitions, the longest
pair shares 498 lines. Greedy selection pairs the remaining files in
descending order of length.

## Reproduce

Use the [calibration project revisions and setup](calibration/README.md#reproduce)
in a fresh temporary directory. In the same shell, run the following against
those disposable copies. The measurements used the same M1 Pro host,
macOS 26.7.3 and Rust 1.100.0. The release binary runs once per process
with JSON output. The first run uses the existing filesystem cache.
The median covers the next five runs. Peak resident memory covers all
six. An additional enforced run checks that enforcement changes only
the exit code. Hardware, OS caches and project mix affect these numbers.

```sh
python3 - "$corpus" <<'PY'
from pathlib import Path
import sys

for name, counts in [('single', [40000]), ('equal', [400] * 100), ('varied', range(400, 500))]:
    root = Path(sys.argv[1]) / name
    root.mkdir()
    for i, count in enumerate(counts):
        (root / f'{i}.php').write_text('<?php\n' + '$x += 1;\n' * count)
PY
for tree in bookstack/app laravel/src composer/src single equal varied; do
  echo 'max_duplicate_tokens = 99' > "$corpus/$tree/briarpatch.toml"
  python3 research/calibration/measure.py "$corpus/$tree"
done
```

See the [near-copy calibration](near-duplicates.md) for experiments with changed spellings and inserted tokens.
