"""Exercise release updates against the actual guides without publishing anything."""

import hashlib
from pathlib import Path
import unittest

from release_guides import ACTION, CARGO, RELEASES, TARGETS, updated_guides, verify_assets

README = Path("README.md").read_text(encoding="utf-8")
GUIDE = Path("docs/ci.md").read_text(encoding="utf-8")
PIN = "a" * 40
VERSION = "999.0.0-beta.10"


class ReleaseGuides(unittest.TestCase):
    def test_examples_move_together_and_reruns_are_safe(self):
        readme, guide = updated_guides(README, GUIDE, VERSION, PIN)
        self.assertIn(f"{CARGO}{PIN} briarpatch", readme)
        self.assertIn(f"to confirm `{VERSION}`", readme)
        self.assertIn(f"{RELEASES}v{VERSION}", readme)
        self.assertIn(f"{RELEASES}v{VERSION}", guide)
        self.assertEqual(guide.count(ACTION + PIN), GUIDE.count(ACTION))
        self.assertEqual(updated_guides(readme, guide, VERSION, PIN), (readme, guide))

    def test_stale_release_moved_tag_and_mixed_examples_are_rejected(self):
        readme, guide = updated_guides(README, GUIDE, VERSION, PIN)
        for version in ("999.0.0-beta.9", VERSION):
            with self.assertRaises(ValueError):
                updated_guides(readme, guide, version, "b" * 40)
        mixed = guide.replace(ACTION + PIN, ACTION + "main", 1)
        with self.assertRaises(ValueError):
            updated_guides(readme, mixed, "999.0.0", "b" * 40)

    def test_a_valid_checksum_file_requires_matching_published_downloads(self):
        names = [f"briarpatch-{VERSION}-{target}" for target in TARGETS.values()]
        names.extend([f"briarpatch-{VERSION}-composer.zip", "briarpatch.rb"])
        digest = "a" * 64
        manifest = "".join(f"{digest}  {name}\n" for name in names).encode()
        assets = [{"name": name, "digest": "sha256:" + digest} for name in names]
        assets.append({"name": "SHA256SUMS", "digest": "sha256:" + hashlib.sha256(manifest).hexdigest()})
        verify_assets(VERSION, assets, manifest)
        with self.assertRaises(ValueError):
            verify_assets(VERSION, assets[1:], manifest)
        assets[0]["digest"] = "sha256:" + "b" * 64
        with self.assertRaises(ValueError):
            verify_assets(VERSION, assets, manifest)


if __name__ == "__main__":
    unittest.main()
