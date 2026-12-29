"""Build, package and smoke-test one native release. Run from the repository root."""

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
from tempfile import TemporaryDirectory


# Require review when a dependency introduces a new licence combination.
LICENSE_FILES = {
    "MIT": ["LICENSE-MIT"],
    "MIT OR Apache-2.0": ["LICENSE-MIT", "LICENSE-APACHE"],
    "Apache-2.0 OR MIT": ["LICENSE-MIT", "LICENSE-APACHE"],
    "Unlicense OR MIT": ["UNLICENSE", "LICENSE-MIT"],
    "(MIT OR Apache-2.0) AND Unicode-3.0": ["LICENSE-MIT", "LICENSE-APACHE", "LICENSE-UNICODE"],
    "BSD-3-Clause": ["LICENSE"],
    "BSL-1.0": ["LICENSE"],
}


def output(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, encoding="utf-8").strip()


def dependency_notices(packages):
    for package in packages:
        name = f"{package['name']} {package['version']}"
        license_id = package["license"]
        if license_id not in LICENSE_FILES:
            raise ValueError(f"Review licence for {name} ({license_id})")
        yield f"{name} ({license_id})"
        root = Path(package["manifest_path"]).parent
        for filename in LICENSE_FILES[license_id]:
            text = (root / filename).read_text(encoding="utf-8").strip()
            if not text:
                raise ValueError(f"Empty {filename} for {name}")
            yield text


def stage_licenses(directory, packages):
    shutil.copyfile("LICENSE", directory / "LICENSE")
    notices = "\n\n".join(dependency_notices(packages))
    (directory / "THIRD-PARTY-NOTICES.txt").write_text(notices + "\n", encoding="utf-8")
    rust = Path(output("rustc", "--print", "sysroot")) / "share/doc/rust"
    shutil.copyfile(rust / "COPYRIGHT-library.html", directory / "COPYRIGHT-library.html")
    for name in ("MIT", "Apache-2.0"):
        shutil.copyfile(rust / "licenses" / f"{name}.txt", directory / f"rust-{name}.txt")


def make_archive(staged):
    if sys.platform == "win32":
        return Path(shutil.make_archive(str(staged), "zip", staged.parent, staged.name))

    # Keep local account names and IDs out of distributed archives.
    def neutral_owner(member):
        return member.replace(uid=0, gid=0, uname="", gname="", deep=False)

    archive = staged.parent / (staged.name + ".tar.gz")
    with tarfile.open(archive, "w:gz") as tar:
        tar.add(staged, arcname=staged.name, filter=neutral_owner)
    return archive


def sha256(archive):
    with archive.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def checksum(archive):
    return f"{sha256(archive)}  {archive.name}\n"


def verify(archive, staged, executable, version):
    sidecar = archive.with_name(archive.name + ".sha256")
    if sidecar.read_bytes() != checksum(archive).encode("ascii"):
        raise ValueError(f"Checksum mismatch for {archive.name}")

    with TemporaryDirectory() as temp:
        options = {} if archive.suffix == ".zip" else {"filter": "data"}
        shutil.unpack_archive(archive, temp, **options)
        unpacked = Path(temp) / staged.name
        if sorted(p.name for p in unpacked.iterdir()) != sorted(p.name for p in staged.iterdir()):
            raise ValueError("Unexpected archive contents")
        for source in staged.iterdir():
            if not source.stat().st_size:
                raise ValueError(f"Empty file {source.name}")
            if (unpacked / source.name).read_bytes() != source.read_bytes():
                raise ValueError(f"Archive changed {source.name}")

        binary = unpacked / executable
        actual = output(binary, "--version", cwd=temp)
        print(f"Extracted {actual}")
        if actual != f"briarpatch {version}":
            raise ValueError("Unexpected binary version")
        report = output(
            binary, "check", Path("examples/php").resolve(), "--format", "json", cwd=temp
        )
        print(report)
        if json.loads(report) != {
            "schema_version": 1,
            "status": "passed",
            "parsed": 1,
            "ignored": 0,
            "findings": [],
            "errors": [],
        }:
            raise ValueError(f"Unexpected sample result: {report}")


def build_native(target):
    build = output(
        "cargo",
        "build",
        "--locked",
        "--release",
        "--bin",
        "briarpatch",
        "--message-format=json-render-diagnostics",
    )
    artifacts = (json.loads(line) for line in build.splitlines())
    (binary,) = (Path(a["executable"]) for a in artifacts if a.get("executable"))
    if binary.parent != target / "release":
        raise ValueError("Packaging requires a native build without a target override")
    return binary


def main():
    metadata = json.loads(output("cargo", "metadata", "--locked", "--format-version", "1"))
    packages = {p["id"]: p for p in metadata["packages"]}
    version = packages.pop(metadata["resolve"]["root"])["version"]
    (host,) = (
        line.split()[1] for line in output("rustc", "-vV").splitlines() if line.startswith("host: ")
    )
    name = f"briarpatch-{version}-{host}"
    target = Path(metadata["target_directory"])
    binary = build_native(target)

    with TemporaryDirectory() as temp:
        staged = Path(temp) / name
        staged.mkdir()
        shutil.copy(binary, staged)
        stage_licenses(staged, packages.values())
        archive = make_archive(staged)
        sidecar = archive.with_name(archive.name + ".sha256")
        sidecar.write_bytes(checksum(archive).encode("ascii"))
        verify(archive, staged, binary.name, version)
        dist = target / "dist"
        dist.mkdir(exist_ok=True)
        for file in (archive, sidecar):
            print(shutil.copyfile(file, dist / file.name))


if __name__ == "__main__":
    main()
