"""Replay the private method renames offline. See research/linked.md."""

import argparse
from collections import Counter, defaultdict
import csv
from pathlib import Path
import re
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


def replay(binary, tree, cases):
    for path in tree.rglob("*.php"):
        if PREFIX.lower().encode() in path.read_bytes().lower():
            raise ValueError(f"Probe name collision in {path}")
    before, original = score(binary, tree, cases)

    # Check that each renamed declaration gets the same result in isolation.
    individual = {}
    separate = Counter()
    for case in cases:
        path, original_bytes = rename(tree, case)
        result, others = score(binary, tree, [case], PREFIX)
        path.write_bytes(original_bytes)
        individual.update(result)
        separate |= others - original

    for case in cases:
        rename(tree, case)
    after, remaining = score(binary, tree, cases, PREFIX)
    if before.keys() != after.keys():
        raise ValueError("Enclosing class or declaration location changed")
    if individual != after:
        print("  outcomes changed when combined", individual.items() ^ after.items())
    added = remaining - original
    print("  other candidates", original.total(), "added", added.total(),
          "dropped", (original - remaining).total())
    for _, owner, name in sorted(added - separate):
        print(f"  only when combined: {owner}::{name}")
    return before, after


def measure(archives, binary):
    labels = defaultdict(list)
    with Path(__file__).with_suffix(".csv").open(newline="") as file:
        for case in csv.DictReader(file):
            labels[case["sample"]].append(case)
    totals = Counter()
    for line in Path(__file__).with_suffix(".txt").read_text().splitlines():
        sample, _, revision, source, digest = line.split()
        cases = labels.pop(sample)
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp).resolve()
            files = removals.prepare(archives / f"{revision}.tar.gz", revision, source, tree, digest)
            print(sample, files)
            before, after = replay(binary, tree, cases)
            for stage, results in [("original", before), ("renamed", after)]:
                print(" ", stage, dict(Counter(status for _, status, _ in results.values())))
                for kind, status, reason in results.values():
                    totals[stage, kind, status, reason or ""] += 1
    if labels:
        raise ValueError(f"Missing projects: {sorted(labels)}")
    for key, count in sorted(totals.items()):
        print(*key, count)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("--binary", default="target/release/briarpatch")
    args = parser.parse_args()
    measure(args.archives, args.binary)
