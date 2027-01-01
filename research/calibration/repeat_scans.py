"""Measure unchanged and single-edit overview runs on the pinned Nextcloud archive."""

import argparse
import json
import os
from pathlib import Path
import shutil
from statistics import median
from tempfile import TemporaryDirectory

from performance import invoke


FILE = Path("lib/private/Collaboration/Collaborators/MailPlugin.php")


def scan(binary):
    elapsed, peak, (code, out, err) = invoke(str(binary), ["--format", "json"])
    report = json.loads(out)
    if code or err or report["status"] != "complete" or report["parsed"] != 6144:
        raise ValueError(f"Unexpected scope or scan failure: {code} {err[:200]!r}")
    return elapsed, peak, out


def score(out):
    finding, = (f for f in json.loads(out)["findings"] if f["path"] == FILE.as_posix()
                and f["line"] == 64 and f["rule"] == "cognitive-complexity")
    return finding["score"]


def measure(binary, mode, settings):
    Path("briarpatch.toml").write_text(settings, encoding="utf-8")
    initial = FILE.read_bytes()
    marker = b"if ($this->shareeEnumerationFullMatch && !$this->shareeEnumerationFullMatchEmail)"
    if initial.count(marker) != 1:
        raise ValueError("Check the pinned Nextcloud revision")
    edited = initial.replace(marker, marker.replace(b" && ", b" == "))
    _, _, clean = scan(binary)
    expected = 99 if mode == "full" else None
    if json.loads(clean)["settings"]["max_duplicate_tokens"] != expected:
        raise ValueError("Check the duplication limit for this measurement")
    original_score = score(clean)
    runs = {"unchanged": [], "edited": []}
    edited_report = None
    for _ in range(3):
        elapsed, peak, result = scan(binary)
        if result != clean:
            raise ValueError("Unchanged report differs from the clean scan")
        runs["unchanged"].append((elapsed, peak))
        # A same-length edit with the old mtime must still invalidate analysis.
        before = FILE.stat()
        FILE.write_bytes(edited)
        os.utime(FILE, ns=(before.st_atime_ns, before.st_mtime_ns))
        elapsed, peak, result = scan(binary)
        if score(result) != original_score - 1 or edited_report not in (None, result):
            raise ValueError("Edit was lost or inconsistent")
        edited_report = result
        runs["edited"].append((elapsed, peak))
        FILE.write_bytes(initial)
        if scan(binary)[2] != clean:
            raise ValueError("Restoring the original source changed the report")
    for label, measurements in runs.items():
        times, peaks = zip(*measurements)
        print(f"{mode} {label}: {median(times):.0f} ms median, {max(peaks):.1f} MiB peak", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive_root", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/briarpatch"))
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    settings = Path("src/starter.toml").read_text(encoding="utf-8") + '\nexclude = ["build/stubs"]\n'
    cwd = Path.cwd()
    with TemporaryDirectory() as tmp:
        root = Path(tmp) / "server"
        shutil.copytree(args.archive_root, root, symlinks=True)
        if (root / FILE).resolve() != root.resolve() / FILE or (root / "briarpatch.toml").is_symlink():
            raise ValueError("Use the unmodified Nextcloud archive")
        os.chdir(root)
        try:
            measure(binary, "full", settings)
            measure(binary, "without duplication", settings.replace("max_duplicate_tokens = 99", ""))
        finally:
            os.chdir(cwd)


if __name__ == "__main__":
    main()
