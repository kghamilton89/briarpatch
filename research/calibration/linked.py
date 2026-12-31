"""Replay the private method renames offline. See research/linked.md and research/replication.md."""

import argparse
from collections import Counter, defaultdict
import csv
import json
from pathlib import Path
import re
import subprocess
import tempfile

import private_history
import removals
import validation


PREFIX = "briarpatchRenamed"


def rename(tree, case):
    path = (tree / case["path"]).resolve()
    if not path.is_relative_to(tree):
        raise ValueError(f"Unexpected path {path}")
    original = path.read_bytes()
    lines = original.split(b"\n")
    name = case["method"].encode()
    if name.lower() not in lines[int(case["evidence"]) - 1].lower():
        raise ValueError(f"Missing evidence for {case}")
    index = int(case["declaration"]) - 1
    pattern = rb"(\bfunction\s+)" + re.escape(name) + rb"(?=\()"
    lines[index], count = re.subn(pattern, rb"\g<1>" + PREFIX.encode() + name, lines[index])
    if count != 1:
        raise ValueError(f"Expected one declaration for {case}")
    path.write_bytes(b"\n".join(lines))
    return path, original


def score(binary, tree, cases, prefix=""):
    symbols = private_history.scan(binary, tree)
    methods = {
        (s["path"], m["line"], m["name"]): (s["name"], m["private_review"])
        for s in symbols for m in s.get("methods", []) if "private_review" in m
    }
    others = removals.candidates(symbols)
    results = {}
    for case in cases:
        path, name = case["path"], prefix + case["method"]
        line = int(case["declaration"])
        owner, review = methods.pop((path, line, name))
        status = validation.outcome(review)
        if status in validation.CANDIDATES:
            others.subtract([(path, owner, name)])
            status = "candidate"
        if status not in {"candidate", "entry_path", "uncertain"}:
            raise ValueError(f"Unexpected review for {case}")
        results[path, line, owner] = (case["use"], status, review.get("reason"))
    return results, others


def missing_sites(binary, tree):
    output = subprocess.check_output([binary, "review", tree], text=True)
    pattern = (
        r"^(.+?):(\d+):\d+: No declaration found for (.+) "
        r"\((?:(?:self::|\$this\??->) (?:call|callable)|"
        r"(?:self::\$\w+|\$this|current class) callback)\)\.$"
    )
    return set(re.findall(pattern, output, re.MULTILINE))


def replay(binary, tree, cases, review_counts, replication=False):
    for path in tree.rglob("*.php"):
        if PREFIX.lower().encode() in path.read_bytes().lower():
            raise ValueError(f"Probe name collision in {path}")
    before, original = score(binary, tree, cases)
    if review_counts is not None:
        baseline = missing_sites(binary, tree)
        review_counts["original sites"] += len(baseline)
        isolated = {}

    # Check that each renamed declaration gets the same result in isolation.
    individual = {}
    separate = Counter()
    for case in cases:
        path, original_bytes = rename(tree, case)
        result, others = score(binary, tree, [case], PREFIX)
        if review_counts is not None:
            key, = result
            path_key, _, owner = key
            site = (path_key, case["evidence"], f"{owner}::{case['method']}")
            isolated[key] = (site, site in missing_sites(binary, tree) - baseline)
        path.write_bytes(original_bytes)
        individual.update(result)
        separate |= others - original

    for case in cases:
        rename(tree, case)
    after, remaining = score(binary, tree, cases, PREFIX)
    if before.keys() != after.keys():
        raise ValueError("Enclosing class or declaration location changed")
    if individual != after:
        if replication:
            raise ValueError("Declaration outcomes changed when combining renames")
        print("  outcomes changed when combined", individual.items() ^ after.items())
    if review_counts is not None:
        combined = missing_sites(binary, tree) - baseline
        # A stale caller and a candidate declaration may describe the same rename.
        for key, (site, reported) in isolated.items():
            kind, status, reason = after[key]
            if reported != (site in combined):
                raise ValueError(f"Different result after combining renames at {site}")
            review_counts["labelled sites"] += reported
            review_counts["additional labels"] += reported and status != "candidate"
            hit = reported or status == "candidate"
            review_counts["either signal"] += hit
            if replication:
                if before[key][1] == "candidate":
                    raise ValueError(f"Original declaration already flagged at {site}")
                review_counts["declaration hits"] += status == "candidate"
                review_counts["both signals"] += reported and status == "candidate"
                group = "direct" if kind == "direct" else "callback"
                review_counts[group + " hits"] += hit
                review_counts[group + " cases"] += 1
                if not hit:
                    print("  missed", *site, reason)
    added = remaining - original
    print("  other candidates", original.total(), "added", added.total(),
          "dropped", (original - remaining).total())
    for _, owner, name in sorted(added - separate):
        print(f"  only when combined: {owner}::{name}")
    return before, after


def check_incomplete_control(binary, tree, files):
    # This project ships a stub declaring an interface named "iterable".
    run = subprocess.run([binary, "parse", tree, "--symbols"], capture_output=True)
    report = json.loads(run.stdout)
    stub = "lib/WorseReflection/Core/SourceCodeLocator/InternalStubs/Iterator.php"
    if (run.returncode != 2 or report["status"] != "incomplete" or report["ignored"]
            or report["parsed"] != files - 1
            or [(e["path"], e["line"]) for e in report["errors"]] != [(stub, 6)]):
        raise ValueError("Unexpected coverage for the incomplete PHPactor control")
    if any("private_review" in m for s in report["symbols"] for m in s.get("methods", [])):
        raise ValueError("Incomplete scan emitted private reviews")
    print("  excluded incomplete control", report["errors"][0]["message"])


def measure(archives, binary, review=False, replication=False):
    study = Path(__file__).with_name("replication.csv") if replication else Path(__file__)
    review_counts = Counter() if review or replication else None
    labels = defaultdict(list)
    with study.with_suffix(".csv").open(newline="") as file:
        for case in csv.DictReader(file):
            labels[case["sample"]].append(case)
    totals = Counter()
    for line in study.with_suffix(".txt").read_text().splitlines():
        sample, _, revision, source, digest = line.split()
        cases = [] if replication and sample == "graphql" else labels.pop(sample)
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp).resolve()
            files = removals.prepare(archives / f"{revision}.tar.gz", revision, source, tree, digest)
            if replication and sample == "livewire":
                templates = list(tree.rglob("*.blade.php"))
                if len(templates) != 15:
                    raise ValueError("Unexpected Blade template count")
                for path in templates:
                    path.unlink()
                files -= len(templates)
            print(sample, files)
            if replication and sample == "phpactor":
                check_incomplete_control(binary, tree, files)
                continue
            before, after = replay(binary, tree, cases, review_counts, replication)
            for stage, results in [("original", before), ("renamed", after)]:
                print(" ", stage, dict(Counter(status for _, status, _ in results.values())))
                for kind, status, reason in results.values():
                    totals[stage, kind, status, reason or ""] += 1
    if labels:
        raise ValueError(f"Missing projects: {sorted(labels)}")
    for key, count in sorted(totals.items()):
        print(*key, count)
    if review_counts is not None:
        print("review", dict(review_counts))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("--binary", default="target/release/briarpatch")
    parser.add_argument("--review", action="store_true", help="Also check stale method references")
    parser.add_argument("--replication", action="store_true",
                        help="Check both signals on the fresh project sample")
    args = parser.parse_args()
    measure(args.archives, args.binary, args.review, args.replication)
