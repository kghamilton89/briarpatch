# M11 · Checking file reachability

**Keep untraced files off the unused-code list.** At [the first file
trace revision](https://github.com/kghamilton89/briarpatch/commit/0b4be3a3c0c25ede5215224e8db2dce00a0c2345),
a rule that called every untraced file unused would have flagged 164
registered controllers. The [symbol report](../docs/symbols.md#file-reachability)
does not issue those findings.

## Registered files

We identified registrations from the source before reading the trace.
The [scorer](calibration/file_paths.py) expands imports in four fixed
registration files, follows each package's PSR-4 mapping and checks the
namespace, class and any named handler method in the target source.
It counts each target file once per project.

| Registration source | PHP files parsed | Sites | Distinct files to keep | Initially missing | Missing with automatic Laravel discovery | Missing with configured roots |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Composer default commands | 280 | 30 | 30 | 0 | 0 | 0 |
| BookStack web and API routes | 1,537 | 348 | 75 | 75 | 0 | 0 |
| phpMyAdmin routes | 722 | 134 | 89 | 89 | 89 | 0 |
| **Total** | **2,539** | **512** | **194** | **164** | **89** | **0** |

These labels establish a reason to keep a file. They cannot establish
that a particular installation invokes a handler. The sample deliberately
targets registration patterns. It provides no population-wide error rate
or evidence about unlabelled files.

- **Commands.** The [launcher](https://github.com/composer/composer/blob/3e38919bc9a2c3c026f2151b5e56d04084ce8f0b/bin/composer#L98)
  constructs the application. We counted the 30 direct constructions in its
  [default command array](https://github.com/composer/composer/blob/3e38919bc9a2c3c026f2151b5e56d04084ce8f0b/src/Composer/Console/Application.php#L609-L640).
  The conditional self-update command is outside the sample.
- **Web and API routes.** The trace reached the [route provider](https://github.com/BookStackApp/BookStack/blob/e3198608d9f6c797ab31fec8b3fa38821ed45f33/app/App/Providers/RouteServiceProvider.php#L49-L72).
  The original trace stopped at two `require base_path(...)` expressions.
  [Laravel discovery](../docs/symbols.md#laravel-route-discovery) now follows
  lines 49 and 72 to the web and API files without configuration. These files
  registered 55 and 21 distinct controllers respectively, with one in common.
  The [provider experiment](#provider-experiment) checks this dependency.
- **Root constant.** The [front controller](https://github.com/phpmyadmin/phpmyadmin/blob/ca3c5e17b041690d585794d4595f2e7250cdd589/index.php#L10-L21)
  conditionally defines `ROOT_PATH`. The trace reached the [dispatcher](https://github.com/phpmyadmin/phpmyadmin/blob/ca3c5e17b041690d585794d4595f2e7250cdd589/libraries/classes/Routing.php#L22),
  where `require ROOT_PATH . 'libraries/routes.php'` stayed dynamic.

The original control added the registration files to `autoload-dev.files`
in temporary manifest copies. The current scorer repeats the experiment
with [configured entry points](../docs/symbols.md#configured-entry-points)
in a temporary `briarpatch.toml` and leaves the manifests unchanged. Both
runs produced the last column. Supplying `routes/web.php` and `routes/api.php`
in BookStack and `libraries/routes.php` in phpMyAdmin recovered paths to
all 164 controllers. No controller was itself configured as an entry point.
The command sample also confirmed all 30 paths with its registration file
explicitly configured.

## Provider experiment

The [initial route trace](https://github.com/kghamilton89/briarpatch/commit/284ceeb6a48c91e03fa1199b6f86d161ef104e22)
reached BookStack's route provider through a redirect in middleware.
The scorer now applies two successive edits to a fresh temporary copy
with no configured entry points. Both runs use the same 75 controller labels.

| BookStack input | Initial route trace | With provider discovery |
| --- | ---: | ---: |
| Original snapshot | 75 | 75 |
| Replace the middleware reference to `RouteServiceProvider::HOME` with a literal | 0 | 75 |
| Also remove the route provider registration from `app/Config/app.php` | 0 | 0 |

The new path starts at the application constructor in `bootstrap/app.php`
on line 14. The subclass's `configPath()` points to `app/Config`. The class
reference on line 144 of `app/Config/app.php` leads to the provider and
then to both route files. The last row verifies that those files do not
become unconditional entry points.

## Laravel route groups

Two more applications exercise a different way of loading a route file.
The [previous trace](https://github.com/kghamilton89/briarpatch/commit/64090fd3f2fec17a2c70acbab950bd93f567cd7b)
reached the registration code in both applications and stopped at `group`.
The [scorer](calibration/file_paths.py) counts local controller files from
the source before inspecting the trace. All results below count distinct
controller files reached, with no configured entry points except in the
column marked **Configured**.

| Sample | PHP files parsed | Local sites | Before | With group support | Configured | Groups detached |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| LinkAce v2.7.0 web and API | 802 | 107 | 0/47 | 47/47 | 47/47 | 0/47 |
| Koel v10.0.0 Subsonic | 1,763 | 51 | 0/51 | 51/51 | 51/51 | 0/51 |

- [LinkAce's provider](https://github.com/Kovah/LinkAce/blob/387ff507ee7910720fba995caf349f1bfe9d3c3d/app/Providers/RouteServiceProvider.php#L79-L94)
  loads web routes through `middleware` and API routes through `prefix` and
  `middleware`. Count direct controller arguments, resource registrations
  and controller-method pairs. Exclude one external log viewer controller.
- [Koel's bootstrap](https://github.com/koel/koel/blob/1cd9caa89911ddf6d781d5bed38111158c590b45/bootstrap/app.php#L30-L39)
  uses a custom closure. Its Subsonic group names a literal file containing
  an [endpoint map](https://github.com/koel/koel/blob/1cd9caa89911ddf6d781d5bed38111158c590b45/routes/subsonic.php#L59-L133).
  Count each controller in that map. The separate web and API loaders
  construct paths dynamically and are outside this sample.

For the last column, replace just the three group arguments with empty
closures in temporary copies. All files remain present. The paths disappear
when the registrations disappear. This tests file discovery only. It cannot
establish which handler runs for a given request.

### Custom routing in Koel

In the same Koel snapshot, `bootstrap/app.php` supplies its own routing
callback. Lines 37 and 38 register commands and broadcast channels
separately. Before this change the callback hid both registrations from
Briarpatch. The channels file was still reachable through a provider.

With no configured entry points, `parse --symbols` now traces
`bootstrap/app.php` → `routes/console.php` → `app/Jobs/RunCommandJob.php`.
It also shows a direct path to `routes/channels.php`. In a temporary copy,
removing the `commands` argument alone dropped both new files from the
trace. Removing only `channels` restored the path through
`app/Providers/BroadcastServiceProvider.php`. Both changes left the
Subsonic registration intact.

## Laravel console commands

In the three pinned applications below, count concrete command classes
under `app/Console/Commands/` independently of the scan. Verify the
namespace and filename against the production mapping. Of the 61 classes,
57 directly extend the imported `Illuminate\Console\Command`. Four Koel
storage commands extend the abstract `SetupStorageCommand` instead.
Exclude that base class and three traits from the command count.

| Application | Registration site | Before | With discovery | Loader removed |
| --- | --- | ---: | ---: | ---: |
| BookStack | `app/Console/Kernel.php` line 29 | 0/17 | 17/17 | 0/17 |
| LinkAce | `app/Console/Kernel.php` line 39 | 0/12 | 12/12 | 0/12 |
| Koel | `bootstrap/app.php` line 30 | 0/32 | 32/32 | 0/32 |

To repeat this comparison, use the [snapshots below](#reproduce) and run
`briarpatch parse <project> --symbols` without configured entry points.
Compare the files with `via` equal to `laravel_command` against the class
list. The four supporting files all have `relation` paths. The previous
[build](https://github.com/kghamilton89/briarpatch/commit/901e5d4b21d02fec9c9341461edfcd79b160f50f)
had no paths to any of these 65 files.

For the last column, remove the directory load in each kernel in a
temporary copy. In Koel change the receiver of `Application::configure`
to an unrelated class. This also disconnects other bootstrap conventions.
As a separate control, leave each loader intact and remove only the
production PSR-4 mapping to `app/`. All 61 command paths disappear again.
These checks establish possible file paths. They cannot establish that
a command ran or was scheduled.

## Laravel authorization policies

The pinned applications use two different ways to select a policy.
We checked the lookup order in the framework revisions locked by
[Koel](https://github.com/laravel/framework/blob/1449bf241017087fbd38c118ecaabef3f6797fdc/src/Illuminate/Auth/Access/Gate.php#L653-L744)
and [LinkAce](https://github.com/laravel/framework/blob/c784622ee7ca60c909fe97bd02acbd26bc1df6ac/src/Illuminate/Auth/Access/Gate.php#L645-L735).

| Sample | Registration | Before | With discovery |
| --- | --- | ---: | ---: |
| Koel v10.0.0 | Matching model and policy classes | 0/13 | 13/13 |
| LinkAce v2.7.0 | Explicit provider mappings | 9/9 | 9/9 |

Use the [snapshots below](#reproduce) without configured entry points
and compare `parse --symbols` with the [previous build](https://github.com/kghamilton89/briarpatch/commit/29c6d6c9e6138daaddf2a4d2848d000bf0ac598f).

- In Koel, list the 13 classes in `app/Policies/*Policy.php`. Remove the
  `Policy` suffix and check each corresponding class in `app/Models/`.
  All 13 model files already had paths. Each new `laravel_policy` step
  points to the matching model declaration. The only other new path
  reaches `app/Enums/Acl/Permission.php` through `UserPolicy`.
- In a temporary Koel copy, register a different policy for `Album` with
  `Gate::policy` in the reachable auth provider. Only the other 12
  conventional paths remain. Replace that registration with
  `Gate::guessPolicyNamesUsing` and all 13 guesses disappear.
- Check LinkAce's [nine mappings](https://github.com/Kovah/LinkAce/blob/387ff507ee7910720fba995caf349f1bfe9d3c3d/app/Providers/AuthServiceProvider.php#L32-L42)
  separately. Each policy keeps its original `class_reference` path
  from the provider. The full symbol report is unchanged.

These counts describe possible class lookups. We did not run either
application or infer which permissions users receive.

## Called and dormant helpers

Each two-file example has one entry point and one helper containing a
`require`. Its target prints a value. Removing the helper's only call makes
the target unused in that closed example. We scored both states without
executing PHP.

| Include form | Called | Dormant |
| --- | --- | --- |
| `__DIR__` plus a literal | Traced | Traced |
| `__DIR__` plus split literals | Traced | Traced |
| `__DIR__` plus a parent path | Traced | Traced |
| `dirname(__FILE__)` plus a literal | Missing | Missing |
| Local variable with an anchored path | Missing | Missing |
| Defined root constant plus a literal | Missing | Missing |
| Local `base_path` helper returning an anchored path | Missing | Missing |

Treating every missing path as an unused file would give four false alarms
among seven called targets and miss three of seven dormant targets. All
seven pairs kept the same result after the call disappeared. File-level
references survive inside uncalled functions.

## Named functions in included files

A developer reviewing a function with no recognised caller can still
learn why its file is loaded. In the [LinkAce snapshot](#laravel-route-groups),
four namespaced test helpers in [one file](https://github.com/Kovah/LinkAce/blob/387ff507ee7910720fba995caf349f1bfe9d3c3d/tests/Support/DnsInterceptStub.php#L13-L35)
had no matching calls in the scan. The [command test](https://github.com/Kovah/LinkAce/blob/387ff507ee7910720fba995caf349f1bfe9d3c3d/tests/Commands/CheckLinksCommandTest.php#L128)
and [controller test](https://github.com/Kovah/LinkAce/blob/387ff507ee7910720fba995caf349f1bfe9d3c3d/tests/Controller/FetchControllerTest.php#L219)
both require the file. The dependency code is outside this scan. We
cannot label the four helpers as used or unused from these sites alone.

For a control, use the [BookStack snapshot](#reproduce). Two command
scripts load [five shared helpers](https://github.com/BookStackApp/BookStack/blob/e3198608d9f6c797ab31fec8b3fa38821ed45f33/dev/licensing/gen-licenses-shared.php).
The scripts call `findLicenseFile`, `findCopyright`, `warn` and
`getWarnings`. The shared file passes `obfuscateEmail(...)` as a callback.

Run `briarpatch review` on a temporary copy of the full tree after each
change below. Make the edits under `dev/licensing/` in order. Never run
the edited scripts.

| Change | Helpers listed | Possible file loads shown |
| --- | ---: | ---: |
| Original sources | 0/5 | 0 |
| Prefix only the five declarations in `gen-licenses-shared.php` with `probe_`. Leave every reference intact. | 5/5 | 0 |
| In `gen-js-licenses` and `gen-php-licenses`, change `require "gen-licenses-shared.php"` to `require __DIR__ . "/gen-licenses-shared.php"`. | 5/5 | 2 |
| Restore the five declaration names. Keep the anchored paths. | 0/5 | 0 |

The original relative paths depend on runtime lookup. Anchoring them
lets the scanner match both files without hiding any broken references.
These are controlled naming mistakes. Deleting the renamed declarations
would leave the calls broken.

### Namespaced callbacks in WP-CLI

In the [99-file WP-CLI sample](linked.md#reproduce), `bb1aa5b` listed
[`escape_csv_value`](https://github.com/wp-cli/wp-cli/blob/bd726eb36f91c108c2bf205504713d497ce5fb06/php/utils.php#L2708)
for review. [Both uses](https://github.com/wp-cli/wp-cli/blob/bd726eb36f91c108c2bf205504713d497ce5fb06/php/utils.php#L555-L572)
build the name with `__NAMESPACE__ . '\escape_csv_value'`.
Run `briarpatch parse <tree> --symbols` on temporary copies of the sample.

| Change to the original | Function review |
| --- | --- |
| None | `referenced` through the inline callback on line 555 and the variable on line 572 |
| Replace only the first expression with `'trim'` | `referenced` through the variable on line 572 |
| Also insert `mutate($callback);` before the second call | `uncertain` with `possible_name` from the assignment on line 571 |
| Replace both expressions with `'trim'` | `no_reference_found` |
| Rename only the declaration | `no_reference_found` for the new name |

At `d79c81a`, the inline callback resolved but the variable stayed dynamic.
Following local assignments inside named functions linked the callback
in the second `array_map` call at line 572, column 26 to the same declaration.
The original review count stayed at 32 because the inline call already
accounted for this function.

## Decision

Keep automatic and configured measurements separate when testing framework
support. Check the source of each automatic path into a registration file
with configured entry points disabled.
A helper name or constant spelling alone cannot establish its value.
Even perfect coverage of these registrations would leave external callers
and dormant function bodies unresolved.

## Reproduce

Use Python 3.9 or later on macOS or Linux. Run from the repository root.
The scorer works offline after the downloads and checks the paths and
contents of PHP files, extensionless files and each root manifest. It
rejects changed inputs, unexpected counts and incomplete scans. Run this
experiment outside CI. No application source is committed.

```sh
set -eu
cargo build --locked --release
corpus=$(mktemp -d target/file-paths.XXXXXX)
fetch() {
  mkdir "$corpus/$1"
  curl -fsSL "https://codeload.github.com/$2/tar.gz/$3" -o "$corpus/$1.tar.gz"
  tar -xzf "$corpus/$1.tar.gz" -C "$corpus/$1" --strip-components=1
}
fetch composer composer/composer 3e38919bc9a2c3c026f2151b5e56d04084ce8f0b
fetch bookstack BookStackApp/BookStack e3198608d9f6c797ab31fec8b3fa38821ed45f33
fetch admin phpmyadmin/phpmyadmin ca3c5e17b041690d585794d4595f2e7250cdd589
python3 research/calibration/file_paths.py "$corpus"
```

To run the independent route group study, use the same shell and `fetch`
function. The Koel archive contains three documentation symlinks. Omit
those Markdown files during extraction to keep the input check strict.

```sh
fetch linkace Kovah/LinkAce 387ff507ee7910720fba995caf349f1bfe9d3c3d
mkdir "$corpus/koel"
curl -fsSL "https://codeload.github.com/koel/koel/tar.gz/1cd9caa89911ddf6d781d5bed38111158c590b45" -o "$corpus/koel.tar.gz"
tar -xzf "$corpus/koel.tar.gz" -C "$corpus/koel" --strip-components=1 --exclude='*/CLAUDE.md'
python3 research/calibration/file_paths.py "$corpus" --route-groups
```

### Laravel support matrix

After both studies above, fetch the three earlier releases in the same
shell. Use the same release binary for all six scans.

```sh
fetch linkace10 Kovah/LinkAce 38261c185dfc10096886de9630e15d2ab5495f05
fetch linkace11 Kovah/LinkAce 4c83ef03cc8d4bdf52eba010765cfdaeb2f461a3
fetch bookstack12 BookStackApp/BookStack cfeb035548fb944d68902d10fb7038ca744fcdcc
python3 research/calibration/file_paths.py "$corpus" --laravel-matrix
```

The [matrix](../docs/laravel.md#verified-applications) uses each lockfile
only to identify the framework version recorded by the project.
The scorer checks the same source digests and complete scan counts as the
other studies. It verifies the provider and route files, reads local
controller registrations and compares concrete command and policy paths
with the application source. The controller check records one missing
method declaration in BookStack 26.03.5 and rejects any change to that
observation. The original studies still require every named action to
appear in its controller.
