"""Measure one public source tree per invocation on macOS or Linux."""

import json
import resource
import subprocess
import sys
from statistics import median
from time import perf_counter

command = ["target/release/briarpatch", "check", sys.argv[1], "--format", "json"]
times = []
for run in range(6):
    start = perf_counter()
    output = subprocess.check_output([*command, "--report-only"], env={"PATH": ""})
    times.append((perf_counter() - start) * 1000)
    if run == 0:
        first = output
    elif output != first:
        sys.exit("Report changed across runs")

peak = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
peak /= 1048576 if sys.platform == "darwin" else 1024
print(f"First {times[0]:.1f} ms, median of next five {median(times[1:]):.1f} ms, peak {peak:.1f} MiB")

report = json.loads(first)
findings = report["findings"]
strict = subprocess.run(command, stdout=subprocess.PIPE, env={"PATH": ""})
if report["errors"] or strict.returncode != int(bool(findings)) or strict.stdout != first:
    sys.exit("Incomplete analysis or inconsistent enforcement")

if findings and all(f["rule"] == "duplication" for f in findings):
    copies = sum(len(f["evidence"]) for f in findings)
    print(report["parsed"], "files,", len(findings), "groups,", copies, "copies,",
          max(f["score"] for f in findings), "tokens in longest match")
    sys.exit(0)

locations = {(f["path"], f["line"], f["column"]) for f in findings}
print(report["parsed"], "files,", len(findings), "findings,", len(locations), "callables")
for rule, alternative in [
    ("cognitive-complexity", 20),
    ("cyclomatic-complexity", 15),
    ("function-lines", 100),
    ("nesting", 5),
    ("parameters", 7),
]:
    matches = [f for f in findings if f["rule"] == rule]
    if not matches:
        continue
    nearest = min(matches, key=lambda f: f["score"])
    higher = sum(f["score"] > alternative for f in matches)
    print(rule, len(matches), "at", nearest["limit"], higher, "at", alternative,
          "review", nearest["path"], nearest["line"], nearest["score"])
print("Constructor parameter warnings", sum(
    f["rule"] == "parameters" and f["symbol"] == "__construct" for f in findings
))
