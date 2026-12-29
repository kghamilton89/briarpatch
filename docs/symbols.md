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

## Scope

Conditional declarations count as candidates even if their branch might
never run. This view does not evaluate Composer autoloading, runtime aliases,
method dispatch, trait adaptations, dynamic calls or transitive inheritance.
A unique match alone cannot establish that the code runs. No declaration
is classified as unused.
