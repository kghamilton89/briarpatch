"""Offline large-project release check. See research/first-run.md for the revision."""

import argparse
import json
import os
from pathlib import Path
from statistics import median

from performance import invoke


def overview(binary, args, expected):
    elapsed, peak, (code, stdout, stderr) = invoke(binary, [*args, "--format", "json"])
    if code != expected or stderr:
        raise ValueError(f"Unexpected exit {code} or diagnostic {stderr[:200]!r}")
    return elapsed, peak, json.loads(stdout)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive_root", type=Path)
    args = parser.parse_args()
    binary = str(Path("target/release/briarpatch").resolve(strict=True))
    os.chdir(args.archive_root)
    _, _, full = overview(binary, [], 2)
    errors = [(e["path"], e["line"]) for e in full["errors"]]
    if (full["status"] != "incomplete" or full["priorities"] or full["review"]["findings"]
            or errors != [("build/stubs/imagick.php", 448), ("build/stubs/intl.php", 3101)]):
        raise ValueError("Check the archive revision and the full-scan diagnostics")

    times, peaks = [], []
    reference = None
    for _ in range(3):
        elapsed, peak, report = overview(binary, ["--exclude", "build/stubs"], 0)
        if reference is not None and report != reference:
            raise ValueError("Ranked evidence changed between runs")
        reference = report
        times.append(elapsed)
        peaks.append(peak)

    review = report["review"]
    groups = report["priorities"]
    if (report["status"] != "complete" or report["errors"] or review["excluded"] != ["build/stubs"]
            or (report["parsed"], len(report["findings"]), len(review["findings"]), len(groups))
            != (6144, 2682, 17, 2008)):
        raise ValueError("Review changes to the selected scope and evidence")
    health = sorted(i for group in groups for i in group.get("findings", []))
    advisory = sorted(group["review"] for group in groups if "review" in group)
    if health != list(range(len(report["findings"]))) or advisory != list(range(len(review["findings"]))):
        raise ValueError("Ranking dropped or repeated a finding")
    if not any(group.get("source") == "migration" for group in groups):
        raise ValueError("Check why migration findings lost their source label")
    print(f"Scoped JSON median {median(times):.0f} ms, peak {max(peaks):.1f} MiB")
    if any("source" in group for group in groups[:5]):
        raise ValueError("Check why support code displaced project code in the first five")
    for group in groups[:5]:
        item = (review["findings"][group["review"]] if "review" in group
                else report["findings"][group["findings"][0]])
        if "primary_copy" in group:
            item = item["evidence"][group["primary_copy"]]
        print(f'{item["path"]}:{item["line"]}')


if __name__ == "__main__":
    main()
