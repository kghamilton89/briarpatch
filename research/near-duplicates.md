# Near-copy calibration

Keep near copies out of the default overview and CI for now. Of eight
public-library leads at 100 or more body tokens, three overlapped an
[existing exact report](duplication.md). Of the five additional leads,
two warranted comparing shared implementation details and three paired
complementary operations. A longer body alone did not separate them.

A useful next experiment would let a developer request comparisons for
one method. Show the changed names, literals or extra statements beside
both locations. Suppress pairs already surfaced together by exact matching.
Test that view on independently reviewed examples before choosing any
default. This study adds no command or rule to Briarpatch.

## What we measured

The offline [PHP probe](calibration/near_duplicates.php) reads named
function and method bodies with PHP's tokenizer. The signature, outer
braces, comments and whitespace are excluded. Nested expressions and
callbacks remain inside the enclosing body. The probe never loads the
application. Its token counts can differ from Briarpatch's Rust lexer.

Start with byte-exact token kinds and spellings. Each successive pass
numbers distinct spellings in first-use order within each token kind and
body. Thus `$a + $a` matches `$b + $b` but differs from `$b + $c`.
Each pass only reports groups that merge at least two previously
distinct groups. A site may participate in successive merges.

1. **Variables** replaces `T_VARIABLE` except `$this`.
2. **Literals** additionally replaces quoted string tokens, integers
   and floats, keeping those kinds separate.
3. **Names** additionally replaces `T_STRING`, including method names.
   Operators and fully qualified name tokens keep their spellings.

An independent **insertion** pass compares one representative of each
exact body. Both bodies must have identical first and last eight raw
tokens and match after removing a single contiguous run from the longer
one. The edge length is a search constraint for this experiment. A change
at either edge can be missed. The reported gap is in tokens. No limit
on gap length was assumed. For example, PHP-Parser produced a 112-token
gap in a 70-token base. Inspect the size of the change before calling
anything a small edit.

## Sensitivity to length

The figures count groups for the first three passes and pairs for
insertions. The minimum applies to the shorter body. The four cutoffs
are exploratory. The 100-token row gives a manageable review set and
resembles the current exact check's starting point.

| Source | PHP files | Bodies ≥50 | ≥50 | ≥80 | ≥100 | ≥150 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Laravel Framework | 1,683 | 3,336 | 100 | 14 | 7 | 2 |
| Symfony Console | 180 | 413 | 5 | 3 | 1 | 1 |
| PHP-Parser | 271 | 207 | 1 | 0 | 0 | 0 |
| Carbon | 919 | 282 | 3 | 0 | 0 | 0 |
| Total | 3,053 | 4,238 | 109 | 17 | 8 | 3 |

At 100 tokens the variables pass added one group, literals two, names
four and insertions one pair. At 150 tokens only the Symfony resolvers
and the two Laravel pairs involving opposite behavior survived.

## Manual review of every lead at 100 tokens

Locations are declaration lines within the source roots below. The exact
column gives the score of an existing duplicate group with distinct copy
ranges touching two different sites in the row. Compare paths and inclusive
line intervals from each declaration through its closing brace. This
checks whether a reader already gets pointed to both locations. It does
not require the same matched span. All rows except the first are Laravel.

| Sites | Pass | Body tokens | Exact | Review |
| --- | --- | ---: | ---: | --- |
| Symfony `MapInputValueResolver` 108 and 131 | Variables | 210 | 105 | Already linked. Argument and option resolution share a conversion sequence. |
| `DynamoDbStore` 280 and 327 | Literals | 148 | 113 | Already linked. The increment and decrement operators are embedded in strings. |
| Query `Builder` 1968 and 2020 | Literals | 104 | — | Compare. Day and month use different format codes and labels around shared value preparation. Keep the public entry points. |
| Eloquent `Builder` 279 and 308 | Names | 131 | — | Withhold. Inclusion and exclusion deliberately reverse the predicate. |
| `OptimizeClearCommand`, `OptimizeCommand` and `ReloadCommand` 33 | Names | 132 | — | Compare. The task providers and messages differ. The task execution loop is worth reviewing together. |
| `InteractsWithDatabase` 157 and 205 | Names | 179 | — | Withhold. Opposite assertions select different constraints and recursive calls. |
| `Route` 1171 and 1232 | Names | 169 | — | Withhold. The reflected attribute determines whether middleware is included or excluded. |
| `AsPivot` 318 and `MorphPivot` 163 | Insertion | 103 and 116 | 107 | Already linked. The extra 13 tokens add a relationship condition. |

These are single-reviewer judgments about navigation value. No independent
labels or exhaustive list of missed pairs exist. The sample cannot estimate
precision or recall. The probe has no scope or binding model. It can equate
superglobals with locals, mask meaning in strings and miss reordered code.
Several edits together can defeat both strategies. The insertion search
is quadratic within an edge bucket and the probe retains complete token
keys in memory. Keep it on bounded research inputs.

## Reproduce

Used PHP 8.5.11, Python 3.12 and Briarpatch at `b43cc7c`. Use the following
installed source trees without local changes. Scan each separately and
keep the JSON outside those trees. The probe skips symlinks, Blade files
and directories named `.git`, `vendor` or `node_modules`. A PHP parse
failure stops the run.

| Package | Version | Source revision | Root relative to package |
| --- | --- | --- | --- |
| laravel/framework | v13.46.0 | `7129f8a374a0fa604800440050edb827a3d9113e` | src |
| symfony/console | v8.2.2 | `a4d1531da6c392a76233dc52f6e3ab610f6dae20` | . |
| nikic/php-parser | v5.9.0 | `9e33da9553fe7786f0962b35f4e4ecf01be89def` | lib |
| nesbot/carbon | 3.17.0 | `05dde16e4a413e72ac500454b4890fb5e4c27057` | src |

From the Briarpatch repository, set `root` to one absolute source root
and use a release binary built with `cargo build --locked --release`.
The controls cover exact copies, repeated names, operator changes,
interpolation, anonymous functions, an inserted guard and a second edit.

```sh
python3 research/calibration/test_near_duplicates.py
binary="$PWD/target/release/briarpatch"
out=$(mktemp -d)
php -d memory_limit=512M research/calibration/near_duplicates.php "$root" 50 > "$out/near.json"
(cd "$root" && "$binary" --format json) > "$out/overview.json"
python3 - "$out/near.json" <<'PY'
import collections, json, sys
with open(sys.argv[1]) as source:
    data = json.load(source)
print(data["files"], data["bodies"])
for minimum in (50, 80, 100, 150):
    groups = [g for g in data["groups"] if g["sites"][0]["tokens"] >= minimum]
    print(minimum, len(groups), collections.Counter(g["mode"] for g in groups))
    if minimum == 100:
        for group in groups:
            print(group)
PY
```

For the overlap check, inspect `evidence` on the `duplication` findings
in `overview.json`. Check the declared ranges against the original source
before deciding whether a comparison helps.
