# Duplicate boundaries on six PHP projects

How often does one reported copy reach across multiple functions or methods?
With Briarpatch 0.9.0-beta.5, **624 of 2,082 groups (30.0%)** had at least
one such copy. The pattern appeared in all six projects. A match can legitimately
cover several methods, for example when two classes implement the same contract.
Review the surrounding code before deciding whether the span is useful.

| Pinned scope | PHP files | Groups | Copies | Crossing | Inside | Other |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Laravel | 2,215 | 293 | 600 | 118 | 173 | 2 |
| Symfony | 8,428 | 808 | 1,635 | 211 | 290 | 307 |
| WordPress | 1,051 | 237 | 483 | 62 | 145 | 30 |
| WooCommerce | 2,475 | 532 | 1,077 | 176 | 336 | 20 |
| Doctrine ORM | 1,517 | 130 | 266 | 25 | 103 | 2 |
| PHPUnit | 1,523 | 82 | 179 | 32 | 49 | 1 |
| **Total** | **17,209** | **2,082** | **4,240** | **624** | **1,096** | **362** |

The pooled result gives more weight to projects with more matches. Outside
test directories, 251 of 921 groups crossed boundaries. The corresponding
figures were 369 of 1,137 test groups and 4 of 24 mixed groups. These
[existing calibration projects](../../research/calibration/README.md) give us
a repeatable comparison. Reserve fresh projects for independent validation
before adopting a ranking rule.

## Run locally

Use macOS or Linux, Git, Python 3.11+ and PHP CLI with the tokenizer
(baseline measured with PHP 8.5.11). This optional developer benchmark runs
separately from CI. From the repository root, build once with
`cargo build --release --locked` or pass `--binary /path/to/briarpatch`.

```sh
python3 benchmarks/duplication/evaluate.py
```

The first run fetches the [pinned revisions](projects.toml) into ignored
bare Git repositories under `cache/`. Subsequent runs reuse those objects
offline. Only regular PHP blobs from the listed roots enter temporary trees.
We skip Blade templates and directories named vendor, node_modules, fixtures
or _files (case insensitive). No project code or dependencies are loaded.
WordPress covers core admin and includes only. Symfony includes component
tests. The other four selections include dedicated test trees.

Each scan runs `briarpatch --rule duplication --format json` with the
default 99-token limit. A missing root, incomplete scan, file count mismatch
or changed limit stops the run. The table shows wall time in milliseconds
and peak resident memory in MiB for one analyzer process per project.
These vary by host and cache state, so the JSON omits them.

## Compare a change

```sh
python3 benchmarks/duplication/test_evaluate.py
python3 benchmarks/duplication/evaluate.py --output /tmp/duplication.json
diff -u benchmarks/duplication/baseline.json /tmp/duplication.json
```

Compare raw findings. Ranked views can shorten a span to include another
copy. The [baseline](baseline.json) records the first crossing and inside
groups per project with up to two paths and line ranges each. For example,
inspect Laravel's DatabaseUserProvider.php lines 146–180 at the pinned
revision. Check whether a shorter span would explain the shared operation
and which callers it would omit. Samples follow report order and can change
when findings move. They are starting points for manual review.

## How we classify groups

[PHP's tokenizer](ranges.php) independently locates named function and
method definitions from the function keyword through the closing brace.
The [evaluator](evaluate.py) compares half-open byte ranges, including when
two methods share a line. Attributes, modifiers and abstract declarations
fall outside these ranges. Anonymous functions and arrows do not introduce
a separate boundary. This lexical estimate cannot establish extractability.

- **Inside** requires every copy to fit in a single named definition.
- **Crossing** requires at least one copy that overlaps multiple definitions
  without fitting inside one enclosing definition.
- **Other** includes top-level code, copies extending past one definition
  and combinations of those with inside copies.
- **Tests** requires every copy to have a directory component named
  `tests` (case insensitive). **Source** has none. **Mixed** spans both.
  This path convention leaves PHPUnit's `src/Event/Events/Test` in source.
