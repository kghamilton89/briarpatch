# Private methods before and after a broken link

## Plan recorded before scoring

Freeze the analyser at `3f6a48f`. Use the default branches of
[eight projects](calibration/linked.txt) outside the previous studies,
pinned by revision. Select regular PHP files with the
[same exclusions and root Composer metadata](removals.md#reproduce)
as the removal study. Never run the projects.

The [64 source labels](calibration/linked.csv) each identify one private
method and a line showing its use. We selected them by reading source,
independently of the analyser. The sample deliberately includes callbacks.

- **40 direct calls.** Take five per project. Look for an explicit private
  declaration and one other spelling of the name in the file, a direct
  call from a public or protected method. Order eligible examples by the
  SHA-256 of `path#method`, taking each method name once per project.
- **24 callback cases.** Hand-pick five first-class callables, nine
  callback arrays passed directly to builtins, nine stored or conditional
  callbacks and one method with both direct and callback uses. Include
  repeated names in different classes and a case difference between
  declaration and reference.

Scan each tree twice. In a temporary copy, give each labelled declaration
a fresh name, leaving the original callers untouched. Make all changes
for a project together. Check the same file, line and enclosing class
in both scans. Keep incomplete scans out of the scores and report them.

| Input | Expected result | Count separately |
| --- | --- | --- |
| Original declaration | A visible use should keep it off the review list. | Recognised entry paths, uncertain uses and false alarms |
| Renamed declaration | The old reference should no longer protect it. | Candidates, uncertainty and any surviving entry path |

Review any other changes to the candidate lists. The renames simulate
broken links. Keep their results separate from [actual upstream
removals](removals.md). An uncertain result can be appropriate when a
method name is computed at runtime.
