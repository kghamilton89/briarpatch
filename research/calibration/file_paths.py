"""Measure missing file paths offline. See research/file-paths.md."""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory


# Snapshot digest, parsed files, registration sites, distinct target files.
SAMPLES = {
    "composer": ("8aff20820e18a9b8567ab700ebc37b2f832189c2838ef28a9d432ce126dc3e93", 280, 30, 30),
    "bookstack": ("928275f5b5db0c3c1fa0e8301acba9a986046f6990749ad0f4037173636fc612", 1537, 348, 75),
    "admin": ("cd18a36e1bb44773bc42f18057fe908cedc1988b7f710369e6b03273f9d6b16e", 722, 134, 89),
}
REGISTRIES = {
    "composer": ["src/Composer/Console/Application.php"],
    "bookstack": ["routes/web.php", "routes/api.php"],
    "admin": ["libraries/routes.php"],
}


def copy_inputs(source, root, expected):
    """Only copy scanned source types and the root manifest. Never modify the corpus."""
    digest = sha256()
    for path in sorted(source.rglob("*")):
        relative = path.relative_to(source)
        if path.is_symlink():
            raise ValueError(f"Unexpected symlink at {relative}")
        if path.is_dir():
            continue
        if path.suffix.lower() not in ("", ".php") and relative != Path("composer.json"):
            continue
        if not path.is_file():
            raise ValueError(f"Unexpected input at {relative}")
        data = path.read_bytes()
        digest.update(relative.as_posix().encode() + b"\0")
        digest.update(sha256(data).digest())
        dest = root / relative
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
    if digest.hexdigest() != expected:
        raise ValueError(f"Source mismatch in {source}")


def registrations(sample, root, manifest):
    """Read the fixed registration forms directly, independently of symbol resolution."""
    mapping = manifest["autoload"]["psr-4"]
    for registry in REGISTRIES[sample]:
        source = (root / registry).read_text(encoding="utf-8")
        imports = {
            alias or name.split("\\")[-1]: name
            for name, alias in re.findall(r"^use ([\w\\]+)(?: as (\w+))?;", source, re.M)
        }
        if sample == "composer":
            names = re.findall(r"^ +new (Command\\\w+Command)\(\),$", source, re.M)
            handlers = [(name, None) for name in names]
        else:
            handlers = re.findall(r"\[\s*([\w\\]+)::class,\s*'(\w+)'", source)
        for name, method in handlers:
            alias, sep, tail = name.partition("\\")
            qualified = imports[alias] + sep + tail
            namespace, _, short = qualified.rpartition("\\")
            prefix, = [key for key in mapping if qualified.startswith(key)]
            relative = Path(mapping[prefix]) / (qualified[len(prefix):].replace("\\", "/") + ".php")
            declared = (root / relative).read_text(encoding="utf-8")
            if f"namespace {namespace};" not in declared or not re.search(rf"\bclass {short}\b", declared):
                raise ValueError(f"Expected {qualified} in {relative}")
            if method and not re.search(rf"\bfunction\s+{method}\s*\(", declared):
                raise ValueError(f"Expected {method} in {relative}")
            yield relative.as_posix()


def trace(binary, root, expected):
    result = subprocess.run([binary, "parse", root, "--symbols"], env={"PATH": ""},
                            stdout=subprocess.PIPE, check=True)
    report = json.loads(result.stdout)
    if report["status"] != "passed" or report["errors"] or report["parsed"] != expected:
        raise ValueError(f"Unexpected scan coverage in {root}")
    paths = report["file_reachability"]
    if not any(step["kind"] == "entry_point" for step in paths.values()):
        raise ValueError(f"No entry point in {root}")
    return paths


def measure(binary, corpus, sample):
    digest, parsed, sites, count = SAMPLES[sample]
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        copy_inputs(corpus / sample, root, digest)
        path = root / "composer.json"
        manifest = json.loads(path.read_bytes())
        labels = list(registrations(sample, root, manifest))
        targets = set(labels)
        if (len(labels), len(targets)) != (sites, count):
            raise ValueError(f"Unexpected registrations in {sample}: {len(labels)}, {len(targets)}")
        original = trace(binary, root, parsed)
        # Add only the files containing registrations. Leave the manifest untouched.
        config = "entry_points = " + json.dumps(REGISTRIES[sample]) + "\n"
        (root / "briarpatch.toml").write_text(config, encoding="utf-8")
        seeded = trace(binary, root, parsed)
        for registry in REGISTRIES[sample]:
            if "configured" not in seeded[registry]["reasons"]:
                raise ValueError(f"Missing configured entry point in {sample}: {registry}")
        missing = targets - original.keys()
        unidentified = targets - seeded.keys()
        print(f"{sample}: {count} registered, {len(missing)} missing, "
              f"{len(unidentified)} missing with configured entry points")
        for path in sorted(unidentified):
            print(f"  still missing {path}")


def provider_controls(binary, corpus):
    """Remove a second reference before removing the registration itself."""
    digest, parsed, _, _ = SAMPLES["bookstack"]
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        copy_inputs(corpus / "bookstack", root, digest)
        manifest = json.loads((root / "composer.json").read_bytes())
        targets = set(registrations("bookstack", root, manifest))
        changes = [
            ("app/Http/Middleware/RedirectIfAuthenticated.php", "RouteServiceProvider::HOME", "'/home'"),
            ("app/Config/app.php", r"BookStack\App\Providers\RouteServiceProvider::class,", ""),
        ]
        for path, before, after in changes:
            source = (root / path).read_text(encoding="utf-8")
            if source.count(before) != 1:
                raise ValueError(f"Expected one reference in {path}")
            (root / path).write_text(source.replace(before, after), encoding="utf-8")
            paths = trace(binary, root, parsed)
            print(f"bookstack after editing {path}: {len(targets & paths.keys())} controllers reached")


# Each target has exactly one possible load site. Only the call to loadTarget changes.
CASES = {
    "anchored": "require __DIR__ . '/target.php';",
    "split literal": "require __DIR__ . '/tar' . 'get.php';",
    "parent": "require __DIR__ . '/../target.php';",
    "dirname": "require dirname(__FILE__) . '/target.php';",
    "variable": "$file = __DIR__ . '/target.php'; require $file;",
    "constant": "define('ROOT_PATH', __DIR__); require ROOT_PATH . '/target.php';",
    "helper": "require base_path('target.php');",
}


def paired_controls(binary):
    for name, body in CASES.items():
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "target.php").write_text("<?php echo 1;", encoding="utf-8")
            entry = root / ("public/index.php" if name == "parent" else "index.php")
            entry.parent.mkdir(exist_ok=True)
            source = ("<?php\nfunction base_path($file) { return __DIR__ . '/' . $file; }\n"
                      f"function loadTarget() {{ {body} }}\n")
            for caller in ("loadTarget();", ""):
                entry.write_text(source + caller, encoding="utf-8")
                paths = trace(binary, root, 2)
                if paths[entry.relative_to(root).as_posix()]["kind"] != "entry_point":
                    raise ValueError(f"Missing web entry point for {name}")
                print(name, "called" if caller else "dormant",
                      "traced" if "target.php" in paths else "missing")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/briarpatch"))
    args = parser.parse_args()
    binary = args.binary.resolve()
    for project in SAMPLES:
        measure(binary, args.corpus, project)
    provider_controls(binary, args.corpus)
    paired_controls(binary)
