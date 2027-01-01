"""Exercise the actual vendor/bin proxy in an isolated offline Composer project."""

import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import tomllib


def install(root, archive, version):
    (root / "packages").mkdir()
    shutil.copyfile(archive, root / "packages" / archive.name)
    manifest = {
        "repositories": [{"type": "artifact", "url": "./packages"}, {"packagist.org": False}],
        "require-dev": {"briarpatch/briarpatch": version},
    }
    (root / "composer.json").write_text(json.dumps(manifest), encoding="utf-8")
    subprocess.run(
        [shutil.which("composer"), "install", "--no-plugins", "--no-scripts", "--no-interaction"],
        cwd=root,
        env={**os.environ, "COMPOSER_DISABLE_NETWORK": "1", "COMPOSER_HOME": str(root / "home")},
        check=True,
    )
    return root / "vendor/bin" / ("briarpatch.bat" if os.name == "nt" else "briarpatch")


def check(binary, root, code, status):
    result = subprocess.run(
        [binary, "check", "sample project", "--format", "json"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if result.returncode != code or json.loads(result.stdout)["status"] != status:
        raise RuntimeError(f"Expected {status} with exit {code}, got {result}")


def first_run(binary, root, version):
    def run(*args, expected=0):
        result = subprocess.run([binary, *args], cwd=root, capture_output=True, text=True)
        if result.returncode != expected:
            raise RuntimeError(f"Unexpected exit for {args}: {result}")
        return result.stdout

    if run("--version").strip() != f"briarpatch {version}":
        raise RuntimeError("The installed binary has the wrong version")
    fixture = root / "example.php"
    fixture.write_text("<?php function demo($a,$b,$c,$d,$e,$f,$g,$h) {}")
    initial = set(root.iterdir())
    if str(binary.relative_to(root)) + " init" not in run():
        raise RuntimeError("First run did not suggest the local Composer executable")
    overview = json.loads(run("--format", "json"))
    if (overview["status"] != "complete" or overview["parsed"] != 1
            or overview["findings"][0]["rule"] != "parameters"
            or overview["review"]["findings"][0]["name"] != "demo"
            or set(root.iterdir()) != initial):
        raise RuntimeError(f"Unexpected first run: {overview}")
    if overview["priorities"] != [{"findings": [0]}, {"review": 0}]:
        raise RuntimeError("The Composer command lost the ranked overview")
    if "Parameters 8/7" not in run("--rule", "parameters", "--top", "1"):
        raise RuntimeError("The Composer command lost filtered scores")
    run("explain", "parameters")
    run("config", "show")
    stubs = root / "build/stubs"
    stubs.mkdir(parents=True)
    (stubs / "broken.php").write_text("<?php if (")
    run(expected=2)
    scoped = json.loads(run("--exclude", "build/stubs", "--format", "json"))
    if scoped["review"]["excluded"] != ["build/stubs"]:
        raise RuntimeError("The installed overview lost the selected scope")
    preview = run("init", "--dry-run", "--exclude", "build/stubs")
    run("init", "--exclude", "build/stubs")
    if (root / "briarpatch.toml").read_text() != preview:
        raise RuntimeError("The installed settings differ from the preview")
    run("config", "validate")
    run("init", expected=2)
    run("check", expected=1)
    run("baseline")
    run("check", "--baseline")
    fixture.write_text("<?php function demo($a,$b,$c,$d,$e,$f,$g,$h,$i) {}")
    run("check", "--baseline", expected=1)
    fixture.write_text("<?php if (")
    partial = json.loads(run("--format", "json", expected=2))
    if partial["status"] != "incomplete" or partial["review"]["findings"]:
        raise RuntimeError("Incomplete review exposed candidates")


def main():
    with open("Cargo.toml", "rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    archive = Path("dist") / f"briarpatch-{version}-composer.zip"
    with TemporaryDirectory(prefix="composer project ") as temp:
        root = Path(temp)
        binary = install(root, archive, version)
        first_run(binary, root, version)
        project = shutil.copytree("examples/php", root / "sample project")
        check(binary, root, 0, "passed")
        (project / "briarpatch.toml").write_text("max_cognitive_complexity = 1")
        check(binary, root, 1, "violations")
        (project / "broken.php").write_text("<?php function (")
        check(binary, root, 2, "incomplete")


if __name__ == "__main__":
    main()
