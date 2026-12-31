# Checking broken references on fresh PHP projects

## Plan before scoring

Freeze Briarpatch at `adfb541`. Keep the [17 source selections](calibration/replication.txt)
and [131 labels](calibration/replication.csv) fixed before the first scan.
These projects were outside our earlier calibration sets. This is a new
sample evaluated by the project team. It is not a third-party audit.

Use the [previous rename experiment](linked.md) as the protocol. Select
regular PHP files and root Composer metadata using the same exclusions.
Verify the tree hashes before setting aside 15 Blade templates in Livewire.
Scan original projects as controls. GraphQL has no eligible private
declarations in our selection and stays in the original scans only.

- **78 direct calls.** In single-class source files look for an explicit
  private method with just one other spelling of its name, a direct call
  in a public or protected method. Order eligible examples by SHA-256 of
  `path#method`. Take up to five per project, skipping repeated paths and
  names. Livewire supplied three.
- **53 callback sites.** Select first-class callables, literal method
  pairs and callbacks passed through a factory, including callbacks stored
  on a class instance. Keep the callback line as evidence even if the
  method also has a direct caller. Cap the repeated Sentry examples at
  seven. The `mixed` rows have both a callback and a direct use.

Change only the declaration name. Run each change alone and all changes
in each project together. Count a case once if the renamed declaration
becomes a review candidate or a new missing reference matches the
original file, evidence line, class and method. Report both signals and
their overlap. Count uncertainty without a matching warning as a miss.
Report review candidates among the original labels and inspect additional
warnings on the original projects separately. Exclude incomplete scans
from scoring and disclose them. Run no project PHP.
