"""Measure raw duplicate groups on pinned PHP files. See README.md."""

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time
import tomllib

HERE = Path(__file__).resolve().parent
PROJECTS = tomllib.loads((HERE / "projects.toml").read_text())


def snapshot(name, project, dest):
    """Read regular blobs directly, including tests marked export-ignore."""
    repo = HERE / "cache" / name
    rev = project["rev"]
    if not (repo / "HEAD").exists():
        sp.run(["git", "init", "-q", "--bare", repo], check=True)
    git = ["git", "-C", repo]
    if sp.run([*git, "cat-file", "-e", rev + "^{commit}"], stderr=sp.DEVNULL).returncode:
        url = f"https://github.com/{project['repo']}.git"
        sp.run([*git, "fetch", "--depth=1", "--no-tags", url, rev], check=True)
    sp.run([*git, "update-ref", "refs/heads/pinned", rev], check=True)
    entries = sp.check_output([*git, "ls-tree", "-rz", rev, "--", *project["roots"]])
    files = {}
    for entry in entries.split(b"\0")[:-1]:
        meta, raw = entry.split(b"\t", 1)
        mode, _, oid = meta.split()
        path = Path(raw.decode())
        if mode not in (b"100644", b"100755") or path.suffix.lower() != ".php":
            continue
        if path.name.endswith(".blade.php"):
            continue
        if path.is_absolute() or ".." in path.parts:
            raise ValueError(path)
        if {"vendor", "node_modules", "fixtures", "_files"} & {
            part.lower() for part in path.parts[:-1]
        }:
            continue
        files[path] = oid
    for root in project["roots"]:
        if not any(path.is_relative_to(root) for path in files):
            raise ValueError(f"No PHP files under {root}")
    with sp.Popen([*git, "cat-file", "--batch"], stdin=sp.PIPE, stdout=sp.PIPE) as proc:
        for path, oid in files.items():
            proc.stdin.write(oid + b"\n")
            proc.stdin.flush()
            _, kind, size = proc.stdout.readline().split()
            target = dest / path
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as out:
                out.write(proc.stdout.read(int(size)))
            if kind != b"blob" or proc.stdout.read(1) != b"\n":
                raise ValueError(path)
        proc.stdin.close()
    if proc.returncode:
        raise RuntimeError("git cat-file failed")
    return len(files)


def scan(binary, root, expected):
    args = [binary, "--rule", "duplication", "--format", "json"]
    with tempfile.TemporaryFile() as output:
        start = time.perf_counter()
        with sp.Popen(args, cwd=root, stdout=output) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
        elapsed = time.perf_counter() - start
        peak = usage.ru_maxrss / (1048576 if sys.platform == "darwin" else 1024)
        output.seek(0)
        report = json.load(output)
    if (
        child.returncode
        or report["status"] != "complete"
        or report["errors"]
        or report["parsed"] != expected
        or report["settings"]["max_duplicate_tokens"] != 99
    ):
        raise ValueError(
            f"Expected {expected} files, got {report['parsed']}: {report['errors'][:3]}"
        )
    return report["findings"], elapsed, peak


def classify(start, end, ranges):
    hits = [(a, b) for a, b in ranges if a < end and start < b]
    if not hits:
        return "outside"
    if any(a <= start and end <= b for a, b in hits):
        return "inside"
    return "crossing" if len(hits) > 1 else "edge"


def boundaries(root, groups):
    paths = sorted({copy["path"] for group in groups for copy in group["evidence"]})
    output = sp.check_output(
        ["php", HERE / "ranges.php"], cwd=root, input=json.dumps(paths).encode()
    )
    index = {}
    for path, spans in zip(paths, output.splitlines(), strict=True):
        source = (root / path).read_bytes()
        starts = [0]
        for line in source.split(b"\n"):
            starts.append(starts[-1] + len(line) + 1)
        index[path] = starts, json.loads(spans)

    def category(copy):
        lines, ranges = index[copy["path"]]
        start = lines[copy["line"] - 1] + copy["column"] - 1
        end = lines[copy["end_line"] - 1] + copy["end_column"] - 1
        return classify(start, end, ranges)

    return category


def summarize(root, groups):
    category = boundaries(root, groups)
    counts = Counter(groups=len(groups))
    samples = {}
    for group in groups:
        copies = group["evidence"]
        if group["rule"] != "duplication" or len(copies) < 2:
            raise ValueError("Expected duplicate copies")
        counts["copies"] += len(copies)
        kinds = {category(c) for c in copies}
        kind = "inside" if kinds == {"inside"} else "other"
        if "crossing" in kinds:
            kind = "crossing"
        counts[kind] += 1
        tests = {"tests" in c["path"].lower().split("/")[:-1] for c in copies}
        scope = "mixed" if len(tests) > 1 else ("tests" if True in tests else "source")
        counts[scope] += 1
        if kind == "crossing":
            counts["crossing_" + scope] += 1
        if kind not in samples and kind != "other":
            examples = sorted(copies, key=lambda c: category(c) != kind)[:2]
            samples[kind] = [f"{c['path']}:{c['line']}-{c['end_line']}" for c in examples]
    return counts, samples


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--binary", type=Path, default=HERE.parents[1] / "target/release/briarpatch"
    )
    parser.add_argument("--output", type=Path, help="write deterministic results as JSON")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    version = sp.check_output([binary, "--version"], text=True).strip()
    results = {}
    columns = "files groups copies crossing inside other source tests mixed".split()
    print(version)
    print(f"{'project':12}", *(f"{key:>8}" for key in columns), "      ms      MiB")
    for name, project in PROJECTS.items():
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            files = snapshot(name, project, root)
            groups, elapsed, peak = scan(binary, root, files)
            counts, samples = summarize(root, groups)
        counts["files"] = files
        row = {key: counts[key] for key in columns}
        breakdown = {key: counts["crossing_" + key] for key in ("source", "tests", "mixed")}
        results[name] = {**project, **row, "crossing_by_scope": breakdown, "samples": samples}
        print(
            f"{name:12}",
            *(f"{n:8}" for n in row.values()),
            f"{elapsed*1000:7.0f} {peak:8.1f}",
            flush=True,
        )
    if args.output:
        data = {"version": version, "projects": results}
        args.output.write_text(json.dumps(data, indent=2) + "\n")


if __name__ == "__main__":
    main()
