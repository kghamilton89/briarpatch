# M10 · PHP symbol resolution review

The [symbol report](../docs/symbols.md) meets the [M10 criteria](../ROADMAP.md)
for representative Composer, namespace, trait and inheritance lookups.
It preserves unresolved calls as evidence. This review does not establish
a false-positive rate for dead code detection.

## What changed during review

A call such as `call_user_func($fn)` already recorded the helper function,
but the report lost the potential use of `$fn`. We checked the same
[source directories and revisions](calibration/README.md#what-we-measured)
as the alpha calibration. The new report retains 159 additional callback
arguments across 2,166 PHP files. All 159 have no target.

| Source | PHP files | All callback arguments | Computed expressions | Computed method names |
| --- | ---: | ---: | ---: | ---: |
| BookStack app | 530 | 6 | 6 | 0 |
| Laravel src | 1,358 | 147 | 140 | 2 |
| Composer src | 278 | 36 | 6 | 5 |

The last two columns count the additions. Laravel's `Gate.php` line 695
passes a property to `call_user_func`. Composer's `ConfigCommand.php` line
931 supplies an array with a variable method name. Both are examples where
choosing a declaration would require more information.

## Checks against source

- **Composer.** We also scanned each package root so that the root manifest
  participated. All 2,155 matched production PSR-4 lookups had a declaration
  with the expected name at the reported path. There were 316 unmapped
  names. The two mapped names with no file belonged to Composer dependencies
  `composer/semver` and `composer/metadata-minifier`, absent from the source
  archive. A match alone cannot establish what an autoloader will execute.
- **Namespaces and traits.** In Laravel, `Gate.php` line 702 calls
  `Collection::times`. The import selects `Illuminate\\Support\\Collection`,
  which uses the trait defining `times` in `EnumeratesValues.php` line 171.
  BookStack's `LoginController.php` line 75 also resolves to the imported
  trait in `ThrottlesLogins.php` line 16.
- **Inheritance.** BookStack's `LdapSessionGuard.php` line 29 calls the
  parent constructor in `ExternalBaseSessionGuard.php` line 53. The child's
  own constructor does not capture the lookup.
- **Uncertainty.** The [integration tests](../tests/parse.rs) exercise
  conflicting trait providers, aliases, private parents, duplicate functions,
  namespace fallback, shadowed builtins and incomplete scans. Dynamic uses
  and unsupported framework conventions still limit any unused-code claim.

## Reproduce

From the repository root, follow the [calibration setup](calibration/README.md#reproduce)
through the three archive downloads. Keep the same shell so `corpus`
points to the extracted trees. The script compares two offline scans of
each directory and package root. To reproduce M10 counts it excludes the
`Closure::fromCallable` method and unpacked arguments added in M11.
The source checks above were manual.

```sh
cargo test --locked --test parse
cargo build --locked --release
export corpus
python3 - <<'PY'
from collections import Counter
import json, os, subprocess

def scan(path):
    cmd = ["target/release/briarpatch", "parse", path, "--symbols"]
    data = subprocess.check_output(cmd, env={"PATH": ""})
    assert data == subprocess.check_output(cmd, env={"PATH": ""})
    report = json.loads(data)
    assert not report["errors"]
    return report

for project, source in [("bookstack", "app"), ("laravel", "src"), ("composer", "src")]:
    root = os.path.join(os.environ["corpus"], project)
    app = scan(os.path.join(root, source))
    callbacks = [s for s in app.get("callback_arguments", [])
                 if s["builtin"] != "Closure::fromCallable" and s["form"] != "unpack"]
    expressions = [s for s in callbacks if s["kind"] == "dynamic"]
    computed = [s for s in callbacks if s["kind"] == "method" and s["name"] is None]
    assert all("target" not in s and "method" not in s for s in expressions + computed)
    assert all(s["status"] == "dynamic" for s in computed)
    print(project, app["parsed"], len(callbacks), len(expressions), len(computed))

    package = scan(root)
    declared = {(s["name"], s["path"]) for s in package["symbols"]}
    statuses = Counter()
    for name, modes in package["psr4"].items():
        lookup = modes["production"]
        statuses[lookup["status"]] += 1
        if lookup["status"] == "matched":
            assert (name, lookup["path"]) in declared
    print(project, statuses)
PY
```
