"""Replay the source edits and original reviews in research/fresh.md offline."""

import argparse
from collections import Counter, defaultdict
import csv
import json
from pathlib import Path
import re
import subprocess
import tempfile

from removals import prepare


HERE = Path(__file__).parent


def scan(binary, tree):
    return subprocess.check_output([binary, "review", "."], cwd=tree, text=True)


def symbols(binary, tree):
    return json.loads(subprocess.check_output([binary, "parse", ".", "--symbols"], cwd=tree))


def lookup(graph, case):
    location = case["path"], int(case["call"]), int(case["column"]), case["method"]
    sites = (site for group in ("static_calls", "instance_calls", "callable_references")
             for site in graph.get(group, []))
    match, = (site for site in sites
              if (site["path"], site["line"], site["column"], site.get("name")) == location)
    return match


def check_target(graph, case):
    site = lookup(graph, case)
    owner = graph["symbols"][site["target"]]
    method = owner["methods"][site["method"]]
    expected = case["declaration"], case["owner"], int(case["line"]), case["method"]
    if (owner["path"], owner["name"], method["line"], method["name"]) != expected:
        raise ValueError(f"Different original target for {case}")


def rename(tree, case):
    path = tree / case["declaration"]
    caller = tree / case["path"]
    if not all(p.resolve().is_relative_to(tree) for p in (path, caller)):
        raise ValueError(path)
    body = path.read_bytes()
    name = case["method"].encode()
    source = caller.read_bytes().split(b"\n")
    call = source[int(case["call"]) - 1][int(case["column"]) - 1:]
    if not call.startswith(name + b"("):
        raise ValueError(f"Unexpected reference in {case}")
    lines = body.split(b"\n")
    index = int(case["line"]) - 1
    lines[index], count = re.subn(
        rb"(\bfunction\s+)" + re.escape(name) + rb"(?=\()", rb"\1bpAudit" + name, lines[index]
    )
    if count != 1 or b"bpaudit" in body.lower():
        raise ValueError(f"Unexpected declaration in {case}")
    path.write_bytes(b"\n".join(lines))
    return path, body


def score(text, case, prefix=""):
    location = "{path}:{call}:{column}: ".format(**case)
    missing = location + "No declaration found for {owner}::{method} (".format(**case)
    declaration = "{declaration}:{line}:".format(**case)
    candidate = f": {case['owner']}::{prefix}{case['method']} — "
    lines = text.splitlines()
    return (
        any(line.startswith(missing) for line in lines),
        any(line.startswith(declaration) and candidate in line for line in lines),
    )


def replay(tree, cases, binaries, totals):
    originals = [scan(binary, tree) for binary in binaries]
    graph = symbols(binaries[1], tree)
    for case in cases:
        check_target(graph, case)
        if any(any(score(text, case)) for text in originals):
            raise ValueError(f"Original flagged in {case}")
        path, body = rename(tree, case)
        try:
            if lookup(symbols(binaries[1], tree), case)["status"] != case["after"]:
                raise ValueError(f"Changed lookup for {case}")
            for key, binary in zip(("base", "head"), binaries, strict=True):
                call, unused = score(scan(binary, tree), case, "bpAudit")
                expected = int(case[key + "_call"]), int(case[key + "_unused"])
                if (call, unused) != expected:
                    raise ValueError(f"Changed result for {key} in {case}")
                if case["after"] != "candidate":
                    totals[key].update(probes=1, calls=call, unused=unused, either=call or unused)
        finally:
            path.write_bytes(body)
    if originals != [scan(binary, tree) for binary in binaries]:
        raise ValueError("Restored review changed")
    return originals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("beta", type=Path)
    parser.add_argument("head", type=Path)
    args = parser.parse_args()
    binaries = [args.beta.resolve(), args.head.resolve()]
    cases = defaultdict(list)
    with (HERE / "fresh.csv").open(newline="") as file:
        for case in csv.DictReader(file):
            cases[case["sample"]].append(case)
    totals = defaultdict(Counter)
    for row in (HERE / "fresh.txt").read_text().splitlines():
        sample, _, revision, source, digest = row.split()
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp).resolve()
            prepare(args.archives / f"{revision}.tar.gz", revision, source, tree, digest)
            print(sample, flush=True)
            base, head = replay(tree, cases.pop(sample), binaries, totals)
            if base != head:
                raise ValueError(f"Original text changed for {sample}")
            print(head, end="")
    if cases:
        raise ValueError(f"Unmatched samples: {sorted(cases)}")
    for key, counts in totals.items():
        print(key, dict(counts))


if __name__ == "__main__":
    main()
