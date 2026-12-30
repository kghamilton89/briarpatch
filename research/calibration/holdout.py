"""Replay the callback study offline. See research/callback-holdout.md."""

import argparse
from collections import Counter, defaultdict
from contextlib import contextmanager
import csv
import json
from pathlib import Path
import tempfile

import private_history
import removals
import validation


def references(case):
    return [int(n) for n in case["references"].split()]


def change(line, name, variation):
    short = f"[$this, '{name}']"
    long = f"array($this, '{name}')"
    callback, = (value for value in (short, long) if line.count(value) == 1)
    closure = "static fn () => null"
    if variation == "conditional":
        return line.replace(callback, f"random_int(0, 1) ? {callback} : {closure}")
    if variation == "local":
        return f"$bpCallback = {callback}; " + line.replace(callback, "$bpCallback")

    table = f"$bpKey = 0; $bpTable = [{callback}]; "
    read = "$bpTable[$bpKey]"
    if variation == "data":
        return table + f"$bpData = {read}; " + line.replace(callback, closure)
    return table + line.replace(callback, read)


@contextmanager
def varied(tree, cases, variation):
    originals = {}
    try:
        for case in cases:
            path = tree / case["path"]
            contents = path.read_bytes()
            originals.setdefault(path, contents)
            lines = contents.decode().split("\n")
            for n in references(case):
                lines[n - 1] = change(lines[n - 1], case["method"], variation)
            path.write_bytes("\n".join(lines).encode())
        yield
    finally:
        for path, contents in originals.items():
            path.write_bytes(contents)


def score(report, cases):
    methods = {
        (symbol["path"], method["line"], method["name"]): (i, j, method["private_review"])
        for i, symbol in enumerate(report["symbols"])
        for j, method in enumerate(symbol.get("methods", [])) if "private_review" in method
    }
    sites = defaultdict(list)
    for site in report.get("callback_arguments", []):
        sites[site["path"], site["line"]].append(site)

    counts = Counter()
    for case in cases:
        path, name = case["path"], case["method"]
        owner, method, review = methods[path, int(case["declaration"]), name]
        counts[f"{case['use']} {validation.outcome(review)}"] += 1
        if case["use"] != "builtin":
            continue
        for line in references(case):
            args = sites[path, line]
            linked = [a for a in args if a["kind"] == "method"]
            if not linked:
                print("    no link", path, line, name)
                continue
            link, = linked
            if (link.get("name"), link.get("target"), link.get("method")) != (name, owner, method):
                raise ValueError(f"Unexpected target at {path}:{line}")
            dynamic = {a["column"] for a in args if a["kind"] == "dynamic"}
            counts["links"] += 1
            if link["column"] in dynamic and link.get("table_entry", {}).get("line") == line:
                counts["paired"] += 1
    return counts


def compare(before, after):
    for title, getter in [
        ("candidates", lambda r: removals.candidates(r["symbols"])),
        ("callbacks", lambda r: Counter(json.dumps(a, sort_keys=True)
                                        for a in r.get("callback_arguments", []))),
    ]:
        old, new = getter(before), getter(after)
        print(" ", title, old.total(), new.total())
        for sign, delta in [("-", old - new), ("+", new - old)]:
            for item in delta.elements():
                print("   ", sign, item)


def verify_labels(tree, cases):
    for case in cases:
        path = (tree / case["path"]).resolve()
        if not path.is_relative_to(tree.resolve()):
            raise ValueError(f"Unexpected path {path}")
        text = path.read_text()
        lines = text.split("\n")
        if any(f"$bp{v}" in text for v in ("Key", "Table", "Data", "Callback")):
            raise ValueError(f"Name collision in {path}")
        if any(case["method"] not in lines[n - 1] for n in references(case)):
            raise ValueError(f"Missing reference in {path}")


def measure(archives, binaries):
    labels = defaultdict(list)
    with Path(__file__).with_suffix(".csv").open(newline="") as file:
        for case in csv.DictReader(file):
            labels[case["sample"]].append(case)
    totals = defaultdict(Counter)
    for line in Path(__file__).with_suffix(".txt").read_text().splitlines():
        sample, _, revision, source, digest = line.split()
        cases = labels.pop(sample, [])
        probes = [case for case in cases if case["use"] == "builtin"]
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp)
            files = removals.prepare(archives / f"{revision}.tar.gz", revision, source, tree, digest)
            print(sample, files)
            verify_labels(tree, cases)
            reports = [private_history.scan_report(binary, tree) for binary in binaries]
            compare(*reports)
            for build, report in enumerate(reports):
                totals[build, "original"].update(score(report, cases))
            if not probes:
                continue
            for variation in ("conditional", "local", "table", "data"):
                with varied(tree, probes, variation):
                    for build, binary in enumerate(binaries):
                        print(" ", build, variation)
                        report = private_history.scan_report(binary, tree)
                        totals[build, variation].update(score(report, probes))
    if labels:
        raise ValueError(f"Missing projects: {sorted(labels)}")
    for key, counts in sorted(totals.items()):
        print(*key, dict(counts))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("binaries", nargs=2)
    args = parser.parse_args()
    measure(args.archives, args.binaries)
