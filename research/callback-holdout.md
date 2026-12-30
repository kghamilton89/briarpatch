# Checking callback detection on fresh PHP projects

## Plan recorded before scoring

Compare `c28cc9c` with `ad2e18b` on [ten projects](calibration/holdout.txt)
outside the [previous rename study](linked.md). Keep the same
[source selection and hash checks](removals.md#reproduce). Parse PHP as
data. Exclude incomplete pairs from scores and report them separately.

### Unchanged source

Check every change in reported callback arguments and private method
candidates across the ten selections. Count projects with no relevant
change separately. An unchanged result says little about a rule if the
project never uses the pattern.

We [labelled 12 private methods](calibration/holdout.csv) by reading
source before running either build. We looked for a quoted private method
name following a receiver on the same line in the declaration file.
Four projects supplied examples. This search misses other spellings,
multiline arrays and first-class callable syntax.

All 12 have a use and should stay off the review list. Record how often
the scan explains a path to the method and how often it stays uncertain.
Eight methods appear in callbacks passed to builtins, including two with
other direct calls and one static method. One more callback is stored in
a property and three start in a class constant. Check these last four
separately because the calls go through application code.

### Controlled changes

Use the six instance methods with no separate direct call. Change all
eight labelled arguments in temporary copies, keeping each declaration
and use on its original line. Score each variation independently.

| Variation | Expected evidence |
| --- | --- |
| Conditional choice between the array and a closure | The method remains a possible target. |
| Local variable holding the array | The same method is linked at the builtin call. |
| Local lookup table read through a variable key | Report the method and retain the dynamic lookup. |
| Same table read as data, with a closure passed to the builtin | No callback link or entry path to that method. Uncertainty is acceptable. |

Count links at the argument sites and paths at the declarations separately.
These variations test how the rules work in different surroundings.
They cannot tell us how often the patterns occur naturally.
