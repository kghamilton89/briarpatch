"""Replay paired PHP revisions offline. See research/removals.md."""

import argparse
from collections import Counter, defaultdict
import csv
from hashlib import sha256
from pathlib import Path
import tarfile
import tempfile

import private_history
import validation


def labels():
    cases = defaultdict(dict)
    with Path(__file__).with_name("removal_labels.csv").open(newline="") as file:
        for row in csv.DictReader(file):
            sample = cases[row["sample"]]
            key = row["class"], row["method"]
            if key in sample:
                raise ValueError(f"Duplicate label for {key}")
            after = row["after_line"]
            sample[key] = int(row["before_line"]), None if after == "-" else int(after)
    return cases


def prepare(archive, revision, source, tree, expected):
    files, _ = validation.prepare(archive, revision, [source], tree)
    with tarfile.open(archive, "r|gz") as tar:
        for entry in tar:
            if (entry.isfile() and entry.name.count("/") == 1
                    and entry.name.endswith("/composer.json")):
                (tree / "composer.json").write_bytes(tar.extractfile(entry).read())
                break
    # Include the manifest and configuration as well as PHP names and bytes.
    digest = sha256()
    for path in sorted(tree.rglob("*")):
        if path.is_file():
            digest.update(path.relative_to(tree).as_posix().encode() + b"\0")
            digest.update(sha256(path.read_bytes()).digest())
    if digest.hexdigest() != expected:
        raise ValueError(f"Source mismatch for {revision}")
    return files


def score(tree, symbols, stage, cases):
    expected = {}
    for key, (before, after) in cases.items():
        if stage == "before":
            expected[key] = ("removed" if after is None else "called", before)
        elif after is not None:
            expected[key] = ("called", after)
    # Verify the class still exists even when its only private method was removed.
    for owner in {owner for owner, _ in cases}:
        symbol, = (s for s in symbols if s["name"] == owner)
        for method in symbol.get("methods", []):
            key = owner, method["name"]
            if key in cases and key not in expected:
                raise ValueError(f"Still declared after removal: {key}")
    return private_history.score(tree, symbols, expected)


def candidates(symbols):
    # Moving a method down the file should not count as a new candidate.
    return Counter(
        (symbol["path"], symbol["name"], method["name"])
        for symbol in symbols
        for method in symbol.get("methods", [])
        if "private_review" in method
        and validation.outcome(method["private_review"]) in validation.CANDIDATES
    )


def measure(archives, binary):
    cases = labels()
    pending = {(sample, stage) for sample in cases for stage in ("before", "after")}
    totals = defaultdict(Counter)
    lists = defaultdict(dict)
    for line in Path(__file__).with_name("removals.txt").read_text().splitlines():
        sample, stage, _, source, revision, expected = line.split()
        pending.remove((sample, stage))
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp).resolve()
            files = prepare(archives / f"{revision}.tar.gz", revision, source, tree, expected)
            symbols = private_history.scan(binary, tree)
            counts = score(tree, symbols, stage, cases[sample])
            lists[sample][stage] = candidates(symbols)
            print(sample, stage, files, dict(sorted(counts.items())))
            totals[stage].update(counts)
    if pending:
        raise ValueError(f"Missing revisions: {sorted(pending)}")
    for sample, pair in lists.items():
        before, after = pair["before"], pair["after"]
        print(sample, "candidates", sum(before.values()), "->", sum(after.values()),
              "dropped", sum((before - after).values()), "added", sum((after - before).values()))
    for stage, counts in totals.items():
        print(stage, dict(sorted(counts.items())))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("--binary", default="target/release/briarpatch")
    args = parser.parse_args()
    measure(args.archives, args.binary)
