"""Update the installation examples on main from a published, signed release."""

import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
import tomllib

from assemble import TARGETS
from package import output

REPO = "kghamilton89/briarpatch"
RELEASES = f"https://github.com/{REPO}/releases/tag/"
CARGO = f"cargo install --locked --git https://github.com/{REPO} --rev "
ACTION = f"uses: {REPO}@"
VERSION = r"(\d+)\.(\d+)\.(\d+)(?:-(alpha|beta|rc)\.(\d+))?"


def version_key(version):
    match = re.fullmatch(VERSION, version, re.ASCII)
    if not match:
        raise ValueError(f"Unsupported release version {version!r}")
    major, minor, patch, stage, number = match.groups()
    stage_order = ("alpha", "beta", "rc", None).index(stage)
    return int(major), int(minor), int(patch), stage_order, int(number or 0)


def verify_assets(version, assets, manifest):
    expected = {f"briarpatch-{version}-{suffix}" for suffix in TARGETS.values()}
    expected.update({f"briarpatch-{version}-composer.zip", "briarpatch.rb"})
    checksums = {}
    for line in manifest.decode("ascii").splitlines():
        digest, name = line.split("  ")
        if name not in expected or not re.fullmatch("[0-9a-f]{64}", digest):
            raise ValueError("Unexpected checksum entry")
        expected.remove(name)
        checksums[name] = f"sha256:{digest}"
    checksums["SHA256SUMS"] = "sha256:" + hashlib.sha256(manifest).hexdigest()
    published = {asset["name"]: asset["digest"] for asset in assets}
    if expected or checksums != published or len(published) != len(assets):
        raise ValueError("Published downloads do not match the signed release set")


def verified_commit(tag):
    ref = f"refs/tags/{tag}"
    commit = output("git", "rev-parse", f"{ref}^{{commit}}")
    subprocess.run(["git", "merge-base", "--is-ancestor", commit, "HEAD"], check=True)
    cargo = output("git", "show", f"{commit}:Cargo.toml")
    if tag != "v" + tomllib.loads(cargo)["package"]["version"]:
        raise ValueError("Tag does not match the tagged Cargo.toml")

    release = json.loads(output("gh", "api", f"repos/{REPO}/releases/tags/{tag}"))
    if release["draft"] or release["tag_name"] != tag or not release["published_at"]:
        raise ValueError("Expected a published release")
    with TemporaryDirectory() as directory:
        manifest = Path(directory) / "SHA256SUMS"
        subprocess.run([
            "gh", "release", "download", tag, "--repo", REPO,
            "--pattern", "SHA256SUMS", "--output", manifest,
        ], check=True)
        subprocess.run([
            "gh", "attestation", "verify", manifest, "--repo", REPO,
            "--signer-workflow", f"{REPO}/.github/workflows/binaries.yml",
            "--source-ref", ref, "--source-digest", commit, "--deny-self-hosted-runners",
        ], check=True)
        checksums = manifest.read_bytes()
        verify_assets(tag[1:], release["assets"], checksums)
    return commit, checksums


def updated_guides(readme, guide, version, commit):
    # Reject inconsistent examples instead of replacing arbitrary version mentions.
    old, = re.findall(r"Run `briarpatch --version` to confirm `([^`]+)`", readme)
    pin, = re.findall(re.escape(CARGO) + r"([a-f0-9]{40}) briarpatch\n", readme)
    if version_key(version) < version_key(old) or (version == old) != (pin == commit):
        raise ValueError("Refusing to downgrade or change an existing release pin")
    download = f"[Download the release]({RELEASES}v{old})"
    label = f"[Briarpatch v{old}]({RELEASES}v{old})"
    if readme.count(download) != 1 or guide.count(label) != 1:
        raise ValueError("Inconsistent release links")
    pins = re.findall(re.escape(ACTION) + r"([^\n]*)", guide)
    if not pins or set(pins) != {pin}:
        raise ValueError("Expected all Action examples to match the local install")
    readme = readme.replace(CARGO + pin, CARGO + commit)
    readme = readme.replace(download, download.replace(old, version))
    readme = readme.replace(f"to confirm `{old}`", f"to confirm `{version}`")
    guide = guide.replace(ACTION + pin, ACTION + commit)
    guide = guide.replace(label, label.replace(old, version))
    return readme, guide


def main(tag):
    if not tag.startswith("v"):
        raise ValueError("Expected a version tag starting with v")
    version_key(tag[1:])
    commit, checksums = verified_commit(tag)
    paths = [Path("README.md"), Path("docs/ci.md")]
    readme, guide = (path.read_text(encoding="utf-8") for path in paths)
    updated = updated_guides(readme, guide, tag[1:], commit)
    for path, content in zip(paths, updated, strict=True):
        path.write_text(content, encoding="utf-8")
    Path("site/SHA256SUMS").write_bytes(checksums)
    print(f"Verified {tag} at {commit}")


if __name__ == "__main__":
    main(sys.argv[1])
