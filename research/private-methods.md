# M11 · Private method review

The [first diagnostic](../docs/symbols.md#private-method-review) asks which
private methods have a recognised reference. It makes no claim about which
code runs.

## Labelled cases

The [fixture](../tests/fixtures/private-methods.php) covers 15 methods.

| Expected use | Referenced | Uncertain | No reference found |
| --- | ---: | ---: | ---: |
| Six direct or callable references | 6 | 0 | 0 |
| Six indirect or uncertain uses | 0 | 6 | 0 |
| Three unused methods | 0 | 1 | 2 |

Both review candidates are unused. A call to `Other::discarded` does
not hide `Formatter::discarded`. The one miss is `Coincidence::archive`.
The class returns the unrelated string `'archive'`. Ignoring such strings
would also risk missing a callback name passed through a variable.

## Paths through private callers

The [path tests](../tests/parse.rs) cover a self-call and a chain leading
into a cycle. The first scan finds no entry path to any of them. Adding
one call from a public method gives the four linked methods an entry path
while leaving the separate self-call isolated.

An attribute on a method in a second cycle makes that cycle and its
downstream helpers uncertain. A protected caller gives one shared helper
an entry path even though another caller remains uncertain.

## Public source check

On the [pinned projects](calibration/README.md#what-we-measured), the M10
resolver found references for 364 of 365 eligible methods. The remaining
method, [Composer's `formatHtml`](https://github.com/composer/composer/blob/3e38919bc9a2c3c026f2151b5e56d04084ce8f0b/src/Composer/Console/HtmlOutputFormatter.php#L74-L80),
is passed to `Closure::fromCallable`. Recognising that callback leaves all
365 referenced across BookStack (7), Laravel (26) and Composer (332).
Of those, 113 have at least one private caller in the same class,
including self-calls. All 365 have a possible entry path. This sample
has no independently labelled unused methods, so it cannot measure
how many we missed.

## Reproduce

Follow the [calibration setup](calibration/README.md#reproduce) through
the archive downloads. Run from the repository root in the same shell.

```sh
cargo test --locked --test parse private_
cargo build --locked --release
export corpus
python3 - <<'PY'
from collections import Counter
import json, os, subprocess

for path in ("bookstack/app", "laravel/src", "composer/src"):
    source = os.path.join(os.environ["corpus"], path)
    cmd = ["target/release/briarpatch", "parse", source, "--symbols"]
    report = json.loads(subprocess.check_output(cmd))
    reviews = [m["private_review"] for t in report["symbols"]
               for m in t.get("methods", []) if "private_review" in m]
    print(path, Counter(r.get("reachability", r["status"]) for r in reviews),
          sum("private_callers" in r for r in reviews), "with private callers")
PY
```
