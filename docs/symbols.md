# PHP type relationships

Use this diagnostic to inspect which declarations Briarpatch can match
within the selected project. It needs no configuration file or PHP runtime.
It follows [project discovery](reference.md#check-project-discovery-and-parsing)
and never loads application code.

**Using beta.2?** The [parent file hints](#when-a-parent-class-is-unavailable),
[Laravel route advisories](#laravel-controller-actions),
[named static calls](#missing-named-static-references),
[`parent::` checks](#missing-parent-references) and checks for
[`self::` in abstract classes](#missing-self-references) described below
require beta.3 or later.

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
Lines and source byte columns start at one. Named classes, interfaces,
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

## Class references

Suppose `src/Invoice.php` contains `<?php namespace App; class Invoice {}`
and `run.php` imports the class under a shorter name.

```php
<?php
use App\Invoice as Bill;
new Bill();
```

Run `briarpatch parse . --symbols` in that two-file project. The
`class_references` array contains one entry.

```json
{"path":"run.php","kind":"new","name":"App\\Invoice","line":3,"column":5,"status":"unique","target":0}
```

The location points to `Bill` after `new`. Follow `symbols[0].path` to
`src/Invoice.php`. An import alone creates no reference. The array is
omitted when empty. Inheritance and trait use stay in `symbols[].relations`.

The report covers `new`, `instanceof`, `static_call`, `static_callable`,
`static_property`, `class_name` (`::class`), `class_constant`, `type_hint`,
`attribute` and `catch`. It uses the statuses above. For `new` and
`attribute` the declaration must be a class. Other sites match by name
alone. A match does not establish that the referenced code runs or that
the operation is legal in PHP.

A dynamic class such as `new $type()` has no target. A dynamic member
such as `Bill::$method()` still names a class. For an inherited method,
the class reference can point to the child while method lookup points
to its parent. Incomplete scans retain the sites and withhold all targets.

## Method lookup

Try this in a separate directory and run `briarpatch parse <directory> --symbols`.

```php
<?php
class Base {
    public static function label() { return 'base'; }
}
trait Labels {
    public static function label() { return 'trait'; }
}
class Item extends Base {
    use Labels;
    public static function previous() { return parent::label(); }
}
Item::label();
```

Each type with declared methods has a `methods` array in source order. Each
entry gives the name, line, byte column, visibility, `is_static` and `has_body`.
When present, the top-level `static_calls` array lists calls written with
`::` in path and method-token order. The first call above, `parent::label()`,
points to `symbols[0].methods[0]` in `Base`. The second, `Item::label()`,
points to `symbols[1].methods[0]` in `Labels`.

Named receivers use the expanded class name. For `self` and `parent`,
`receiver.scope` records the enclosing type name when available. Search
starts at that type for `self` and its direct parent for `parent`. Lookup
ignores ASCII case and follows [PHP method precedence](https://www.php.net/manual/en/language.oop5.traits.php#language.oop5.traits.precedence)
through local declarations, nested traits and parent classes. A class
using `as` or `insteadof` has `trait_adaptations: true`.

A braced string literal such as `$this->{'save'}()` or `self::{'boot'}()`
supplies an exact method name. The same lookup applies to first-class
references such as `$this->{'save'}(...)`. A variable or concatenation
inside the braces leaves the name unknown.

| Call status | Meaning |
| --- | --- |
| `candidate` | `target` indexes `symbols` and `method` indexes that type's `methods`. |
| `dynamic` | Late-bound `static`, a computed receiver or a computed method name. |
| `unknown_scope` | No named class or enum context, including `self` in a trait or anonymous class. |
| `not_indexed` | The named starting type is outside the index. |
| `ambiguous` | Duplicate types, duplicate methods or conflicting trait implementations. |
| `unresolved_relation` | A required parent or trait link lacks a unique compatible target. |
| `trait_adaptation` | A trait rule could not be applied reliably, such as a qualifier with no matching import. |
| `no_body` | An abstract declaration prevents a confident match. |
| `private_parent` | A private method cannot be inherited by this child. |
| `limit_reached` | The search exceeded 128 type visits, including repeated visits in cycles. |
| `not_found` | No ordinary declaration matched along the inspected paths. |
| `incomplete` | A scan error withheld all targets. |

Only `candidate` carries indices. The report does not check whether the
caller has access, whether a static invocation is legal or whether magic
methods handle a missing name. See [first-class callable references](#first-class-callable-references)
for expressions such as `Item::label(...)`.

## When a parent class is unavailable

For parents installed by Composer, try [review with dependencies](reference.md#check-methods-inherited-from-composer-packages).

If several calls depend on a parent class outside the scan, `briarpatch review .`
can point you to the file to check first. For example, a controller that extends
`Base` and loads it with `require_once __DIR__ . '/Base.php'` might produce
one advisory for six calls.

```text
Controller.php:2:1: Check required file Base.php. Parent Base was not indexed (6 unresolved method references).
```

Check the path and whether the file is generated before the scan. The hint
requires a file-level `require` or `require_once` in the file declaring the
subclass, with one [unindexed path](#file-includes) anchored to `__DIR__`
whose PHP filename matches the parent's short name. The filename is a clue.
The method may still be inherited at runtime. The advisory leaves the exit
code unchanged.

## Missing named static references

After renaming a static method, run `briarpatch review .` to find callers
in other files. Given `use Billing\Invoice as Bill;`, the report points
to `save` in `Bill::save()` or `Bill::save(...)` and names
`Billing\Invoice::save`. The same check works inside closures because
the imported name stays fixed.

Briarpatch needs one matching class or enum and a complete lookup through
its parents and traits. It skips computed names and calls that
`__callStatic` might handle. A warning means no declaration was found.
Check version guards before changing the caller.

An instance handler (`__call`) can handle `Bill::save()` when the current
object is a `Bill`. Review can still flag the missing method inside a
named function, a static method or an unrelated class. When the object
could be compatible, review stays quiet. This includes calls in closures
that can be rebound and files that can be included from a method.

If you remove `Status::fromLabel()` from an enum, review can point you to
calls that still use it. It recognises `cases()` on every enum and `from()`
and `tryFrom()` on enums backed by `int` or `string`. On an enum without
backing values, `from()` needs a declaration of its own.

For example, if `PaymentFailed` extends `\RuntimeException`, review can flag
a removed `PaymentFailed::declined()` factory while recognising inherited
methods such as `getMessage()`. This works for subclasses of PHP's
`Exception`, `ErrorException` and SPL exceptions.

For a class that extends `stdClass`, dynamic properties cannot supply a
missing method. If your class extends `php_user_filter`, review recognises
the inherited `filter`, `onCreate` and `onClose` methods.

Review also recognises methods inherited from `DateTime`, `DateTimeImmutable`
and `DateTimeZone`. For example, a `DateTime` subclass inherits
`createFromImmutable()` while a `DateTimeImmutable` subclass inherits
`createFromMutable()`. Review accepts methods available in any PHP version
from 8.0 through 8.5, even if your project targets an older version.
The symbol report still shows `unresolved_relation` when lookup reaches
a built-in outside the scan.

## Missing self references

Run `briarpatch review .` after a rename. For example, a class can still
call `self::format()` after the method became `render()`.

```php
<?php
class Receipt {
    public function printTotal() {
        return self::format();
    }
    private static function render() { return 'total'; }
}
```

The review points to `format` on line 4. Check whether the caller should
use `render`. A missing reference can explain why a new method appears
unused. It can also surface when a dynamic callback makes the new method's
usage uncertain.

This covers literal `self::name()` calls and `self::name(...)` callable
references inside methods of concrete classes and enums. In abstract
classes, review checks these references only inside static methods.
There, `self::` uses the declaring class even when a subclass defines a
method with the same name. Late-bound `static::` calls stay out of this
check.

Lookup must find no declaration for the name, `__call` or `__callStatic`
across the class, its parents and its traits. Closures can change scope,
so their references stay out of this list. Check conditional code and generated methods before
acting. The review cannot tell whether the line runs.

## Missing parent references

After a change to a base class, check calls such as `parent::save()`
and first-class callables such as `parent::save(...)`. Even if the child
defines `save`, lookup starts at its parent. The report names that parent
and points to the call in the child.

Briarpatch skips the warning when it cannot follow the inheritance chain
or when the child or an ancestor might handle the call through `__call`
or `__callStatic`. The same closure and abstract class limits apply as
for [`self::`](#missing-self-references).

## Missing instance references

The same review checks `$this->name()`, `$this?->name()` and first-class
callables such as `$this->name(...)`. A subclass could supply the method.
Briarpatch skips classes with a known subclass and requires either a
`final` class or a direct construction such as `new Receipt()` or
`new self()` in the scan. Enums are always final. The same lookup and
closure limits apply.

```php
<?php
final class Receipt {
    public function printTotal() {
        return $this->format();
    }
    private function render() { return 'total'; }
}
```

Here the review points to `format` on line 4. Check for an optional hook
or a subclass outside the scan before changing the caller.

### Locally constructed objects

**Requires beta.4 or later.** In a named function or method, review can
flag a missing method on an object assigned directly to a local variable.

```php
<?php
class User {}
function loadUser() {
    $user = new User();
    return $user->getDb()->prepare();
}
```

The warning points to `getDb` on line 5. The return type is unknown,
so review makes no claim about `prepare`. The check also covers `?->`
and first-class callables. An unresolved parent or a magic handler
can suppress the warning.

The assignment must be a standalone statement in the outer function
body and precede the call. Conditional assignments, reassignment, a
possible reference escape or a computed class name leave the variable
dynamic. The check skips parameters, file scope and assignments inside
closures.

### Literal callback arrays

After renaming a method, check for old names passed as strings to
[callback parameters](#string-and-array-callbacks).

```php
<?php
final class Formatter {
    public function labels($rows) {
        return array_map([$this, 'format'], $rows);
    }
    private function render($row) { return trim($row); }
}
```

Here `review` points to the opening bracket on line 4. Check whether
`format` should be `render`. The same check covers current class callbacks
such as `[self::class, 'format']`. The receiver and magic method checks
above still apply.

The array must appear directly in a recognised callback position inside
a method. Stored arrays, computed method names and callbacks inside
closures stay out of these warnings. A project function that overrides
a builtin in the current namespace also suppresses the warning.

### Callbacks on a private static instance

A renamed method can leave an old name inside a callback array.

```php
<?php
final class Listener {
    private static $one;
    public static function register() {
        if (self::$one === null) { self::$one = new self(); }
        return \Closure::fromCallable([self::$one, 'listen']);
    }
    private function receive() {}
}
```

Here `briarpatch review .` points to the array on line 6. Check whether
`listen` should be `receive`. The symbols report identifies a
`static_instance` receiver with class `name` and `property`.

This check covers a literal pair passed to `Closure::fromCallable` in a
final class. Briarpatch looks for an earlier assignment of `new self()`
to the private static property in the same method. Another possible
write or reference alias anywhere in the class can prevent the match.
The warning has the same magic method safeguards as a direct call.
It cannot establish which branch ran or whether the property was set.

## Trait conflicts and aliases

Consider two traits that both provide `label`. Save this as a separate
example and run `briarpatch parse <directory> --symbols`.

```php
<?php
trait ShortLabel { public static function label() { return 'ID'; } }
trait LongLabel { public static function label() { return 'Identifier'; } }
class Field {
    use ShortLabel, LongLabel {
        ShortLabel::label insteadof LongLabel;
        LongLabel::label as fullLabel;
    }
}
Field::label();
Field::fullLabel();
```

The first call points to `ShortLabel::label`. The second points to the
original `LongLabel::label` declaration. Following [PHP's trait rules](https://www.php.net/manual/en/language.oop5.traits.php),
`insteadof` removes only the named alternatives and `as` adds a name.
A third conflicting implementation would keep `Field::label()` ambiguous.

The importing type's `adaptations` array records each rule's line, byte
column and expanded trait names. An unqualified alias requires a single
matching provider. A visibility change such as `label as private` affects
the original import, while `label as private copy` affects only the alias.
The candidate reports `visibility_override` in either case. The source
method keeps its declared visibility. The report records `as final` but
does not check whether an override is legal.

## Instance calls

Run `briarpatch parse <directory> --symbols` with this example in its own directory.

```php
<?php
class Invoice {
    public function send() { $this->prepare(); }
    private function prepare() {}
}
(new Invoice())->send();
$invoice?->send();
```

The `instance_calls` array appears when a file contains an invocation with
`->` or `?->`. Each entry includes the `operator` and uses the same source
locations, statuses and candidate indices as [scoped calls](#method-lookup).
In this example, the first call points to `Invoice::prepare` and the second
to `Invoice::send`. The third keeps the name `send` with status `dynamic`.
The scanner has no evidence here about the type of `$invoice`.

- `$this` uses the enclosing named class or enum in an instance method,
  including its non-static closures. Trait bodies, anonymous classes,
  static closures and closures [bound to a different class](#json-evidence)
  leave the receiver scope uncertain.
- A directly constructed named class or `new self` uses the class name
  at that location. `new static`, `new parent` and computed class names
  remain dynamic.
- For `function notify(Invoice $item) { $item->send(); }`, the receiver
  has kind `parameter` and name `Invoice` in the global namespace. The name
  expands imports and namespaces. The lookup also handles `?Invoice`,
  nullsafe calls and first-class method references such as `$item->send(...)`.
- The parameter must have a single named type and be passed by value.
  Reassignment anywhere in the body, passing the variable as an argument
  or capturing it by reference can invalidate the type. The check leaves
  those calls dynamic. Nested functions use their own parameter declarations.
- For `$this->bill->send()`, Briarpatch checks the enclosing named class
  for a property such as `private Invoice $bill` or a constructor parameter
  such as `private readonly Invoice $bill`. The receiver has kind `property`
  and the expanded type name. A single named type can be nullable.
  Property names are case-sensitive.
- The property must be declared directly in the class and accessed through
  `$this` in an instance context. Inherited properties, hooks, static properties,
  by-reference promotion and computed property names stay dynamic.
- A [locally constructed object](#locally-constructed-objects) has kind
  `local` and the expanded class name in builds after beta.3.
- Other variables, nested properties and factory results stay dynamic. For
  `$item->service()->run()`, the parameter type only applies to `service`.
  A computed method name is reported as null.
- A candidate describes a possible declaration. Subclasses can override
  methods, closures can be rebound and a nullsafe call may never run.

### Direct Laravel container calls

Development builds after beta.4 can link a direct call such as
`app(Invoice::class)->send()` or `resolve(Invoice::class)?->send()` to
a possible declaration. Run `briarpatch parse . --symbols` in a project
that requires `laravel/framework` in Composer.

Look for `instance_calls[].container_candidate`. Its `helper` is `app` or
`resolve`, and `requested` is the expanded class name. Follow `target` and
`method` inside that object to `symbols[target].methods[method]`. The
declaring type may be a parent or trait. The outer call stays `dynamic`
because the container can return another implementation. These links do
not affect reachability, unused-code findings or missing-method review.

A link requires a single positional named class constant, a literal method
name and a unique public instance method with a body. Briarpatch checks
imports and competing helper declarations across the scan. It omits the
link for incomplete scans, interfaces, `self::class`, service strings and
first-class callable references. Only the first call in a chain can use
this evidence.

### Laravel services assigned to local variables

In development builds after beta.4, the same `container_candidate` field
can appear on a call through a local variable.

```php
<?php
function sendInvoice() {
    $invoice = app(Invoice::class);
    $invoice->send();
}
```

The assignment must be a standalone statement in the outer body of a
named function or method. Briarpatch checks the entire body. Reassignment,
passing the variable as an argument or capturing it by reference can
suppress the link even for earlier calls. Conditional assignments,
parameters, file scope and assignments inside closures are excluded.
The method location points to `send`. The receiver stays `dynamic`.

## First-class callable references

PHP's [first-class callable syntax](https://www.php.net/manual/en/functions.first_class_callable_syntax.php)
creates a closure. Save this example in its own directory.

```php
<?php
namespace App;
function formatLabel($value) { return trim($value); }
class Label {
    static function printLabel($value) { echo $value; }
}
$format = formatLabel(...);
$print = Label::printLabel(...);
$values = ['Invoice'];
Label::printLabel(...$values);
```

The assignments to `$format` and `$print` create closures. They appear in
`callable_references`. Only the last line invokes `printLabel` with
unpacked arguments and appears in `static_calls`.

- A `function` reference lists possible `names` in PHP's
  [lookup order](https://www.php.net/manual/en/language.namespaces.fallback.php).
  Here `App\formatLabel` is `unique` with `target` 0 in the separate
  `functions` array. The global fallback `formatLabel` is `not_indexed`.
  An imported or fully qualified function has one lookup. Duplicate
  declarations yield `ambiguous` with a count. Each lookup describes
  declarations found on disk, regardless of which files PHP loads.
- A `scoped_method` or `instance_method` uses the same lookup as a
  method call. In this example the saved method and the invocation
  both point to `symbols[0].methods[0]`.
- A computed callable such as `$callback(...)` has kind `dynamic` and
  no target. See [string and array callbacks](#string-and-array-callbacks)
  for arguments to selected PHP builtins.

Both new arrays are omitted when empty. Named functions include the
path and position of the declared name. An incomplete scan retains
the evidence but withholds all targets.

## String and array callbacks

PHP accepts [callbacks](https://www.php.net/manual/en/language.types.callable.php)
as strings and arrays. Save this example in its own directory.

```php
<?php
namespace App;
use App\Label as Printer;
class Label {
    public static function clean($value) { return trim($value); }
}
function valid($value) { return $value !== ''; }
$rows = [' one ', ''];
$rows = array_map([Printer::class, 'clean'], $rows);
$rows = array_filter($rows, 'App\valid');
$data = ['Printer', 'clean'];
```

The optional `callback_arguments` array contains two entries. The first
points to `symbols[0].methods[0]` because `Printer::class` expands to
`App\Label`. The second points to `functions[0]`. PHP uses the name
inside the string [as written](https://www.php.net/manual/en/language.namespaces.dynamic.php),
so `'valid'` alone would look for a global function. The assignment to
`$data` produces no entry.

In `namespace Csv;`, `array_map(__NAMESPACE__ . '\escape', $rows)`
points to `Csv\escape`. The report keeps `form` as `expression`.
The suffix supplies the backslash. Imports do not change the result.
A variable suffix stays dynamic. Storing the same name as data only
gives a [possible name](#named-function-review) unless the scan can
also link it to a callback argument.

| Callback position | Supported builtins |
| --- | --- |
| First | [`Closure::fromCallable`](https://www.php.net/manual/en/closure.fromcallable.php), `array_map`, `call_user_func`, `call_user_func_array`, `register_shutdown_function` |
| Second | `array_filter`, `array_reduce`, `array_walk`, `array_walk_recursive`, `preg_replace_callback`, `uasort`, `uksort`, `usort` |

- A named `callback:` argument works in any order. Each entry gives the
  `builtin`, `form` (`string`, `array`, `expression` or `unpack`), `kind` (`function`,
  `method` or `dynamic`), path and position of the argument value.
  Function and method targets use the same indices and statuses as
  first-class references.
- `namespace_candidate` records a possible local function PHP checks before
  falling back to the builtin. A complete scan skips this interpretation
  when it finds a declaration of that local function.
- Supported values include `'ClassName::method'`, `[$this, 'method']`
  and `[$this->bill, 'send']` for a [typed property](#instance-calls).
  In a named class, `[__CLASS__, 'keep']` looks up `keep` on that class.
  Inside a trait, [`__CLASS__`](https://www.php.net/manual/en/language.constants.magic.php)
  depends on the consuming class, so the callback has `unknown_scope`.
  In a two-item array the receiver goes at index 0 and the method at
  index 1. Literal keys work in either order, including numeric strings
  such as `[1 => 'save', '0' => $this]`. An unknown receiver stays dynamic.
  For a computed method such as `[$this, $name]`, the entry keeps the
  receiver, sets `name` to null and reports `status` as `dynamic` on a
  complete scan.
- For `call_user_func($ok ? [$this, 'accept'] : [$this, 'reject'])`,
  both methods count as possible calls. Each entry points to its own
  branch. In `$handler ?: 'trim'`, the first branch stays dynamic and
  the second names `trim`. Briarpatch never evaluates the condition.
- A local variable keeps `form` set to `expression` at the argument's
  position. For example, after `$handler = [$this, 'clean'];`,
  `array_map($handler, $rows)` can point to `clean`. This works for
  literal names and method pairs passed directly to supported builtins.
  If you reuse `$handler` for another `array_map`, each call gets the most
  recent assignment. In a named function or method, all assignments
  must be in the same block, which can be a branch or loop. Each
  assigned expression must fit in 512 source bytes.
- Calls can be in deeper branches. A call before the first assignment
  or outside the assigning block keeps the variable `dynamic` throughout
  the function or method. So does a write in another block, a reference
  capture or passing the variable to an unknown function. This lookup
  skips assignments at file scope and inside closures.
  Repeated uses must share the same namespace fallback. Computed method
  names and assignments inside conditions stay unresolved.
- If [argument unpacking](https://www.php.net/manual/en/functions.arguments.php)
  could supply the callback, `form` is `unpack`. The location points to the
  first such expression. An explicit `callback:` after it takes precedence.
  Arrays with spreads, unresolved keys or more than two items with
  explicit keys keep `form` as `array`. The latter may overwrite earlier
  values. These uncertain cases have kind `dynamic` and no target.
- The scan skips null and inline closures. First-class callable creation
  remains in `callable_references`.

### Callback tables

For `call_user_func($this->handlers[$key])`, the runtime key is unknown.
The report keeps the `dynamic` entry. If a method in the same class
assigns `$this->handlers['save'] = [$this, 'save'];`, a second entry
shows `save` as a possible target. Its `line` and `column` point to the
argument. Its `table_entry` gives the line and column of the stored pair.

This also works for local arrays and positional columns such as
`$rows[$key][1]` copied into a property. A method can have an entry path
even when the current configuration never selects it. The scan lists up to
64 distinct targets per table or column and adds at most 4,096 links per file.

For a private `array` property, Briarpatch can sometimes rule out unrelated
methods. Suppose the only entries are `[$this, 'save']` and `[$this, 'load']`.
A call to `\call_user_func($this->handlers[$key])` still has a dynamic key,
but that call alone no longer shields an unused `preview` method from review.

This applies to direct calls to the global `call_user_func` and
`call_user_func_array` builtins. All observed writes must supply literal
pairs, reset the array or copy a column of literal pairs from a stable
local array. Passing the table to other code, changing it through a
reference or accessing it from an imported trait restores uncertainty.
Runtime changes through reflection or deserialisation can escape the
scan. Check the possible callers before removing a method.

## Function calls

Run `briarpatch parse <directory> --symbols` with this example in its own directory.

```php
<?php
namespace Library;
function clean($value) { return trim($value); }

namespace App;
use function Library\clean as tidy;
function label($value) { return tidy($value); }

$format = label(...);
$format(label(' Invoice '));
```

The optional `function_calls` array lists each call with its path and the
line and column where the callee starts. Here it contains four entries.

| Expression | What the report shows |
| --- | --- |
| `trim($value)` | Neither `Library\trim` nor `trim` is indexed. PHP builtins live outside this source scan. |
| `tidy($value)` | The import expands to `Library\clean`, with `target` 0 in `functions`. |
| `$format(label(' Invoice '))` | A `dynamic` call. Direct variable calls stay unresolved. |
| `label(' Invoice ')` | `App\label` points to `functions[1]`. The global fallback `label` is `not_indexed`. |

For a call with kind `function`, read `names` in
[PHP lookup order](https://www.php.net/manual/en/language.namespaces.rules.php).
Each name has its own status. A unique match identifies one declaration
in the scan. Duplicate names are `ambiguous` and an incomplete scan
withholds all targets. The assignment `$format = label(...)` appears
only in [first-class callable references](#first-class-callable-references).

## Reflection

The optional `reflected_methods` array records lookups such as
`new ReflectionMethod($this, $method)` and
`(new ReflectionClass(Service::class))->getMethod('run')`. Inline
`ReflectionObject` works too. Each entry gives the source path, line,
column, class and method name. A computed name is null.

[PHP reflection](https://www.php.net/manual/en/reflectionmethod.invoke.php)
can inspect a method or invoke it. A lookup alone leaves a matching private
method uncertain with reason `reflection`. If the name is unknown, the
hint covers the inspected class. A separate entry path still takes priority.

An inline call such as `(new ReflectionClass(Service::class))->getMethods()`
also records a null name. It can expose any private method in the class.
Briarpatch skips this hint for `ReflectionMethod::IS_PUBLIC`,
`ReflectionMethod::IS_PROTECTED` or a bitwise OR of those two flags.
Other filters stay conservative. For example, a static method can also
be private. See the [paired examples](../research/private-methods.md#listing-methods-through-reflection).

You can also store a `ReflectionClass` or `ReflectionObject` in a local
variable and look up a method in the next statement.

```php
$reader = new ReflectionClass(Service::class);
$reader->getMethod('run')->invoke($service);
```

The report points to the lookup on the second line. It needs a class it
can identify, even for a lookup in another file. It resolves class imports
and recognises literal runtime class names. It also follows consecutive
local copies such as `$copy = $reader;` followed by a lookup on `$copy`.
Other intervening statements or an unknown object can hide the lookup.

### Calls through wrappers

When reviewing a private method, check any “Possible reflection wrapper”
location shown by `--private-methods`. For example, a test may call
`$probe->refresh()` right after `$probe = Access::wrap($service)`.
The call could reach a private `refresh` on the service. Check which
object the test passed in and how the wrapper handles the method name.

On a complete scan, `--symbols` lists these leads in the optional
`possible_wrapper_calls` array. Each gives the wrapper class, method
name, path, line and column. The optional `argument_class` identifies
a class in the argument, for example `new Service()`. The text review
shows one lead per candidate, preferring a matching class over an
unknown one. The candidate stays on the list.

Include the wrapper source in the scan. Briarpatch checks a single
argument to a constructor or static factory, followed by a method call
in the chain or the next statement. As with reflectors, consecutive local
copies can lead to the call. Other intervening statements can hide it.

## File includes

Run `briarpatch parse <directory> --symbols` at the package root. The
`file_includes` array lists each `include`, `include_once`, `require` and
`require_once` in source order within each file. It is omitted when empty.

For example, save this as `public/index.php` beside a project-level
`bootstrap/app.php` containing `<?php`.

```php
<?php
require_once __DIR__ . '/../bootstrap/app.php';
```

The report includes this entry. The line and byte column point to the keyword.

```json
{
  "path": "public/index.php",
  "kind": "require_once",
  "line": 2,
  "column": 1,
  "status": "matched",
  "target": "bootstrap/app.php"
}
```

| Status | Meaning |
| --- | --- |
| `matched` | The path matches a parsed file. Only these entries give a project-relative `target`. |
| `not_indexed` | The path has no match in the scan. The file may exist outside the selected file types. |
| `ignored` | Discovery skipped the file or an ancestor, for example a symlink or `vendor`. |
| `unanchored` | A literal path lacks a `__DIR__` anchor. Search paths and the working directory can affect relative names. |
| `dynamic` | The expression uses a variable or another unsupported expression. |
| `unsupported_path` | The suffix falls outside the supported path rules. |
| `incomplete` | A scan error withheld all targets, including those in successfully parsed files. |

Briarpatch recognises `__DIR__` followed by one or more concatenated string
literals. The suffix must start with a forward slash and end in a file name.
Leading `../` components can ascend through known source directories within
the project. Ascending after descending into another directory could cross
a symlink. Such paths, backslashes, colons, NUL bytes, suffixes over 4,096
bytes and non-UTF-8 source paths stay unresolved. The scan never opens a file
because of an include expression.

A match describes a possible dependency. The statement may be conditional or
inside a function nobody calls. The named function review follows matched
includes from files Composer loads automatically, including development files.
It visits each file once even in a cycle. Other includes alone cannot establish
a startup path. An unresolved include cannot prove that a file is unused.

## File reachability

Save `<?php class Invoice {}` in `Invoice.php` and the following in
`public/index.php` in a new project.

```php
<?php
new Invoice();
```

Run `briarpatch parse . --symbols` at the project root. The
`file_reachability` object shows one shortest path from a possible
entry point to each file reached.

```json
{
  "Invoice.php": {
    "kind": "reference", "from": "public/index.php",
    "via": "class_reference", "line": 2, "column": 5
  },
  "public/index.php": {
    "kind": "entry_point", "reasons": ["web_convention"]
  }
}
```

Follow `from` back to an entry point. The line and byte column belong to
that source file. Each starting file lists the reasons it was selected.

| Reason | Evidence |
| --- | --- |
| `web_convention` | Exactly `index.php` or `public/index.php` relative to the scan root. This is a filename convention. |
| `php_command` | A parsed file has a recognised [PHP command header](#classmaps-and-explicit-files). |
| `composer_bin` | The root manifest lists this file in `bin`. |
| `composer_autoload` | Composer lists this file in `autoload.files`. |
| `composer_autoload_dev` | Only the development view lists this startup file. |
| `configured` | The project names this file in [`entry_points`](#configured-entry-points). |

A nonempty `bin` string or list adds `composer_bin` to the report. It
lists paths in manifest order using the same statuses as explicit files.
Only matches enter the trace. The manifest never expands file discovery.

The trace follows matched includes, unique class references and type
relations, candidate method calls, named function references, first-class
callables and recognised callbacks. It combines development and production
paths. A reference anywhere in a file counts, including inside a function
that never runs. The example above links the class by name even though
the script supplies no loader.

An empty object means no starting file was recognised. An incomplete scan
or a parsed path that cannot be represented in UTF-8 omits the object.
External callers, framework registration, custom entry points and dynamic
names can all hide uses. **A missing path is no reason to delete a file.**

See the [Laravel support matrix](laravel.md) for verified versions,
application examples and limits.

### Laravel authorization policies

Laravel can find a policy by the model's name. For example, when a file
refers to `App\Models\Album`, the trace can continue from `app/Models/Album.php`
to `app/Policies/AlbumPolicy.php`. The `laravel_policy` step points to the
model declaration. It shows a possible dependency. It cannot tell you
whether the application checked a permission.

Briarpatch checks concrete classes directly under `app/Models/` in a
complete Laravel symbol scan. The application namespace comes from the
single production PSR-4 mapping to `app/`. Both classes must be unique
and match their production paths. For `Album`, Briarpatch first looks
for `Models\Policies\AlbumPolicy` under that namespace, then
`Policies\AlbumPolicy`. A conflicting declaration in the closer namespace
stops the search.

An explicit choice takes priority. Briarpatch recognises the model's
`UsePolicy` attribute, `Gate::policy(...)` and the `$policies` array on
direct subclasses of Laravel's auth service provider. Explicit
`::class` references retain their ordinary paths. A reachable
`Gate::guessPolicyNamesUsing(...)` call or an unknown model key disables
name guessing across the scan. See the [policy study](../research/file-paths.md#laravel-authorization-policies).

Nested model directories, instance calls on a gate and custom resolution
at runtime are outside this convention. A matching filename alone never
makes a policy reachable.

### Laravel console commands

A command can run through Artisan even when the application never calls
it by name. In a complete `parse --symbols` scan, look for a
`laravel_command` step in `file_reachability`. Its location points to the
call that enables discovery.

| Source | Registration |
| --- | --- |
| `bootstrap/app.php` | `Illuminate\Foundation\Application::configure(...)` enables the default command directory. |
| `app/Console/Kernel.php` | A direct subclass of `Illuminate\Foundation\Console\Kernel` calls `$this->load(__DIR__.'/Commands')` directly in its `commands()` method. |

The source must itself be reachable. The root manifest must require
`laravel/framework` and map a single nonempty production PSR-4 namespace
to `app/`. For example, with `Site\` mapped to `app/`, the file
`app/Console/Commands/Admin/Sync.php` must declare
`Site\Console\Commands\Admin\Sync`. The class must be concrete, unambiguous
and extend `Illuminate\Console\Command` directly or through uniquely resolved
local classes that match their production mappings.

Traits and abstract bases can appear through ordinary class relationships.
The [command study](../research/file-paths.md#laravel-console-commands)
shows both cases. This convention assumes the standard application path
and command loader. Briarpatch does not evaluate custom container bindings,
computed directories or runtime changes to command discovery.

### Laravel provider files

In a complete `parse --symbols` scan with `laravel/framework` in the root
Composer `require` section, a reachable `bootstrap/app.php` can lead to
provider files. For example, given the application in the [route
example](#laravel-route-discovery), add `<?php return [AppProvider::class];`
to `bootstrap/providers.php` and `<?php class AppProvider {}` to
`AppProvider.php`. Follow `file_reachability` from the bootstrap file
through `laravel_providers` to the list, then through `class_reference`
to the provider.

| Bootstrap expression | Possible file | Trace step |
| --- | --- | --- |
| `Illuminate\Foundation\Application::configure(...)` | `bootstrap/providers.php` returning a list without explicit keys | `laravel_providers` |
| The same call or `new Illuminate\Foundation\Application(...)` | `config/app.php` returning an array with a top-level `'providers'` key | `laravel_config` |
| `new` with a uniquely resolved direct subclass of that application | The same application configuration, subject to the override below | `laravel_config` |

The location points to the `configure` method or the constructed class
name. Paths assume the scan root is the application base. A direct
subclass can override `configPath()` with one return expression combining
`$this->basePath`, literal path segments and `DIRECTORY_SEPARATOR`. The
parser also recognises a trailing `($path ? '/' . $path : $path)` when
`$path` defaults to an empty string. A dynamic override leaves the file
unknown even if `config/app.php` exists.

These are possible file loads. The trace follows references throughout
the file, including aliases and unused functions. It does not confirm
that Laravel invoked a particular provider. Runtime path changes,
cached configuration, package discovery and provider names stored only
as strings remain outside this model.

### Laravel route discovery

Run `briarpatch parse . --symbols` at the application root. The root
`composer.json` must list `laravel/framework` under `require`. The scan
must be complete and the target must match a parsed PHP file under
`routes/`. The filename alone never starts a trace.

For example, use `{"require":{"laravel/framework":"^12.0"}}` in
`composer.json`, `<?php require __DIR__.'/../bootstrap/app.php';` in
`public/index.php` and `<?php` in `routes/web.php`. Save this in
`bootstrap/app.php`.

```php
<?php
use Illuminate\Foundation\Application;
return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(web: __DIR__.'/../routes/web.php')
    ->create();
```

The `laravel_routes` array contains the following registration. Each site
gives the source path, one-based line and byte column, kind and target.
The array is omitted when there are no matches.

```json
{"path":"bootstrap/app.php","line":4,"column":24,"kind":"web","target":"routes/web.php"}
```

| Registration | Supported form | Limits |
| --- | --- | --- |
| `base_path` | A PHP include or require, including `_once` forms, directly loading `base_path('routes/web.php')`. The location points to the include keyword. | Assumes the application base is the scan root. Skips computed paths and competing global or applicable namespaced helpers. The ordinary `file_includes` record stays dynamic. |
| `group` | `Route::group([], base_path('routes/web.php'))` or `Route::prefix('v1')->middleware('api')->group(base_path('routes/api.php'))`. The location points to `group`. | Requires `Illuminate\Support\Facades\Route`, including an imported alias. Takes positional arguments and the same literal path and helper checks as `base_path`. The direct form needs an array literal. A chain may contain `prefix`, `middleware` and `domain`, each with one argument. |
| `web`, `api`, `commands`, `channels` | A named argument of `Application::configure(...)->withRouting(...)` in `bootstrap/app.php`. The location points to the argument value. | Requires `__DIR__` followed by literal path fragments. Skips array values and calls with positional arguments or unpacking. A named `using` argument suppresses only `web` and `api` unless its value is a literal `null`. |

When an application supplies its own routing callback, Laravel still
registers `commands` and `channels` separately. Briarpatch traces those
files and checks supported `group` calls inside the callback.
The [route group study](../research/file-paths.md#laravel-route-groups)
shows the difference between a literal file path and one built at runtime.

Only a reachable source can extend `file_reachability` through
`"via":"laravel_route"`. Here `public/index.php` loads `bootstrap/app.php`,
which leads to `routes/web.php`. Removing that include leaves the
registration visible but breaks this path. Briarpatch does not boot the
application or determine which routes run.

### Laravel controller actions

After renaming a controller method, run `briarpatch review .` at the
Laravel project root. It checks explicit registrations under `routes/`
even when a custom loader computes the route filename. A registration
can appear in review even if the application never loads that file.

- **No method declaration found.** Check the controller and method spelling.
  For a controller registered by class name alone, check `__invoke`.
- **Could not verify the method.** A parent or trait could supply it.
  Check the inherited methods before changing the route.

Both messages point to the registration and leave the exit code unchanged.
Review skips dynamic targets, external or ambiguous controllers, abstract
classes and controllers with a recognised dispatch hook such as `__call`
or `callAction`. Registrations elsewhere remain available in the JSON report.

To find routes that refer to a controller method, run
`briarpatch parse . --symbols` at the Laravel application root and
inspect `laravel_actions`. For example, put this in `routes/web.php`.

```php
<?php
use App\Http\Controllers\InvoiceController;
use Illuminate\Support\Facades\Route;

Route::get('/invoices', [InvoiceController::class, 'index']);
```

Look for `name` equal to `index`. The path, line and byte column point to
the opening bracket. The receiver names the controller. When the status
is `candidate`, `target` and `method` identify the [possible declaration](#method-lookup),
which may belong to a parent class or trait. A registration can appear
even if its file has no traced entry path. It cannot prove the method runs.

- Supported calls use positional arguments on the imported or fully
  qualified Route facade. Use `get`, `post`, `put`, `patch`, `delete`,
  `options`, `any` or `match`, optionally after `prefix`, `middleware`
  or `domain`. The direct form also supports `Route::fallback(...)`.
- A controller class constant alone selects `__invoke`. In a two-item
  list, a variable controller or computed method leaves the target
  `dynamic`. A known method name is preserved.
- Resource routes, string actions, keyed arrays and argument unpacking
  are outside this check. The array is omitted for incomplete scans,
  projects without a production requirement on `laravel/framework`
  and scans without recognised actions.

### Configured entry points

If a framework loads a file indirectly, name it at the top level of
`briarpatch.toml` before any `[[exceptions]]` tables. For a project where
both route files exist, use the following setting.

```toml
entry_points = ["routes/web.php", "routes/api.php"]
```

Run `briarpatch parse . --symbols` from the project root. Both paths now
appear in `file_reachability` as `entry_point` with `configured` in their
`reasons`. The trace follows references from both files alongside automatic
entry points. This changes neither Composer's loading behaviour nor the
status of a dynamic `require`.

- Use exact, case-sensitive paths relative to the scanned directory.
  Separate components with `/`. Omit leading `./`, parent components,
  empty components, backslashes, colons, `*`, `?` and control characters.
  An empty list keeps the defaults. Duplicate paths are errors.
- Each entry must already be a parsed file. Directories, symlinks, ignored
  files and missing files cannot serve as entry points. Invalid settings
  or unmatched paths cause exit 2 and withhold the trace. Configuring
  entries requires all parsed file paths to be valid UTF-8.
- `parse --symbols` works without a configuration file. When present it
  must be a regular, valid `briarpatch.toml`. No rule limits are required
  for this report. `check` and `baseline` still require a limit and validate
  the setting's syntax. Only `parse --symbols` checks file matches.
  Plain parsing and the function and private method reviews ignore the setting.

## Named function review

Run `briarpatch review <directory>` from the package root. For example,
save these two files in an otherwise empty directory.

`helpers.php`

```php
<?php
namespace App;
function label() {}
function spare() {}
```

`run.php`

```php
<?php
use function App\label as render;
render();
```

Only `App\spare` appears in the list. The import and call in `run.php`
provide a reference to `App\label`. The JSON report from `parse --symbols`
includes a `function_review` object on each entry in `functions` after a
complete scan.

| Status | Meaning |
| --- | --- |
| `referenced` | A call, first-class callable or recognised callback argument points to this declaration. Both namespace and global fallback targets count when each is unique. |
| `uncertain` | The report gives a reason for keeping this function off the list. |
| `no_reference_found` | No recognised reference or hint was found in the selected files. Review the function by hand. |

A duplicate name (`ambiguous_declaration`), a function attribute
(`attribute`) or a file explicitly loaded by Composer through `autoload.files`
or `autoload-dev.files` (`autoload_file`) can indicate an indirect or external
use. Helpers reached through [file includes](#file-includes) from these files
get `autoload_include`. A string matching the function's full name, ignoring ASCII case and
an optional leading backslash, gives `possible_name`. A resolved reference
takes precedence over these hints.

A list of allowed values can give the same hint for a generated name.

```php
$tasks = ['send-mail', 'archive'];
if (in_array($task, $tasks, true)) {
    register_job('job_' . str_replace('-', '_', $task));
}
```

This keeps `job_send_mail` and `job_archive` off the review list.
`job_spare` stays eligible. The string could be ordinary data, so the
report leaves the matching functions uncertain.

The check looks at the first statement in the guarded branch when it
is a function call. It handles a literal prefix followed by the checked
variable or array element, optionally with a single-byte replacement.
Use literal lists in the same block, including lists combined with
`array_merge`. Longer lists (over 256 items), strings over 256 bytes
and other transformations can still hide uses.

If another file includes a candidate's file, the text review shows each
[matched include](#file-includes) once after the function list. For example,
insert `require_once __DIR__ . '/helpers.php';` as line 2 of `run.php`.

```text
helpers.php:4:10: App\spare() — No recognised reference in this scan.
  Possible file load at run.php:2:1 — require_once helpers.php
```

Check the loading code for indirect uses before removing a function.
The include may be conditional or load the file for a different helper.
As the [BookStack example](../research/file-paths.md#named-functions-in-included-files)
shows, a match outside Composer startup files leaves the candidate count
unchanged. The text review skips self-includes. It also omits targets
containing the Unicode replacement character because two filenames can
display alike.

Even a self-call counts as a reference. This review does not trace whether
a named function can run. A public API may have all its callers outside the
package. Templates, generated names and runtime registration can hide uses.
Scanning a subdirectory also loses the parent manifest and callers elsewhere.

### Drupal examples and hooks

When reviewing a Drupal site, scan from the Composer project root.
Briarpatch recognises a production requirement on `drupal/core` or
`drupal/core-recommended`, or a package type of `drupal-core`,
`drupal-module`, `drupal-profile` or `drupal-theme`. For core source trees
it also recognises the `Drupal\Core\DrupalKernel` class at
`core/lib/Drupal/Core/DrupalKernel.php` or `lib/Drupal/Core/DrupalKernel.php`.

For global functions, the following conventions give an uncertain result
when there is no direct reference.

| File | Example | Reason |
| --- | --- | --- |
| `cart.api.php` | `hook_cart_load`, `callback_cart_save` | `drupal_example` |
| `cart.post_update.php` | `cart_post_update_rebuild_index`, `cart_removed_post_updates` | `drupal_hook` |
| `themes/sea_glass/theme-settings.php` | `sea_glass_form_system_theme_settings_alter` | `drupal_hook` |

The post-update prefix must match the filename. The theme prefix must
match the containing directory visible in the scan. Other helpers in
these files remain eligible for review. Check spelling before deleting
a candidate. For example, `cart_remove_post_updates` is missing the
`d` in `removed`.

These hints do not establish which extensions are enabled. They do
not change file discovery or add support for `.module` or `.install` files.

## Private method review

Run `briarpatch parse <directory> --private-methods` for a short text
report. Try this as `Invoice.php` in an otherwise empty directory.

```php
<?php
namespace App;
class Invoice {
    private function prepare() { $this->format(); }
    private function format() {}
    private function retry($n) { if ($n > 0) $this->retry($n - 1); }
}
```

```text
Invoice.php:4:22: App\Invoice::prepare — No recognised reference.
Invoice.php:5:22: App\Invoice::format — No entry path from outside this private chain or cycle.
  Referenced by prepare (declared at 4:22) — call at Invoice.php:4:41
Invoice.php:6:22: App\Invoice::retry — Only referenced by itself.
  Referenced by retry (declared at 6:22) — call at Invoice.php:6:53
Private methods for review (advisory): 3, uncertain: 0
Check for naming mistakes, indirect calls and framework hooks before removing code.
PHP files parsed: 1, ignored entries: 0, errors: 0
```

Start with `prepare`. Adding a public method that calls it would give both
`prepare` and `format` an entry path. The recursive reference to `retry`
alone cannot start a call. Each direct private caller appears once per
candidate, with its declaration line and byte column in the same file.
In beta.3 or later, follow the second location to the first recorded call,
callable creation or callback in that caller. In `review --format json`,
this is `private_callers[].first_reference` with `kind`, `line` and `column`.
When the only evidence comes from an included template, the report gives
just the caller declaration. Inspect its includes to find the reference.

The text report omits methods with entry paths and counts uncertain methods
separately. Use `--symbols` instead to see the evidence for those decisions.
Both options use the same scan, including [Composer metadata](#composer-psr-4-lookups).
If the scan is incomplete, the text report withholds all candidates, sends
diagnostics to standard error and exits `2`.

### JSON evidence

On a complete scan, `parse --symbols` adds `private_review` to private methods
with bodies in named classes. It skips names beginning with `__`. In the
[instance example](#instance-calls), `Invoice::prepare` has status
`referenced` because `send` calls it.

| Status | Meaning |
| --- | --- |
| `referenced` | A call, first-class reference or callback points to this declaration. The caller itself might never run. |
| `uncertain` | The report gives one `reason` to withhold a review candidate. |
| `no_reference_found` | Check this method by hand. The scan found no recognised reference or hint. |

Reasons include duplicate declarations (`ambiguous_declaration`), a method
attribute (`attribute`) and traits used by the class (`trait_use`). A computed
call or callback can put the whole class in doubt (`dynamic_dispatch`).
A stored pair such as `[static::class, $method]` can also trigger this
precaution. A matching string or a call on an unknown receiver can hide
an individual use (`possible_name`).

A [bound closure](https://www.php.net/manual/en/closure.bind.php) can
access private methods of a different class. For example, in
`\Closure::bind(static fn($item) => $item->pack(), null, Item::class)`,
`Item::pack` gets a `bound_closure` hint if the receiver is unknown.
The call stays dynamic. Other private methods remain eligible for review.

This covers inline closures and arrow functions passed to `\Closure::bind`
or used directly with `->bindTo()`. Specify the target class with
`Item::class` or a literal runtime class name.

For [`Closure::call`](https://www.php.net/manual/en/closure.call.php),
the object supplies the scope. In `(fn() => $this->pack())->call(new Item())`,
Briarpatch keeps `Item::pack` off the review list. It also checks the
declared class of a [typed property or stable parameter](#instance-calls).
The object may be a subclass.

You can also store the closure and call it directly or through consecutive
local copies.

```php
$run = fn() => $this->pack();
$copy = $run;
$copy->call(new Item());
```

Briarpatch keeps evidence for the original object too, since a later
`$run()` can still use it. The call must use the last copy. Assignments
by reference, other intervening statements and unknown object types can
hide uses.

In development builds after beta.4, a full ternary such as
`$this->{$ok ? 'success' : 'warning'}()` records both possible names in
`possible_names` in true-branch then false-branch order. The call stays
`dynamic` with a null `name` and no target. Both names remain protected
even when the analyser cannot identify the receiver. An unrelated private
method can still be reviewed.

Both branches must be literal ASCII method identifiers. Shorthand
ternaries, nested choices and variable branches keep the broader
uncertainty. Calls with arguments can pass another method name or callback.
Those calls and possible reflection lookups keep the broader safeguard
even when both names are known.

A loop can also supply `possible_names`. For example, in a named function
or method, this call keeps both `save` and `skip` off the unused list.

```php
foreach (['save', 'skip'] as $action) {
    $this->$action();
}
```

Briarpatch accepts a by-value loop over a literal list of 1–16 ASCII
method identifiers up to 512 source bytes in total. The report follows
list order. Keys, spreads, nonliteral items, reassignment, reference
captures and other conflicting uses anywhere in the function can
invalidate the whole list. Evidence stays inside the loop. The call
remains dynamic and has no resolved target. Private method review
keeps broader uncertainty when arguments are present.

A computed method name can have a fixed beginning or ending. For example,
`$this->{"get{$driver}Arguments"}()` can point to `getMysqlArguments` or
`getArguments`. Both get a `dynamic_dispatch` hint. This call alone leaves
`getConnection` available for review. The same applies to concatenation
such as `'get' . $driver . 'Arguments'`. The call itself remains dynamic
with no resolved target.

Briarpatch also follows a local name such as
`$method = 'get' . ucfirst($field);` followed by `$this->$method();`.
Only names starting with `get` can match that call. The assignment must
run before the call in the same block or an enclosing block. Looking up
`$handlers[$method]` or checking `method_exists($this, $method)` with
PHP’s built-in function preserves the prefix. If the project defines a
namespaced replacement, it could change the name by reference. In that
case, as with reassignment or passing the name to an unknown function,
Briarpatch keeps all private methods off the candidate list.

A call like `$next($request)` still appears as `dynamic` in `function_calls`.
It can leave unrelated private methods available for review when the method
takes a by-value `\Closure $next` or assigns a closure directly at the top
level, such as `$next = fn($x) => $this->format($x);`. The call to
`format` still counts. An unrelated `catch` variable is safe.

A local such as `$restore = self::makeRestorer();` can also hold a
known closure. The helper must be private and declared in the same class.
Use `self::` for a static method or `$this->` for an instance method.
The helper must end with a return and every return must give a literal
closure or arrow function. If a branch returns a variable or method pair,
the call stays uncertain.

Briarpatch can follow the same closure one level into an arrow function
such as `fn($item) => $next($item)`, or into a function that explicitly
captures it with `use ($next)`. A parameter named `$next` in the nested
function shadows the outer variable.

An optional closure parameter can be written as `?\Closure`,
`\Closure|null` or `null|\Closure`. A simple check such as `if ($next)`
or `if ($next !== null)` preserves that information. So does supplying
a literal default with `$next ??= fn() => true;`. This check only asks
whether the invocation could select a private method by name. It cannot
tell you whether the callback will be present at runtime.

An unknown replacement, a reference capture or passing the variable as
an argument can hide a method pair. Unions that allow arrays or strings
stay uncertain.

For a private instance method with one required `callable` parameter
passed by value, Briarpatch checks how callers supply it. If every
observed `$this` call passes an inline closure or arrow function by
position, invoking that parameter cannot select an unrelated method
by name. One private helper can also forward the parameter unchanged.
An unknown argument, a possible indirect caller or a change to the
parameter keeps the precaution in place.

For `$fn()` and callbacks such as `call_user_func($fn)`, check where
the call happens. If the only such call sits in a private helper with
no visible way in, it cannot by itself put the whole class in doubt.
Even an indirect hint that the helper may run restores that precaution.

If a trait calls `$this->run()`, a private `run` in the consuming class
gets a `trait_use` hint. An unrelated private `spare` can still come up for
review. Briarpatch checks nested traits too, including method declarations,
calls and possible callback names. A matching name alone cannot establish
a call target.

Some libraries define different versions of a trait depending on which
dependency is installed. Briarpatch checks every version in the scan. If
any version uses `run`, it stays off the review list. The import itself
remains `ambiguous`.

The hint covers the whole class if an import is missing, matches a
non-trait, uses `as` or `insteadof`, cycles or exceeds 128 visits across
all versions. A computed call, callback or reflection lookup with an
unknown method name in any version can also trigger this precaution.

For a `referenced` method, inspect `reachability` to see where the chain
of references starts. In the example above, `prepare` has an `entry_path`
through the public method `send`. If `prepare` only called itself, it
would still be `referenced` but have `no_entry_path`.

| Reachability | Meaning |
| --- | --- |
| `entry_path` | A path starts outside the reviewed private methods of this class. Public, protected and magic methods count as possible callers, as do references outside the class. |
| `uncertain` | A hint affects this method or one of its callers. The latter gives `reason` of `uncertain_caller`. |
| `no_entry_path` | Only isolated private methods point here. Review the chain or cycle together. |

When present, `private_callers` lists the distinct zero-based indices of
immediate private callers in the same class's `methods` array. The list
includes callable creation and callback arguments. An entry path shows
a possible use even when a closure is never invoked.

If a method loads a PHP template with a [matched include](#file-includes),
a call such as `self::tabs()` in the template counts as a possible call
from that method. This also covers `self::tabs(...)` and nested includes.
Each class that loads the template gets its own review. The template's
call still shows `unknown_scope` in isolation because the file can be
shared. A private caller with no entry path stays isolated.

This check covers literal `self::` method names in the including class.
It does not infer a class from dynamic paths, trait imports, `$this` or
`static::` in a template.

Most hints are local to the declaring class. Bound closures and
[reflection lookups](#reflection) can also come from another file. Check
for names built at runtime, framework hooks and uses outside the scan
before removing anything. Search tests for calls through wrappers too.
Even when the scan includes the tests, a [wrapper can forward a call to
a private method](../research/callback-holdout.md#one-test-caller-hidden-by-a-wrapper)
while the report lists the receiver as `dynamic`.

The [labelled examples](../research/private-methods.md) show how
even a coincidental string can mask an unused method. The review never
adds findings or changes the exit code. Incomplete scans omit it.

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
| `unsupported_path` | A directory uses a parent component, absolute path or colon, or the class name requires a non-UTF-8 path. |

The scanner treats both slash styles as separators. It uses only paths
already discovered under the root. A missing manifest or absent mappings
leave the report unchanged. Malformed JSON, invalid mapping entries and a
symlinked or unreadable manifest cause an incomplete symbol report and
exit 2. Incomplete scans omit both Composer tables. Plain parsing and
function checks do not read this file.

## Classmaps and explicit files

A root [classmap](https://getcomposer.org/doc/04-schema.md#classmap) or
[files](https://getcomposer.org/doc/04-schema.md#files) list adds an
`autoload` object to the report. Try this manifest beside the `Example.php`
above and a `helpers.php` containing only `<?php function helper() {}`.

```json
{
  "autoload": {
    "classmap": ["Example.php"],
    "files": ["helpers.php"]
  },
  "autoload-dev": {
    "exclude-from-classmap": ["/Example.php"]
  }
}
```

In `autoload.production.classmap`, all three type names point to
`["Example.php"]`. In `autoload.development`, the classmap is empty.
Both views list `helpers.php` as `matched` under `files`. The development
view appears when `autoload-dev` adds sources, files or applicable exclusions.

- `sources` records each classmap input in manifest order. Directories
  include descendants. A source `*` expands within one directory component.
  Hidden descendants are skipped unless named explicitly.
- `classmap` groups matching declarations by exact name. Each list contains
  distinct paths in sorted order. Multiple paths signal ambiguity. Root
  [exclusions](https://getcomposer.org/doc/04-schema.md#exclude-files-from-classmaps)
  apply to files and subtrees. In these patterns `*` stays within a component
  and `**` can span directories.
- `files` preserves root include order, counting repeated identical entries
  once. Excluding a path from the classmap leaves this list intact.

| Source or file status | Meaning |
| --- | --- |
| `matched` | At least one eligible scanned file matched, even if it declared no types. |
| `partial` | Files matched and an ignored entry could hide more candidates. |
| `ignored` | Only ignored entries or their descendants matched. |
| `not_found` | No eligible file matched in the snapshot after exclusions. |
| `unsupported_path` | The path falls outside supported syntax or file types. Unsafe paths are omitted. |
| `unsupported_exclusion` | An unsupported exclusion prevents building this mode's classmap. |

## Scope

Symbol scans also probe up to 256 bytes of regular extensionless files
whose names do not start with a dot. The first line must select `php`
directly or through `env php`, as in `#!/usr/bin/env php`. The next line
must start with `<?php` inside that prefix. Commands containing a NUL byte
are counted as ignored binary files. Read errors make the scan incomplete.
Briarpatch never executes commands. Plain parsing, health checks and
baselines still select only PHP files by extension.

All views cover only the selected project's scan. The classmap considers
lowercase `.php` files. Composer can also scan other extensions such as
`.inc`. No dependency manifests, generated loaders, PSR-0 mappings or
optimised classmaps are inspected. Keep the three kinds of evidence
separate when interpreting a name. A generated loader can override the
source candidate, as Composer does for its own `Composer\InstalledVersions`.

Conditional declarations count as candidates even if their branch never
runs. The report does not simulate runtime aliases, method dispatch or
dynamic calls. A unique match alone cannot establish that the code runs. No declaration is classified as unused.
