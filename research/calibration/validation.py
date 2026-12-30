"""Offline checks on pinned PHP snapshots. Only regular source files enter temporary trees."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import tempfile

import private_methods as probes


PINS = Path(__file__).with_name("validation.txt")
SKIP = {"tests", "test", "fixtures", "vendor", "node_modules", ".git"}
OTHER = {".inc", ".module", ".install", ".theme", ".profile", ".phtml", ".engine"}
CONFIG = """max_function_lines = 80
max_parameters = 7
max_nesting = 4
max_cyclomatic_complexity = 15
max_cognitive_complexity = 15
max_duplicate_tokens = 99
"""


def prepare(archive, revision, roots, tree):
    """Select production source paths without following links or running project code."""
    files = other = 0
    with tarfile.open(archive, "r|gz") as tar:
        for member in tar:
            if not member.isfile():
                continue
            top, *parts = PurePosixPath(member.name).parts
            if not top.endswith("-" + revision) or ".." in parts:
                raise ValueError(f"Unexpected path in {archive}")
            path = PurePosixPath(*parts)
            if not any(path.is_relative_to(root) for root in roots):
                continue
            if any(part.lower() in SKIP for part in path.parts[:-1]):
                continue
            if path.suffix.lower() in OTHER:
                with tar.extractfile(member) as src:
                    if re.search(rb"<\?(?:php\b|=)", src.read(), re.I):
                        other += 1
            if path.suffix.lower() != ".php":
                continue
            out = tree / path
            out.parent.mkdir(parents=True, exist_ok=True)
            with out.open("xb") as dst, tar.extractfile(member) as src:
                dst.write(src.read())
            files += 1
    if not files:
        raise ValueError(f"Empty selection in {archive}")
    (tree / "briarpatch.toml").write_text(CONFIG)
    return files, other


LABELS = PINS.with_name("validation-labels.txt")
CANDIDATES = {"no_reference_found", "no_entry_path"}


def outcome(review):
    return review.get("reachability", review["status"])


def check_labels(project, tree, report):
    for line in LABELS.read_text().splitlines():
        sample, kind, path, name, row, caller, site = line.split()
        if sample != project:
            continue
        evidence = (tree / caller).read_bytes().split(b"\n")[int(site) - 1]
        if name.encode() not in evidence:
            raise ValueError(f"Changed evidence for {name}")
        if kind == "function":
            item, = (f for f in report.get("functions", [])
                     if f["path"] == path and f["line"] == int(row)
                     and f["name"].split("\\")[-1] == name)
            status = outcome(item["function_review"])
        else:
            (i, j, method), = (
                (i, j, m) for i, s in enumerate(report["symbols"]) if s["path"] == path
                for j, m in enumerate(s.get("methods", []))
                if m["line"] == int(row) and m["name"] == name and m["visibility"] == kind
            )
            if kind == "private":
                status = outcome(method["private_review"])
            else:
                linked = any(
                    (ref.get("target"), ref.get("method")) == (i, j)
                    for key in ("static_calls", "instance_calls", "callable_references", "callback_arguments")
                    for ref in report.get(key, [])
                )
                status = "linked" if linked else "unlinked"
        print("  control", name, status)


def sample(classes):
    def rank(symbol):
        key = symbol["path"] + "\n" + symbol["name"]
        return hashlib.sha256(key.encode()).digest()

    return sorted(classes, key=rank)[:100]


def paired(binary, tree, files, classes):
    selected = sample(classes)
    changes = probes.plan(tree, selected)
    print("  classes", len(classes), "sampled", len(selected))
    for label in ("unused", "direct", "callback", "variable"):
        probes.insert(changes, *probes.CASES[label])
        after = sample(probes.scan(binary, tree, files))
        counts = probes.measure(after, len(selected))
        print(" ", label, sum(counts[k] for k in CANDIDATES), dict(sorted(counts.items())))


def run(binary, tree, command, *args):
    process = subprocess.run([binary, command, tree, *args], env={"PATH": ""},
                             capture_output=True, timeout=180)
    if process.returncode not in (0, 1, 2) or process.stderr:
        raise RuntimeError((process.returncode, process.stderr[:200]))
    return process.returncode, process.stdout


def follow_up(binary, tree, project, archive, report):
    """Additional diagnostics on the original trees, separate from the scored controls."""
    functions = report.get("functions", [])
    if project == "wordpress":
        source = (tree / "wp-admin/admin-ajax.php").read_text()
        lists = source[source.index("$core_actions_get = array("):source.index("$core_actions_post = array_merge")]
        actions = re.findall(r"^\s*'([a-z0-9_-]+)',", lists, re.M)
        names = {"wp_ajax_" + action.replace("-", "_") for action in actions}
        print("  AJAX", Counter(outcome(f["function_review"]) for f in functions
                                if f["path"] == "wp-admin/includes/ajax-actions.php" and f["name"] in names))
    elif project == "drupal":
        print("  Drupal candidates", Counter(
            f["path"].split(".")[-2] for f in functions if outcome(f["function_review"]) in CANDIDATES
        ))
    elif project in ("cakephp", "guzzle"):
        with tarfile.open(archive, "r:gz") as tar:
            entry, = (m for m in tar if m.isfile() and m.name.count("/") == 1 and m.name.endswith("/composer.json"))
            manifest = tree / "composer.json"
            with manifest.open("xb") as dst, tar.extractfile(entry) as src:
                dst.write(src.read())
        try:
            code, data = run(binary, tree, "parse", "--symbols")
            extra = json.loads(data)
            if code or extra["parsed"] != report["parsed"] or len(extra["functions"]) != len(functions):
                raise ValueError("Unexpected coverage with Composer metadata")
            print("  with manifest", Counter(outcome(f["function_review"]) for f in extra["functions"]))
        finally:
            manifest.unlink()


def evaluate(binary, tree, project, archive, files):
    args = ("check", "--format", "json")
    advisory, output = run(binary, tree, *args, "--report-only")
    health = json.loads(output)
    incomplete = bool(health["errors"])
    strict = 2 if incomplete else int(bool(health["findings"]))
    if advisory != (2 if incomplete else 0) or run(binary, tree, *args) != (strict, output):
        raise ValueError("Check parity failed")
    print("  health", health["parsed"], Counter(f["rule"] for f in health["findings"]))
    result = run(binary, tree, "parse", "--symbols")
    if result != run(binary, tree, "parse", "--symbols"):
        raise ValueError("Symbol scan changed between runs")
    code, raw = result
    report = json.loads(raw)
    for scan in (report, health):
        if scan["parsed"] + scan["ignored"] + len({e["path"] for e in scan["errors"]}) != files:
            raise ValueError("Unexpected coverage")
    if code != (2 if report["errors"] else 0):
        raise ValueError("Unexpected symbol exit status")
    if report["ignored"] != health["ignored"]:
        raise ValueError("Ignored file counts differ")
    if report["ignored"]:
        print("  ignored", report["ignored"])
    if report["errors"]:
        print("  unscored", report["errors"][:3])
        return
    check_labels(project, tree, report)
    methods = [m for s in report["symbols"] for m in s.get("methods", []) if "private_review" in m]
    print("  private", Counter(outcome(m["private_review"]) for m in methods))
    print("  functions", Counter(outcome(f["function_review"]) for f in report.get("functions", [])))
    for symbol in report["symbols"]:
        for method in symbol.get("methods", []):
            if "private_review" in method and outcome(method["private_review"]) in CANDIDATES:
                print("  candidate", symbol["path"], method["line"], method["name"])
    follow_up(binary, tree, project, archive, report)
    classes = [s for s in report["symbols"] if s["kind"] == "class" and s["name"]]
    paired(binary, tree, report["parsed"], classes)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("--binary", default="target/release/briarpatch")
    args = parser.parse_args()
    for line in PINS.read_text().splitlines():
        project, repo, revision, roots = line.split()
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp).resolve()
            archive = args.archives / f"{project}.tar.gz"
            files, other = prepare(archive, revision, roots.split(","), tree)
            print(project, files, "PHP files,", other, "additional files with PHP tags")
            evaluate(args.binary, tree, project, archive, files)
