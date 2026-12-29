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


def main():
    with open("Cargo.toml", "rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    archive = Path("dist") / f"briarpatch-{version}-composer.zip"
    with TemporaryDirectory(prefix="composer project ") as temp:
        root = Path(temp)
        binary = install(root, archive, version)
        project = shutil.copytree("examples/php", root / "sample project")
        check(binary, root, 0, "passed")
        (project / "briarpatch.toml").write_text("max_cognitive_complexity = 1")
        check(binary, root, 1, "violations")
        (project / "broken.php").write_text("<?php function (")
        check(binary, root, 2, "incomplete")


if __name__ == "__main__":
    main()
