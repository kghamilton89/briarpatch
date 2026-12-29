# PHP type relationships

Use this diagnostic to inspect which declarations Briarpatch can match
within the selected project. It needs no configuration file or PHP runtime.
It follows [project discovery](../README.md#check-project-discovery-and-parsing)
and never loads application code.

## Example

Save this as `Example.php` in an otherwise empty directory.

```php
<?php
namespace App;
use Library\Document as Base;
class Invoice extends Base implements Printable {}
interface Printable {}
namespace Library;
class Document {}
```

Run `briarpatch parse <directory> --symbols`. In the JSON report,
`symbols[0]` is `App\Invoice`. Its first relation expands the alias
`Base` to `Library\Document` and points to `symbols[2]`. The second
points to `App\Printable` at `symbols[1]`. Both declarations occur
after their use.

## Reading the report

The [JSON envelope](ci.md#json-report) includes a `symbols` array ordered
by project-relative path and source location. Each entry gives the
declaration's `path`, `line`, `column`, `kind`, `name` and `relations`.
Lines and UTF-8 byte columns start at one. Named classes, interfaces,
traits and enums point to the identifier. Anonymous classes have a null
name and point to the expression. They can refer to named types.

Each direct relation has a kind (`extends`, `implements` or trait `uses`),
the name's line and column in the declaring file, its expanded name and
a status. Lookup ignores ASCII case. Names omit the leading backslash.

| Status | Meaning |
| --- | --- |
| `unique` | One declaration has that name and the expected kind. `target` is its zero-based index in this report's `symbols` array. |
| `not_indexed` | No declaration in the scan has that name. Built-in PHP types and external dependencies commonly appear here. |
| `ambiguous` | More than one declaration has that name. `candidates` gives the count. |
| `incompatible` | A single declaration matched the name but has the wrong kind, such as a class where an interface is expected. |
| `unresolved` | No ordinary qualified name could be established. The name is null. |
| `incomplete` | At least one scan error prevented reliable matching. |

Only `unique` carries a target. Do not persist these indices across scans.
Exit 0 means the scan completed. Unmatched names are informational. On an
incomplete scan the command exits 2 and reports errors alongside declarations
from successful files. A failed output write also exits 2.

## Composer PSR-4 lookups

Run `briarpatch parse <directory> --symbols` at the package root. If
`composer.json` contains [PSR-4 mappings](https://getcomposer.org/doc/04-schema.md#psr-4),
the JSON includes a `psr4` object keyed by the exact expanded names of
declarations and direct references. Anonymous classes have no lookup key.

For example, save this as `composer.json` alongside a `src` directory.

```json
{
  "autoload": {"psr-4": {"App\\": "src/"}},
  "autoload-dev": {"psr-4": {"App\\Tests\\": "tests/"}}
}
```

With `<?php namespace App; class Invoice {}` in `src/Invoice.php`,
`psr4["App\\Invoice"].production` has status `matched`, prefix `App\`
and path `src/Invoice.php`. A class `App\Tests\Stub` in `tests/Stub.php`
alone gives `not_found` in production and `matched` in development.

- `production` uses the root package's `autoload.psr-4`. When there are
  development mappings, `development` includes `autoload-dev.psr-4` too.
- Search the longest matching namespace prefix first. Try each directory
  in order, appending development directories after production directories
  for the same prefix. Then try shorter prefixes and finally the empty
  prefix. An empty directory string means the project root.
- [PSR-4 spelling](https://www.php-fig.org/psr/psr-4/) is case-sensitive.
  The first file selected by the mapping may disagree with the declaration
  index. A file match never overrides an ambiguous relation.

| Status | Meaning |
| --- | --- |
| `matched` | The selected path declares the exact name. |
| `mismatch` | The selected file lacks that exact declaration. Search stops here. |
| `not_found` | A mapping applied but no matching path was found in the scan. |
| `unmapped` | No directory applies to this name. |
| `ignored` | A skipped path, including a symlink, prevents a reliable selection. |
| `unsupported_path` | A directory uses a parent component, absolute path or colon. Its contents are unknown. |

The scanner treats both slash styles as separators. It uses only paths
already discovered under the root. A missing manifest or absent mappings
leave the report unchanged. Malformed JSON, invalid PSR-4 entries and a
symlinked or unreadable manifest cause an incomplete symbol report and
exit 2. Incomplete scans omit the entire lookup table. Plain parsing and
function checks do not read this file.

## Scope

Conditional declarations count as candidates even if their branch might
never run. The PSR-4 view excludes dependency manifests, generated and
explicit classmaps, PSR-0 and file includes. It does not evaluate runtime
aliases, method dispatch, trait adaptations, dynamic calls or transitive
inheritance. A unique match alone cannot establish that the code runs.
No declaration is classified as unused.
