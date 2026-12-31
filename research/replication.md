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

## Results at adfb541

Briarpatch surfaced **111 of 125 broken renames (88.8%)** across 15
projects. The 16 complete source selections, including the GraphQL
control, covered 12,254 PHP files. One more project was incomplete.
The labels and inputs were frozen in `cfa0536` before scoring.

| Evidence selected | Cases | Declaration flagged | Exact site flagged | Both | Either |
| --- | ---: | ---: | ---: | ---: | ---: |
| Direct call | 73 | 63 | 40 | 36 | 67 (91.8%) |
| Callback, including mixed | 52 | 34 | 26 | 16 | 44 (84.6%) |
| Total | 125 | 97 | 66 | 52 | 111 (88.8%) |

For 45 cases the only signal was a possibly unused private method.
For 14 the only signal was a broken reference at the selected line.
The two checks both flagged another 52. In total the analyser
pointed to the exact use in 66 cases. All labelled outcomes agreed
between individual and combined scans.

The earlier sample scored 62/64 with the same binary. We used that
sample to guide development. Keep the two scores separate. The new
sample includes several cases from the same classes and deliberately
seeks out callbacks. The scores measure these simulated mistakes.
They cannot predict the proportion of real bugs found in a PHP project.

### What escaped detection

The 14 misses all had uncertain declaration reviews. In 12 cases the
reason was dynamic dispatch and in two it was trait use. Those reasons
describe the declaration decision. The reference check has its own
rules for deciding when the receiver is known.

Among callbacks, either signal caught 18/20 first-class callables,
4/5 array callbacks, 2/4 indirect callbacks and 20/23 mixed cases.
All three mixed misses produced a warning at a different direct call
to the same method. The selected callback itself still went unreported.

Three misses in Sentry’s ErrorHandler class use `Closure::fromCallable` with a
method on `self::$handlerInstance`. A follow-up should check whether
the receiver can be proved in that pattern, including what happens if
another instance can be assigned. Keep ambiguous receivers advisory.

### Original code and exclusions

- **No unused warnings on the 125 original labels.** Briarpatch traced
  122 to an entry path and left three uncertain. The original scans
  produced no missing `self::` or `$this` warnings matching the study's
  format.
- Two other private methods came up for review, Grav's
  `YamlUpdater::isInlineComment` and Joomla's
  `PostgresqlChangeItem::fixInteger`. Neither had an apparent caller in
  the selected class. Joomla calls a different method of the same name
  in its MySQL class. These remain unlabelled.
- Named functions are outside this score. In particular, 14 Kanboard
  migration warnings have a plausible caller outside the selected
  `app` directory. The [database provider](https://github.com/kanboard/kanboard/blob/92cc22fef85165b9e2659e25b08f0eab93b411a5/app/ServiceProvider/DatabaseProvider.php#L95)
  runs the [migration loop](https://github.com/kanboard/kanboard/blob/92cc22fef85165b9e2659e25b08f0eab93b411a5/libs/picodb/lib/PicoDb/Schema.php#L99-L103),
  which constructs function names from version numbers. Treat these
  functions as potentially live. Three debug helpers in Mautic also
  remain unclassified.
- PHPactor's `InternalStubs/Iterator.php` declares an interface named
  `iterable`, a reserved name. The scan exited with code 2 and withheld
  private reviews. All six labels were excluded. In a separate check
  removing just that stub, all six renamed declarations and three
  original call sites were flagged. The score above uses the original
  exclusion rule.

## Follow-up on private static instances

After tracing `Closure::fromCallable` on a private static instance, the
same replay caught **114/125 (91.2%)**. All three gains came from the
same Sentry class. This is a follow-up on known misses. Preserve the
original 111/125 result as the first score on new projects.

| Signal | First run | Follow-up |
| --- | ---: | ---: |
| Original methods traced to an entry path | 122/125 | 125/125 |
| Original methods flagged as unused | 0/125 | 0/125 |
| Renamed declarations flagged | 97/125 | 97/125 |
| Exact uses flagged | 66/125 | 69/125 |
| Direct calls with either signal | 67/73 | 67/73 |
| Callbacks with either signal | 44/52 | 47/52 |

The three new warnings point to callback arrays at lines 189, 233 and
254 of `src/ErrorHandler.php` in the pinned Sentry sample. Their renamed
declarations remain uncertain. The original methods now have recognised
callers. Both individual and combined changes agreed. The older study
remained at 62/64.

## Follow-up on literal callback arrays

At `a9f65d6`, the analyser recorded missing methods in the symbol report
but omitted the literal callback arrays from `review`. Reporting the
arrays brought the replay to **116/125 (92.8%)**. Matching sites rose
from 69 to 77. Six of those eight additional sites already had a
declaration finding. The two new cases were Kanboard's
`Csv::neutralizeFormula` at line 173 and Grav's `PageIdentity::normalize`
at line 554, both passed to `array_map`.

Callback cases rose from 47/52 to 49/52. Direct calls stayed at 67/73
and declaration findings at 97/125. Individual and combined runs
agreed. All 16 complete selections gave identical review output on the
original code before and after the change. The PHPactor exclusion and
the first-run score remain unchanged.

## Reproduce

Run from the repository root with Python 3.12 and the pinned Rust
toolchain. The script checks the selected source hashes, uses temporary
copies and prints the missed sites. The downloads are the only step
that needs access to the target repositories.

```sh
set -eu
mkdir -p target
study=$(mktemp -d target/replication.XXXXXX)
mkdir "$study/source"
git archive adfb541997df98a4770d2b080edbe586ecf352b5 | tar -x -C "$study/source"
cargo build --locked --release --manifest-path "$study/source/Cargo.toml" --target-dir "$study/build"
while read -r sample repo revision source digest; do
  curl -fsSL --retry 2 "https://codeload.github.com/$repo/tar.gz/$revision" \
    -o "$study/$revision.tar.gz"
done < research/calibration/replication.txt
python3.12 -B research/calibration/linked.py "$study" --replication --binary "$study/build/release/briarpatch"
```

For the follow-up, keep the same archives, build the current checkout
with `cargo build --locked --release` and run
`python3.12 -B research/calibration/linked.py "$study" --replication`.
