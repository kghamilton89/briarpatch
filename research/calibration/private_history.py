"""Score source-labelled private methods offline. See research/private-history.md."""

import argparse
from collections import Counter, defaultdict
import csv
from hashlib import sha256
import json
from pathlib import Path
import subprocess


# Hash the full PHP input, including names. A change outside a labelled class
# could change linkage without moving any of the labelled declarations.
TREES = {
    "dbal/src": "1836696ff6bf7c4890f510b0ca639d2c8ba2f07f3bccf26b68e326764f9f1d13",
    "twig/src": "ad0e3a26a43ccf09cc2cd5670dcd4add31031edc7adbf07e967a7969044cb635",
    "phpunit/src": "a55ee8a367ca8f06d8d861810db1b238619fc5b27d4cbc35030f657112173c22",
    "admin/libraries/classes": "c9862dcf8d838d2aec54360ab90c2a43178bd2a8749e838622679451f5579712",
    "fixed/libraries/classes": "ea85ac0c05ceac1ae384c79f91196e4e677b56170d8b1240a8e5c8ca4d92bdbd",
}
PHPUNIT_ERRORS = {
    "Framework/MockObject/Builder/Match.php",
    "Framework/MockObject/Builder/ParametersMatch.php",
}


def labels():
    cases = defaultdict(dict)
    with Path(__file__).with_name("private_labels.csv").open(newline="") as file:
        for row in csv.DictReader(file):
            key = row["class"], row["method"]
            sample = cases[row["sample"]]
            if key in sample or row["label"] not in {"called", "removed", "renamed"}:
                raise ValueError(f"Duplicate or invalid label for {key}")
            sample[key] = row["label"], int(row["evidence_line"])
    if sum(map(len, cases.values())) != 45 or set(cases) != {p.split("/")[0] for p in TREES}:
        raise ValueError("Unexpected label set")
    return cases


def verify_tree(root, expected):
    digest = sha256()
    for path in sorted(root.rglob("*.php")):
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Expected regular file at {path}")
        digest.update(path.relative_to(root).as_posix().encode() + b"\0")
        digest.update(sha256(path.read_bytes()).digest())
    if digest.hexdigest() != expected:
        raise ValueError(f"Source mismatch in {root}")


def scan(binary, root, allow_legacy=False):
    report = scan_report(binary, root, allow_legacy)
    return None if report is None else report["symbols"]


def scan_report(binary, root, allow_legacy=False):
    run = subprocess.run([binary, "parse", root, "--symbols"], stdout=subprocess.PIPE,
                         env={"PATH": ""}, check=False)
    report = json.loads(run.stdout)
    errors = report["errors"]
    files = sum(1 for _ in root.rglob("*.php"))
    if report["parsed"] + len(errors) != files or report["ignored"]:
        raise ValueError(f"Unexpected scan coverage in {root}")
    if (allow_legacy and run.returncode == 2 and report["status"] == "incomplete"
            and len(errors) == len(PHPUNIT_ERRORS)
            and {e["path"] for e in errors} == PHPUNIT_ERRORS):
        if any("private_review" in m for s in report["symbols"] for m in s.get("methods", [])):
            raise ValueError("Incomplete scan emitted private reviews")
        return None
    if run.returncode or errors or report["status"] != "passed":
        raise ValueError(f"Incomplete scan of {root}: {errors[:2]}")
    return report


def check_evidence(lines, method, label, line):
    name = method["name"]
    evidence = lines[line - 1]
    if label == "called":
        if not any(f"{op}{name}(" in evidence for op in ("->", "::")):
            raise ValueError(f"Missing caller for {name} at line {line}")
    elif method["line"] != line or f"function {name}(" not in evidence:
        raise ValueError(f"Missing declaration for {name} at line {line}")


def score(root, symbols, cases):
    classes = {name for name, _ in cases}
    seen = set()
    counts = Counter()
    for symbol in symbols:
        if symbol["name"] not in classes:
            continue
        path = root / symbol["path"]
        if not path.resolve().is_relative_to(root.resolve()):
            raise ValueError("Unexpected path in report")
        lines = path.read_text(encoding="utf-8").splitlines()
        for method in symbol["methods"]:
            key = symbol["name"], method["name"]
            if key not in cases:
                continue
            if key in seen:
                raise ValueError(f"Duplicate declaration for {key}")
            seen.add(key)
            label, line = cases[key]
            check_evidence(lines, method, label, line)
            review = method["private_review"]
            outcome = review.get("reachability", review["status"])
            if outcome not in {"entry_path", "uncertain", "no_entry_path", "no_reference_found"}:
                raise ValueError(f"Unknown outcome for {key}")
            counts[label, outcome] += 1
            if label != "called" or outcome != "entry_path":
                reason = f" ({review['reason']})" if "reason" in review else ""
                print(f"  {key[0]}::{key[1]} {label} -> {outcome}{reason}")
    if seen != set(cases):
        raise ValueError(f"Missing methods: {set(cases) - seen}")
    return counts


def measure(corpus, binary):
    by_sample = labels()
    totals = Counter()
    for directory, expected in TREES.items():
        root = corpus / directory
        cases = by_sample[directory.split("/")[0]]
        verify_tree(root, expected)
        symbols = scan(binary, root, allow_legacy=directory == "phpunit/src")
        if symbols is None:
            print(directory, "incomplete (legacy Match interface), unscored:", len(cases))
            continue
        counts = score(root, symbols, cases)
        print(directory, dict(sorted(counts.items())))
        totals.update(counts)
    print("Full trees only", dict(sorted(totals.items())))

    # Report the two narrower scopes independently, even if a future parser
    # accepts the complete PHPUnit snapshot. Never count the same label twice.
    remaining = by_sample["phpunit"].copy()
    for directory in ("Runner", "Util/Annotation"):
        root = corpus / "phpunit/src" / directory
        namespace = "PHPUnit\\" + directory.replace("/", "\\") + "\\"
        cases = {k: v for k, v in remaining.items() if k[0].startswith(namespace)}
        for key in cases:
            del remaining[key]
        counts = score(root, scan(binary, root), cases)
        print("PHPUnit subtree only", directory, dict(sorted(counts.items())))
    if remaining:
        raise ValueError(f"Unscored PHPUnit subtree labels: {remaining}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--binary", default="target/release/briarpatch")
    args = parser.parse_args()
    measure(args.corpus, args.binary)
