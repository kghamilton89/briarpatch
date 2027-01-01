"""Check the three native jobs and prepare a single set of release assets."""

import json
import os
from pathlib import Path
import shutil
from string import Template
from tempfile import TemporaryDirectory
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile

from package import checksum, sha256

TARGETS = {
    "ubuntu-latest": "x86_64-unknown-linux-gnu.tar.gz",
    "macos-latest": "aarch64-apple-darwin.tar.gz",
    "windows-latest": "x86_64-pc-windows-msvc.zip",
}


def composer_package(destination, version):
    """Keep the native executable and its notices together for each platform."""
    package = destination / f"briarpatch-{version}-composer.zip"
    manifest = json.loads(Path("composer.json").read_text(encoding="utf-8"))
    url = f"https://github.com/kghamilton89/briarpatch/releases/download/v{version}/{package.name}"
    if manifest.pop("dist", None) != {"type": "zip", "url": url}:
        raise ValueError("Update the composer.json distribution URL to match Cargo.toml")
    if "version" in manifest:
        raise ValueError("Only the standalone Composer artifact needs an explicit version")
    manifest["version"] = version
    with ZipFile(package, "x", ZIP_DEFLATED) as bundle:
        bundle.writestr("composer.json", json.dumps(manifest, indent=4) + "\n")
        bundle.write("bin/briarpatch")
        bundle.write("LICENSE")
        for suffix in TARGETS.values():
            target = suffix.removesuffix(".tar.gz").removesuffix(".zip")
            archive = destination / f"briarpatch-{version}-{suffix}"
            options = {} if suffix.endswith(".zip") else {"filter": "data"}
            with TemporaryDirectory() as temp:
                shutil.unpack_archive(archive, temp, **options)
                root = Path(temp) / f"briarpatch-{version}-{target}"
                executable = root / ("briarpatch.exe" if suffix.endswith(".zip") else "briarpatch")
                if not executable.is_file() or not executable.stat().st_size:
                    raise ValueError(f"Missing executable for {target}")
                for source in sorted(root.iterdir()):
                    if source.is_symlink() or not source.is_file():
                        raise ValueError(f"Unexpected package entry {source.name}")
                    bundle.write(source, f"platform/{target}/{source.name}")
    return package


def homebrew_formula(destination, version):
    template = Path("packaging/homebrew/briarpatch.rb.in").read_text(encoding="utf-8")
    fields = {}
    for platform, runner in (("macos", "macos-latest"), ("linux", "ubuntu-latest")):
        archive = destination / f"briarpatch-{version}-{TARGETS[runner]}"
        fields[f"{platform}_archive"] = archive.name
        fields[f"{platform}_digest"] = sha256(archive)
    formula = destination / "briarpatch.rb"
    formula.write_text(Template(template).substitute(version=version, **fields), encoding="utf-8")
    return formula


def assemble(downloads, destination, version, release_ref):
    if release_ref:
        if release_ref != f"refs/tags/v{version}" or version.endswith("-dev"):
            raise ValueError(f"Expected a release tag matching Cargo.toml, got {release_ref}")

    if not version.endswith("-dev"):
        notes = Path("releases") / f"v{version}.md"
        if not notes.read_text(encoding="utf-8").strip():
            raise ValueError(f"Empty release notes in {notes}")

    expected = {f"briarpatch-{runner}" for runner in TARGETS}
    if {path.name for path in downloads.iterdir()} != expected:
        raise ValueError("Expected exactly the three native build artifacts")

    checksums = []
    destination.mkdir()
    for runner, suffix in TARGETS.items():
        directory = downloads / f"briarpatch-{runner}"
        name = f"briarpatch-{version}-{suffix}"
        archive = directory / name
        sidecar = directory / (name + ".sha256")
        if set(directory.iterdir()) != {archive, sidecar} or not archive.stat().st_size:
            raise ValueError(f"Unexpected package contents for {runner}")
        line = checksum(archive)
        if sidecar.read_bytes() != line.encode("ascii"):
            raise ValueError(f"Checksum mismatch for {name}")
        checksums.append(line)
        shutil.copyfile(archive, destination / name)

    checksums.append(checksum(composer_package(destination, version)))
    checksums.append(checksum(homebrew_formula(destination, version)))
    (destination / "SHA256SUMS").write_bytes("".join(checksums).encode("ascii"))


if __name__ == "__main__":
    with open("Cargo.toml", "rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    assemble(Path("downloads"), Path("dist"), version, os.environ.get("RELEASE_REF"))
