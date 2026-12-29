"""Measure pinned projects offline on macOS or Linux. See research/performance.md."""

import argparse
import json
import os
from pathlib import Path
from statistics import median
import sys
from tempfile import TemporaryDirectory, TemporaryFile
from time import perf_counter

from file_paths import GROUP_SAMPLES, SAMPLES, copy_inputs


# Health checks omit extensionless commands that symbol analysis can see.
CHECK_FILES = {"composer": 278, "bookstack": 1534, "admin": 721, "linkace": 801, "koel": 1762}
LIMITS = Path(__file__).with_name("initial.toml").read_text(encoding="utf-8")
DUPLICATES = "max_duplicate_tokens = 99\n"


def invoke(binary, args):
    # Collect this child's peak, independent of Python and previous measurements.
    with TemporaryFile() as out, TemporaryFile() as err:
        actions = [(os.POSIX_SPAWN_DUP2, out.fileno(), 1), (os.POSIX_SPAWN_DUP2, err.fileno(), 2)]
        start = perf_counter()
        pid = os.posix_spawn(binary, [binary, *args], {"PATH": ""}, file_actions=actions)
        _, status, usage = os.wait4(pid, 0)
        elapsed = (perf_counter() - start) * 1000
        peak = usage.ru_maxrss / (1048576 if sys.platform == "darwin" else 1024)
        out.seek(0)
        err.seek(0)
        return elapsed, peak, (os.waitstatus_to_exitcode(status), out.read(), err.read())


def verify(binary, args, result, expected, require_copies):
    code, stdout, stderr = result
    if stderr:
        raise ValueError(f"{args}: unexpected diagnostic {stderr[:200]!r}")
    if args[0] == "review":
        summary = stdout.rstrip().rpartition(b"\n")[2]
        if code or not summary.startswith(f"PHP files parsed: {expected},".encode()) or not summary.endswith(b"errors: 0"):
            raise ValueError(f"{args}: incomplete review")
        return

    report = json.loads(stdout)
    findings = report["findings"]
    status = "violations" if findings else "passed"
    if report["errors"] or report["parsed"] != expected or report["status"] != status:
        raise ValueError(f"{args}: unexpected coverage or status")
    if require_copies:
        groups = [f for f in findings if f["rule"] == "duplication"]
        copies = groups[0]["evidence"] if len(groups) == 1 else []
        if len(copies) != expected or {c["path"] for c in copies} != {f"Price{i}.php" for i in range(expected)}:
            raise ValueError(f"{args}: expected a duplicate spanning all generated classes")
    if args[0] == "check":
        _, _, advisory = invoke(binary, [*args, "--report-only"])
        if code != int(bool(findings)) or advisory != (0, stdout, b""):
            raise ValueError(f"{args}: inconsistent enforcement")
    elif code or findings or not report["symbols"]:
        raise ValueError(f"{args}: missing or invalid symbol report")


def measure(binary, name, mode, args, expected):
    first, peak, reference = invoke(binary, args)
    repeats = []
    for _ in range(5):
        elapsed, rss, result = invoke(binary, args)
        if result != reference:
            raise ValueError(f"{name} {mode}: exit code or output changed across runs")
        repeats.append(elapsed)
        peak = max(peak, rss)
    verify(binary, args, reference, expected, require_copies=name == "generated" and mode == "combined")
    print(f"{name} {mode} {expected} files: {first:.1f} ms first, "
          f"{median(repeats):.1f} ms median, {peak:.1f} MiB peak", flush=True)


def benchmark(binary, name, root, checks, symbols):
    config = root / "briarpatch.toml"
    check = ["check", root, "--format", "json"]
    config.write_text(LIMITS, encoding="utf-8")
    measure(binary, name, "health", check, checks)
    config.write_text(LIMITS + DUPLICATES, encoding="utf-8")
    measure(binary, name, "combined", check, checks)
    measure(binary, name, "review", ["review", root], symbols)
    measure(binary, name, "symbols", ["parse", root, "--symbols"], symbols)


def verify_incomplete(binary, root):
    (root / "briarpatch.toml").write_text("max_parameters = 1\n", encoding="utf-8")
    source = "<?php function spare($a, $b) {} class Example { private function spareMethod() {} }"
    (root / "good.php").write_text(source, encoding="utf-8")
    (root / "broken.php").write_text("<?php function (", encoding="utf-8")
    for args in [
        ["check", root], ["check", root, "--format", "json", "--report-only"],
        ["baseline", root], ["review", root], ["parse", root], ["parse", root, "--list"],
        ["parse", root, "--symbols"], ["parse", root, "--private-methods"],
    ]:
        _, _, result = invoke(binary, args)
        code, stdout, stderr = result
        if code != 2 or invoke(binary, args)[2] != result:
            raise ValueError(f"{args}: expected a repeatable scan failure")
        if "json" in args or "--symbols" in args:
            report = json.loads(stdout)
            if report["status"] != "incomplete" or report["parsed"] != 1 or not any(
                error["path"] == "broken.php" for error in report["errors"]
            ):
                raise ValueError(f"{args}: missing incomplete scan evidence")
            if args[0] == "check" and [f["path"] for f in report["findings"]] != ["good.php"]:
                raise ValueError("Valid file's violation disappeared")
            if "--symbols" in args and "file_reachability" in report:
                raise ValueError("Incomplete symbol scan emitted a file trace")
        elif b"broken.php" not in stderr:
            raise ValueError(f"{args}: missing diagnostic")
        if args[0] == "review" or "--private-methods" in args:
            if b"withheld" not in stdout or b"spare" in stdout:
                raise ValueError(f"{args}: expected review to be withheld")
    if (root / "briarpatch.baseline.json").exists():
        raise ValueError("Partial baseline created")
    print("Incomplete scan checks passed")


def generate(root, count):
    # Distinct classes with the same two methods and one call to a private helper.
    for i in range(count):
        (root / f"Price{i}.php").write_text(f"""<?php
final class Price{i} {{
    public function total(array $items, int $discount): int {{
        $total = 0;
        foreach ($items as $item) {{
            if ($item['active']) {{
                $total += $this->amount($item);
            }}
        }}
        return max(0, $total - $discount);
    }}

    private function amount(array $item): int {{
        $quantity = max(0, $item['quantity']);
        $price = max(0, $item['price']);
        $subtotal = $quantity * $price;
        if ($item['taxable']) {{
            $subtotal += intdiv($subtotal * $item['rate'], 100);
        }}
        return $subtotal;
    }}
}}
""", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/briarpatch"))
    args = parser.parse_args()
    binary = args.binary.resolve()
    with TemporaryDirectory() as tmp:
        verify_incomplete(binary, Path(tmp))
    for project, (digest, parsed, _, _) in (SAMPLES | GROUP_SAMPLES).items():
        with TemporaryDirectory() as tmp:
            tree = Path(tmp)
            copy_inputs(args.corpus / project, tree, digest)
            benchmark(binary, project, tree, CHECK_FILES[project], parsed)
    for size in (1000, 10000):
        with TemporaryDirectory() as tmp:
            tree = Path(tmp)
            generate(tree, size)
            benchmark(binary, "generated", tree, size, size)
