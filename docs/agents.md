# Use an editor or agent

From a PHP project root, run `briarpatch --version`. Prefer
`vendor/bin/briarpatch` for a project-local installation. The overview
and ranked groups require beta.4. On beta.3 run `briarpatch review . --format json`
and, if configured, `briarpatch check . --report-only --format json`.

If installation is part of the task, use [Composer](composer.md) from the
project root. For a read-only request, leave dependencies and lockfiles alone.

```sh
composer require --dev briarpatch/briarpatch:@beta
vendor/bin/briarpatch --format json
```

For read-only reviews, leave project settings unchanged. Development builds
after beta.4 support [`defer --dry-run`](reference.md#defer-a-finding)
to preview an exception when a developer asks for one.

## Class review

In development builds after beta.4, use [internal class review](reference.md#review-internal-classes)
only when the developer identifies an application-only directory with
statically visible callers. Preserve project scope. Report all
`coverage.classes.withheld` reasons and the possible container call counts
in `coverage.classes.container_calls`. Check [Laravel and Blade coverage](reference.md#laravel-and-blade)
when available. Report unresolved templates separately from container
calls. Use the [blocker breakdown](reference.md#why-class-candidates-were-withheld)
to explain the largest groups. Each unresolved view contributes only its
first unsupported construct. Other dynamic lookups can still withhold results. Verify framework
registration before proposing removal. For class findings marked
`non_final`, check for external subclasses and generated proxies. The
`coverage.classes.non_final` count is included in the review totals.

Keep [public method name evidence](reference.md#public-method-name-evidence)
separate from findings. Report withheld counts and reasons. A single
spelling cannot establish that a method is unused. Never recommend removal
based on this list. For `coverage.classes.public_methods.test_only_references`,
cite the [calls under tests/](reference.md#public-method-calls-under-tests)
and verify whether the files also serve production or integration workflows.
Do not infer that the tests ran or the feature is obsolete.

Report [test reference locations](reference.md#direct-references-under-tests)
separately from unused-code findings. Check whether a test utility or UAT
runner intentionally consumes the class. A class listed in
`coverage.classes.test_only_references` has observed callers. Do not
recommend deleting it on that evidence.

## Give a coding agent a scoped task

> Run a read-only Briarpatch overview. Check whether it completed and tell
> me which limits were used. Show the top five groups with file and line,
> the evidence for each, and a concrete first test. Identify uncertainty
> and disabled rules. Report which declarations were outside unused-code
> review, or say when coverage is unavailable. Verify callers before recommending removal. Leave
> my files, dependencies and policy unchanged.

For beta.4 or later, check the installed `briarpatch --help`. If the
overview usage line containing `--format json` also lists `--top N`, run
`briarpatch --format json --top 5` for triage. Otherwise, or for a full
report, run `briarpatch --format json`. When `selection` is present, follow
`priorities` to find the requested groups. The report can include linked
evidence from other files. An empty selection says nothing about the rest
of the project.

Check exit status and the
[overview fields](reference.md#read-the-overview) before selecting evidence.
To keep the response small, this Python example prints only the first five
groups. It reads a complete overview on standard input.

```python
import json
import sys

report = json.load(sys.stdin)
if report.get("kind") != "overview" or report.get("status") != "complete":
    sys.exit("Expected a complete overview. Inspect the scan errors.")
print(report["parsed"], report["configuration"], report["review"]["uncertain"])
print("Unused-code coverage", report["review"].get("coverage", "unavailable"))
for group in report["priorities"][:5]:
    if "review" in group:
        print(report["review"]["findings"][group["review"]])
    else:
        if "shared_block" in group:
            block = group["shared_block"]
            print("Shared tokens", block["score"], "copies", len(block["evidence"]))
            for copy in block["evidence"]:
                print(copy["path"], copy["line"], copy["end_line"])
            continue
        if "cognitive_priority" in group:
            print("Cognitive priority", group["cognitive_priority"])
        if "enclosing_symbol" in group:
            print("Inside", group["enclosing_symbol"])
        if "related_duplication" in group:
            link = group["related_duplication"]
            copies = report["findings"][link["finding"]]["evidence"]
            other = copies[link["other_copy"]]
            print("Shared code with", other["path"], other["line"])
        for index in group["findings"]:
            item = report["findings"][index]
            at = item["evidence"][group["primary_copy"]] if "primary_copy" in group else item
            print(at["path"], at["line"], item["rule"], item["score"], item["limit"])
```

For [shared duplicates](reference.md#shared-duplicate-blocks), compare the
common range across copies. Inspect the longer individual matches in
`findings` before deciding how much code could be shared.

In development builds after beta.4, [cognitive priority](reference.md#cognitive-priority)
guides reading order. Even a critical score needs judgement before editing.
The overview may include the enclosing method or
function and one related duplicate group. Inspect both copies before
suggesting a shared implementation. Count the duplicate finding once,
even if both complexity groups link to it.

## Verify a refactor

In development builds after beta.4, start with a clean working tree so
`HEAD` is the version before the edit. From your project root, run

```sh
briarpatch --format json --top 5
```

Check for a complete scan. Pick one group from `priorities` and record
the file, symbol, rule, score and limit. Read the source and identify a
behaviour test before editing. Run that test before and after the change.
Keep the same limits and exclusions throughout.

Before committing, compare the working tree with the original commit and
repeat the overview to check the surrounding code.

```sh
briarpatch audit --base HEAD --format json
briarpatch --format json --top 5
```

If you already committed, replace `HEAD` with the commit immediately
before the work. For a pull request, use the intended base revision.

- **Exit 2** means the audit is incomplete. Inspect the errors first.
- **Exit 1** means the audit failed. Read `findings` even if other scores
  improved. A `previous_score` identifies an increase. A finding without
  one can be new or unmatched.
- **Exit 0** means the function audit passed. Check
  [`audit.improvements`](reference.md#compare-changes) for measured decreases.
  With a limit of 2, a drop from 3 to 2 has `resolved: true`. A lower score
  that still exceeds the limit has `resolved: false`.

Development builds after beta.4 can compare an edited closure when only
its body changed and it is the sole direct closure in a unique named
function or method. See [closure matching](reference.md#compare-changes).
Other edits can break the match even when a score dropped.
Check `baseline.stale` alongside the new findings and inspect the enclosing
function in both versions. A stale entry alone cannot prove resolution.
The same applies to disappearing from the top five. Use a full overview
to check duplication and advisory findings outside the shortlist.

Before recommending a split, identify which decisions it would remove or
localise. Check the resulting call sites, argument lists and types. Moving
the same decisions into helpers can lower a function score while making
the workflow harder to follow. Explain the trade-off and name a behaviour
test that would catch a regression.

## Run from VS Code

Add this task to the `tasks` array of `.vscode/tasks.json`. Use the
installed executable name or the path to your Composer binary. Run
**Tasks → Run Task → Briarpatch overview** from the command palette.

```json
{
  "label": "Briarpatch overview",
  "type": "process",
  "command": "briarpatch",
  "args": ["--top", "5", "--verbose"],
  "options": { "cwd": "${workspaceFolder}" },
  "problemMatcher": []
}
```

Change the arguments to `["--path", "src", "--rule", "nesting", "--all"]`
to work through a single rule in a directory.
