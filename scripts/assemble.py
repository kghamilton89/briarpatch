"""Check the three native jobs and prepare a single set of release assets."""

import os
from pathlib import Path
import shutil
import tomllib

from package import checksum

TARGETS = {
    "ubuntu-latest": "x86_64-unknown-linux-gnu.tar.gz",
    "macos-latest": "aarch64-apple-darwin.tar.gz",
    "windows-latest": "x86_64-pc-windows-msvc.zip",
}


def assemble(downloads, destination, version, release_ref):
    if release_ref:
        if release_ref != f"refs/tags/v{version}" or version.endswith("-dev"):
            raise ValueError(f"Expected a release tag matching Cargo.toml, got {release_ref}")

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

    (destination / "SHA256SUMS").write_bytes("".join(checksums).encode("ascii"))


if __name__ == "__main__":
    with open("Cargo.toml", "rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    assemble(Path("downloads"), Path("dist"), version, os.environ.get("RELEASE_REF"))
