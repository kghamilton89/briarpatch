"""Offline, paired private-method probes for the pinned public PHP trees."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


# Each run varies the public caller or the private helper in the same classes.
# A split name checks for indirect uses without leaving a matching literal.
CASES = {
    "unused": ("", ""),
    "recursive": ("", "if ($depth) $this->PROBE($depth - 1);"),
    "localClosure": ("$next = static fn() => 1; return $next();", ""),
    "localRebound": (
        "$next = static fn() => 1; $next = [$this]; $next[] = 'briar' . 'SUFFIX'; return $next();",
        "",
    ),
    "direct": ("return $this->PROBE();", ""),
    "callback": (r"return \call_user_func([1 => 'PROBE', 0 => $this]);", ""),
    "variable": ("$name = 'briar' . 'SUFFIX'; return $this->$name();", ""),
    "prefix": ("$part = 'SUFFIX'; return $this->{'BRIAR' . $part}();", ""),
    "suffix": ("""$part = 'briar'; return $this->{"{$part}SUFFIX"}();""", ""),
    "reflection": (
        r"$name = 'briar' . 'SUFFIX'; return (new \ReflectionMethod($this, $name))->invoke($this);",
        "",
    ),
    "getMethod": (
        r"$name = 'briar' . 'SUFFIX'; return (new \ReflectionClass(self::class))->getMethod($name)->invoke($this);",
        "",
    ),
    "getMethods": (
        r"foreach ((new \ReflectionClass(self::class))->getMethods(\ReflectionMethod::IS_PRIVATE) as $method) {"
        r" if ($method->getName() === 'briar' . 'SUFFIX') return $method->invoke($this); }",
        "",
    ),
    "storedMethod": (
        r"$name = 'briar' . 'SUFFIX'; $reader = new \ReflectionClass(self::class);"
        r" return $reader->getMethod($name)->invoke($this);",
        "",
    ),
    "storedPublicMethods": (
        r"$reader = new \ReflectionClass(self::class);"
        r" return $reader->getMethods(\ReflectionMethod::IS_PUBLIC);",
        "",
    ),
    "publicMethods": (
        r"return (new \ReflectionClass(self::class))->getMethods(\ReflectionMethod::IS_PUBLIC);",
        "",
    ),
}
PREFIX = "briarpatchCalibration"
PROJECTS = [("bookstack/app", 530, 487), ("laravel/src", 1358, 1014), ("composer/src", 278, 246)]


def scan(binary, tree, files):
    cmd = [binary, "parse", tree, "--symbols"]
    report = json.loads(subprocess.check_output(cmd, env={"PATH": ""}))
    if report["errors"] or report["parsed"] != files:
        raise ValueError(f"Incomplete or unexpected sample in {tree}")
    return [s for s in report["symbols"] if s["kind"] == "class" and s["name"]]


def plan(tree, classes):
    # Use declaration positions so PHP embedded in strings stays untouched.
    sites = defaultdict(list)
    for i, symbol in enumerate(classes):
        path = tree / symbol["path"]
        if not path.resolve().is_relative_to(tree):
            raise ValueError("Unexpected source path")
        sites[path].append((symbol, f"{PREFIX}{i}"))

    changes = []
    for path, declarations in sites.items():
        data = path.read_bytes()
        if PREFIX.lower().encode() in data.lower():
            raise ValueError(f"Probe name collision in {path}")
        lines = data.split(b"\n")
        offsets = []
        for symbol, name in declarations:
            row = symbol["line"] - 1
            start = sum(map(len, lines[:row])) + row + symbol["column"] - 1
            short = symbol["name"].split("\\")[-1].encode()
            header = re.match(re.escape(short) + rb"\b[\w\\,\s]*\{", data[start:])
            if not header:
                raise ValueError(f"Unexpected declaration in {path}")
            offsets.append((start + header.end(), name))
        changes.append((path, data, sorted(offsets, reverse=True)))
    return changes


def insert(changes, caller, helper, *, via_trait=False, params=""):
    for path, original, offsets in changes:
        data = original
        for offset, name in offsets:
            entry = (r"use \PROBETrait;" if via_trait else
                     f"public function PROBEEntry({params}) {{ {caller} }}")
            code = (
                f"\n{entry}\n"
                f"private function PROBE($depth = 0) {{ {helper} }}\n"
            ).replace("PROBE", name).replace("SUFFIX", name[len("briar"):])
            data = data[:offset] + code.encode() + data[offset:]
        path.write_bytes(data)


def measure(classes, expected):
    counts = Counter()
    for i, symbol in enumerate(classes):
        name = f"{PREFIX}{i}"
        (method,) = [m for m in symbol["methods"] if m["name"] == name]
        review = method["private_review"]
        outcome = review.get("reachability", review["status"])
        if outcome not in ("no_reference_found", "no_entry_path", "uncertain", "entry_path"):
            raise ValueError(f"Unknown result for {name}")
        counts[review["reason"] if outcome == "uncertain" else outcome] += 1
    if sum(counts.values()) != expected:
        raise ValueError("Missing or unexpected probes")
    return counts


def calibrate(binary, source, files, expected):
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp).resolve() / "sample"
        shutil.copytree(source, tree, symlinks=True)
        if any(p.is_symlink() for p in tree.rglob("*")):
            raise ValueError("Expected public sample without symlinks")
        baseline = scan(binary, tree, files)
        if len(baseline) != expected:
            raise ValueError(f"Unexpected number of classes in {source}")
        changes = plan(tree, baseline)

        def report(label, file_count):
            counts = measure(scan(binary, tree, file_count), expected)
            candidates = counts["no_reference_found"] + counts["no_entry_path"]
            print(f"{source.parent.name} {label}: {candidates}/{expected} candidates",
                  dict(sorted(counts.items())))

        for label, (caller, helper) in CASES.items():
            insert(changes, caller, helper)
            report(label, files)

        # The second version replaces the parameter with a private method
        # pair in two steps, with no literal method name or complete array.
        for label, assignment in [
            ("closure", ""),
            ("rebound", "$next = [$this]; $next[] = 'briar' . 'SUFFIX';"),
        ]:
            insert(changes, assignment + " return $next();", "", params=r"\Closure $next")
            report(label, files)

        # Bind a closure to a typed parameter outside the class.
        # The control calls the public entry, leaving the private helper unused.
        insert(changes, "", "")
        calls = tree / f"{PREFIX}Calls.php"
        for label, suffix, stored in [
            ("closure_call", "", False),
            ("closure_public", "Entry", False),
            ("stored_call", "", True),
            ("stored_public", "Entry", True),
        ]:
            with calls.open("x") as out:
                print("<?php", file=out)
                for i, symbol in enumerate(baseline):
                    name = f"{PREFIX}{i}"
                    closure = f"fn() => $this->{name}{suffix}()"
                    invoke = (f"$run = {closure}; $run->call($object);" if stored
                              else f"({closure})->call($object);")
                    print(f"function {name}Call(\\{symbol['name']} $object) {{ {invoke} }}", file=out)
            report(label, files + 1)
            calls.unlink()

        # Move the only public caller to a different file. Pair each trait
        # with just one class so a different consumer cannot supply evidence.
        insert(changes, "", "", via_trait=True)
        traits = tree / f"{PREFIX}Traits.php"
        for label, caller in [("trait_unused", ""), ("trait_call", CASES["direct"][0])]:
            with traits.open("x") as out:
                print("<?php", file=out)
                for i in range(expected):
                    code = f"trait PROBETrait {{ public function PROBEEntry() {{ {caller} }} }}"
                    print(code.replace("PROBE", f"{PREFIX}{i}"), file=out)
            report(label, files + 1)
            traits.unlink()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--binary", default="target/release/briarpatch")
    args = parser.parse_args()
    for directory, files, size in PROJECTS:
        calibrate(args.binary, args.corpus / directory, files, size)
