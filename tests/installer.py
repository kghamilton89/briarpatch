"""Exercise the generated Unix installer offline with a synthetic release."""
import hashlib
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest


class Installer(unittest.TestCase):
    def test_run_install_and_rejection(self):
        template = Path("target/site/install.sh").read_text()
        version = template.split("version='")[1].split("'")[0]
        for system, platform in [("Darwin-arm64", "aarch64-apple-darwin"),
                                 ("Linux-x86_64", "x86_64-unknown-linux-gnu")]:
            with self.subTest(system=system), tempfile.TemporaryDirectory() as tmp:
                directory = Path(tmp)
                binary = directory / "briarpatch"
                binary.write_text('#!/bin/sh\necho "$2"\nexit "$1"\n')
                binary.chmod(0o755)
                archive = directory / "test.tar.gz"
                name = f"briarpatch-{version}-{platform}"
                with tarfile.open(archive, "w:gz") as bundle:
                    bundle.add(binary, arcname=f"{name}/briarpatch")
                binary.unlink()
                for tool, body in {
                    "uname": f'if [ "$1" = -s ]; then echo {system.split("-")[0]}; else echo {system.split("-")[1]}; fi',
                    "curl": 'for last do :; done; cp "$ARCHIVE" "$last"',
                }.items():
                    script = directory / tool
                    script.write_text("#!/bin/sh\n" + body + "\n")
                    script.chmod(0o755)
                digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                original, = (line.split()[0] for line in Path("site/SHA256SUMS").read_text().splitlines()
                             if line.endswith(f"{name}.tar.gz"))
                dest = directory / "with spaces"
                env = dict(os.environ, PATH=tmp + os.pathsep + os.environ["PATH"],
                           ARCHIVE=str(archive), BRIARPATCH_BIN_DIR=str(dest), TMPDIR=tmp)

                def run(text, *args):
                    result = subprocess.run(["sh", "-s", "--", *args], env=env, input=text,
                                            capture_output=True, text=True)
                    self.assertFalse(list(directory.glob("tmp.*")))
                    return result

                self.assertIn("SHA-256", run(template).stderr)
                self.assertFalse(dest.exists())
                script = template.replace(original, digest)
                result = run(script, "--run", "1", "two words")
                self.assertEqual((result.returncode, result.stdout), (1, "two words\n"))
                self.assertFalse(dest.exists())
                self.assertEqual(run(script).returncode, 0)
                installed = dest / "briarpatch"
                self.assertTrue(os.access(installed, os.X_OK))
                installed.write_text("existing")
                self.assertEqual(run(script).returncode, 2)
                self.assertEqual(installed.read_text(), "existing")


if __name__ == "__main__":
    unittest.main()
