# Cognitive complexity in PHP

The rule follows [SonarSource’s Cognitive Complexity guide, version 1.7](https://www.sonarsource.com/docs/CognitiveComplexity.pdf)
with the PHP choices below for nested callables and recursion.

Enable the rule in [briarpatch.toml](../README.md#function-health). Try
`max_cognitive_complexity = 15` as a starting point. At this limit 15 passes
and 16 fails. Omit the setting to disable the rule.

## Reading a score

Each function, concrete method, closure and arrow function starts at zero.
Scoring a nested callable separately prevents its decisions from also
counting against its parent.

```php
<?php
function firstEligible($rows) {
    foreach ($rows as $row) {                   // +1
        if ($row->active && $row->verified) {   // +2 for if, +1 for &&
            return $row;
        }
    }
    return null;
}
```

The total is **4**. The loop costs one. The conditional costs two because
the reader is already inside the loop. The logical sequence adds one at
any depth. Neither return costs a point.

### Inspect a finding

In development builds after beta.4, run
`briarpatch --rule cognitive-complexity --verbose --top 1` to see how
much of the leading score comes from nesting. For example, with
`max_cognitive_complexity = 3`, the function above shows this breakdown.

```text
Cognitive score  4 = 3 decision points + 1 nesting point (25%)
Hotspot  lines 4–6 · if · 3/4 points (75%)
```

Each recorded decision contributes one base point. The percentage is the
share of the total score added by nesting, rounded to the nearest whole
percent. If there are more than three decisions and nesting adds points,
the overview lists the three highest individual contributions first.
Ties follow source order. The full list below stays in source order.

When a control structure contains more than half the score, the verbose
overview highlights the innermost qualifying block. Here the `if` contributes
two points and `&&` adds one. The total includes nesting from the surrounding
loop, so moving this block won’t necessarily save three points.
Briarpatch skips single decisions and blocks that account for the entire
score. If two branches split the score evenly, neither gets a hotspot.

### Flatten a loop

The verbose overview can suggest an early `continue` when the last statement
in a loop block is an `if` without `else` or `elseif`. For example, the
inner `if` below sits two levels deep.

```php
foreach ($items as $item) {       // +1
    if (eligible($item)) {       // +2
        if (ready($item)) {      // +3
            process($item);
        }
    }
}
```

Skip the iteration when the original condition is false. The inner `if`
moves up one level and the score drops from six to five.

```php
foreach ($items as $item) {       // +1
    if (!eligible($item)) {      // +2
        continue;
    }
    if (ready($item)) {          // +2
        process($item);
    }
}
```

Only decisions with nesting points in the body count. The condition and
nested callbacks are excluded. If none qualify, the loop hint stays hidden.

### Return early

When a function ends with a conditional block, an early return can make the
main path easier to follow. This example scores three points.

```php
function publish($post): void {
    if ($post->ready) {          // +1
        if ($post->public) {     // +2
            notify($post);
        }
        archive($post);
    }
}
```

Return immediately when the post is not ready. The second check now costs
one point, so the function scores two.

```php
function publish($post): void {
    if (!$post->ready) {         // +1
        return;
    }
    if ($post->public) {         // +1
        notify($post);
    }
    archive($post);
}
```

The verbose overview suggests this only for functions, methods and closures with a
`void` return type or no declared return type. It skips callables returning
by reference. The `if` must be the final statement directly inside the
callable, with no `else` or `elseif`. At least one decision in its body
must lose a level of nesting. Decisions inside callbacks count separately.

### Remove an unnecessary else

When the first branch ends with a direct `return` or `throw`, execution
can only reach the following code if that branch was skipped.

```php
if (!$user) {                  // +1
    return;
} else {                      // +1
    if ($user->active) {      // +2
        notify($user);
    }
}
```

Moving the second check after the early return drops the score from four
to two. Removing `else` saves one point and lifting the inner `if` saves
one nesting point.

```php
if (!$user) {                 // +1
    return;
}
if ($user->active) {          // +1
    notify($user);
}
```

The hint requires an `if` directly inside a block and a nonempty braced
`else`. Briarpatch skips chains, alternative syntax and exits inside nested
conditions. A return inside a callback only exits that callback.

The verbose overview shows at most one refactoring hint per cognitive
finding. It picks the change that would remove the most points, breaking
ties in source order. Review the change and run your tests before adopting it.

## What adds points

- **One plus the current depth** for each `if`, loop, ternary (including
  `?:`), `switch`, `match` and `catch`. Each adds one level inside it.
  Count a whole switch or match once across all arms. Count a multi-catch
  once even if it handles several exception types.
- **One each** for `elseif`, unbraced `else if` and `else`. All branches
  share the same depth. In `else { if (...) ... }` the inner conditional
  incurs nesting.
- **One per run** of the same logical operator (`&&`, `||`, `and`, `or`,
  `xor`) in source order. For example, `$a && ($b && $c) || $d && $e`
  scores three. Parentheses keep a run together. Negated groups and
  separate call arguments have their own runs. The report points to the
  right operand of the first operator in each run.
- **One each** for `goto` and jumps across multiple levels such as
  `break 2` or `continue 3`.
- **One per directly recursive callable** at the first recognised self-call.

`try` and `finally` add neither points nor cognitive depth. Ordinary
`break`, `continue`, null-safe access, `??` and `??=` also cost zero.
See the [hand-scored tests](../tests/check.rs) for mixed examples.

## Limits of recursion detection

Briarpatch uses names, namespaces and imports to recognise a function
calling itself. For methods it recognises a matching name on `$this`
(including `?->`), `self`, `static`, the declaring class or an alias of
that class. Overrides can change which method PHP calls at runtime.

Calls through variables, other receivers, `parent` and cycles that involve
several functions receive no recursion point. Taking a first-class callable
reference such as `walk(...)` does not invoke it. Resolving indirect cycles
requires [broader symbol resolution](../ROADMAP.md).
